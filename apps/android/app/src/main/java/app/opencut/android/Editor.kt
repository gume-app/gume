package app.opencut.android

import android.content.Context
import android.graphics.Bitmap
import android.net.Uri
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableDoubleStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.Job
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.async
import kotlinx.coroutines.cancel
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.job
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import org.json.JSONObject
import java.io.File
import kotlin.math.abs
import kotlin.math.ceil
import kotlin.math.ln

private const val PREVIEW_SIDE = 720
/** At rest there is time for more. */
private const val STILL_SIDE = 1080
/** While a finger moves: coming quickly matters more than detail. */
private const val MOVING_SIDE = 480
/** Cards of looks are about 80dp wide. */
private const val SAMPLE_SIDE = 240
/** Longest the playhead waits for sound to start, in seconds. */
private const val SOUND_WAIT = 0.6
/** Between savings while editing, as on the desktop. In milliseconds. */
private const val AUTOSAVE = 30_000L

/** A project without a file yet is only in memory: it is written as soon as there is something in it. */
private const val FIRST_SAVE = 2_000L

/**
 * One open project: every command of the engine as a function, and what
 * screens show as Compose state. Use it from the main thread; nothing here
 * keeps it waiting for files. See PROTOCOL.md.
 */
class Editor(private val context: Context, scope: CoroutineScope) {
    private val handle = Engine.create()

    // Outlives the screen a little: the engine is freed when its last call is over.
    private val work = CoroutineScope(scope.coroutineContext.minusKey(Job) + SupervisorJob())
    private var closed = false

    var timeline by mutableStateOf(Timeline())
        private set
    /** Every choice the engine offers; empty for a moment after the start. */
    var catalog by mutableStateOf(Catalog())
        private set
    var jobs by mutableStateOf(Jobs())
        private set
    var playhead by mutableDoubleStateOf(0.0)
    var playing by mutableStateOf(false)
        private set
    var preview by mutableStateOf<Bitmap?>(null)
        private set
    /** What [preview] shows and where; not kept up while playing. */
    var boxes by mutableStateOf(FrameBoxes())
        private set
    var voiceOver by mutableStateOf<VoiceOver?>(null)
        private set
    var importing by mutableStateOf(false)
        private set
    /** How far copying the picked files in is, 0 to 1; null when that can't be told. */
    var importProgress by mutableStateOf<Float?>(null)
        private set
    /** For the user, translated. Set it to null once shown. */
    var message by mutableStateOf<String?>(null)
    var file: File? by mutableStateOf(null)
        private set

    private val pictures = Pictures(handle, work)

    // --- Talking to the engine --------------------------------------------

    /** Held while a command runs, so that they reach the engine in order. */
    private val turn = Any()
    /** The newest change of each slider being dragged, not sent yet. */
    private val waiting = LinkedHashMap<String, JSONObject>()
    private val changes = Channel<Unit>(Channel.CONFLATED)
    /** Tells one drag from the next: each is one undo step. */
    var drag = 0
        private set
    @Volatile
    private var dragging = false

    /** Only the newest moment asked for is drawn, so scrubbing never falls behind. */
    private val frames = Channel<Double>(Channel.CONFLATED)

    /**
     * Set while a finger moves the playhead or the picture: frames come
     * smaller and sooner, and a sharp one follows at the end. Changes sent
     * as live do this by themselves.
     */
    @Volatile
    var moving = false
        set(value) {
            if (field == value) return
            field = value
            if (!value) refresh()
        }

    /** Nothing may tell when the app is about to end: by a crash, for one. */
    private val autosaving: Job

    init {
        alive.update { it + 1 }
        work.launch(Dispatchers.Default) {
            for (time in frames) {
                do draw(time) while (drawAgain())
            }
        }
        work.launch(Dispatchers.Default) {
            for (change in changes) {
                val reply = synchronized(turn) { sendWaiting() } ?: continue
                val state = if (reply.has("error")) null else parseTimeline(reply)
                withContext(Dispatchers.Main) { accept(reply, state) }
            }
        }
        loadCatalog()
        run(patch("op" to "state"))
        autosaving = work.launch {
            while (true) {
                delay(if (file == null) FIRST_SAVE else AUTOSAVE)
                autosave()
            }
        }
    }

    private suspend fun draw(time: Double) {
        val moved = moving || dragging
        val plays = playing
        val side = if (moved) MOVING_SIDE else if (plays) PREVIEW_SIDE else STILL_SIDE
        val bitmap = Engine.toBitmap(Engine.renderFrame(handle, time, side, side, plays && !moved, soon = true))
        val found = if (playing) null else parseBoxes(ask(patch("op" to "boxes", "at" to time)))
        withContext(Dispatchers.Main) {
            preview = bitmap
            if (found != null) boxes = found
        }
    }

    /** Gets ready for the next moment until one is asked for. True when there is a better picture of the last one. */
    @OptIn(ExperimentalCoroutinesApi::class)
    private fun drawAgain(): Boolean {
        while (frames.isEmpty) {
            when (Engine.settleFrame(handle)) {
                0 -> return false
                2 -> return true
            }
        }
        return false
    }

    private fun ask(command: JSONObject) = JSONObject(Engine.command(handle, command.toString()))

    /** Sends what sliders left; the last answer. Hold [turn]. */
    private fun sendWaiting(): JSONObject? {
        val commands = synchronized(waiting) { waiting.values.toList().also { waiting.clear() } }
        val replies = commands.map(::ask)
        return replies.firstOrNull { it.has("error") } ?: replies.lastOrNull()
    }

    /** Sends a command and waits for its answer, which also becomes [timeline]. */
    fun run(command: JSONObject): JSONObject {
        if (closed) return JSONObject()
        val reply = synchronized(turn) {
            sendWaiting()
            ask(command)
        }
        accept(reply)
        return reply
    }

    /** `result` of the command, when it has one. */
    private fun edit(name: String, vararg fields: Pair<String, Any?>): JSONObject? {
        endLive()
        return run(patch("op" to name, *fields)).optJSONObject("result")
    }

    /**
     * Like [edit], for a control being dragged when [live]: sent in the
     * background, only the newest of each kind, all as one undo step until
     * [endLive]. With [total] each command starts over from before the drag.
     */
    private fun slide(live: Boolean, name: String, vararg fields: Pair<String, Any?>, total: Boolean = false) {
        if (!live) {
            edit(name, *fields)
            return
        }
        if (closed) return
        dragging = true
        val command = patch("op" to name, *fields, "coalesce" to "drag $drag")
        if (total) command.put("rebase", true)
        // Two sliders of one panel don't push each other out.
        val parts = fields.mapNotNull { (_, value) -> (value as? JSONObject)?.keys()?.asSequence()?.joinToString() }
        val key = listOf(name, command.opt("id"), command.opt("track"), parts).joinToString()
        synchronized(waiting) {
            // Put last: they are sent in order.
            waiting.remove(key)
            waiting[key] = command
        }
        changes.trySend(Unit)
    }

    /** The finger left the slider: the next change is another undo step. */
    fun endLive() {
        if (!dragging) return
        dragging = false
        drag++
        // What comes in by itself goes in before a drag, but after one that is over.
        val reply = synchronized(turn) { if (closed) null else sendWaiting().also { ask(patch("op" to "end_drag")) } }
        if (reply != null) accept(reply)
        // Sharp again.
        refresh()
    }

    private fun accept(reply: JSONObject, parsed: Timeline? = null) {
        if (closed) return
        if (reply.has("error")) {
            message = explain(reply.optString("code"), reply.getString("error"))
            // Something sent before it may have worked.
            val state = ask(patch("op" to "state"))
            if (!state.has("error")) accept(state)
            return
        }
        // Answers can overtake each other between threads.
        val state = parsed ?: parseTimeline(reply)
        if (state.revision <= timeline.revision) return
        val replay = playing && state.edits != timeline.edits
        timeline = state
        playhead = playhead.coerceIn(0.0, state.duration)
        if (replay) replaySoon()
        refresh()
    }

    /**
     * For commands that read or write files: they run in the background. A
     * finger may be dragging something by then, and goes on doing so.
     */
    private suspend fun edited(name: String, vararg fields: Pair<String, Any?>): JSONObject {
        val reply = withContext(Dispatchers.IO) { ask(patch("op" to name, *fields)) }
        accept(reply)
        return reply
    }

    /** A question that changes nothing. Null when it can't be answered. */
    private suspend fun question(command: JSONObject): JSONObject? {
        if (closed) return null
        return work.async(Dispatchers.Default) { ask(command) }.await().takeIf { !it.has("error") }
    }

    private fun explain(code: String, english: String): String {
        val text = when (code) {
            "no_clip" -> R.string.engine_error_no_clip
            "no_item" -> R.string.engine_error_no_item
            "no_track" -> R.string.engine_error_no_track
            "no_media" -> R.string.engine_error_no_media
            "locked" -> R.string.engine_error_locked
            "nothing_to_split" -> R.string.engine_error_nothing_to_split
            "nothing_to_trim" -> R.string.engine_error_nothing_to_trim
            "nothing_to_join" -> R.string.engine_error_nothing_to_join
            "nothing_to_freeze" -> R.string.engine_error_nothing_to_freeze
            "nothing_copied" -> R.string.engine_error_nothing_copied
            "copied_media_missing" -> R.string.engine_error_copied_media_missing
            "wrong_track" -> R.string.engine_error_wrong_track
            "unsuitable_media" -> R.string.engine_error_unsuitable_media
            "no_cut" -> R.string.engine_error_no_cut
            "no_sound" -> R.string.engine_error_no_sound
            "no_beat" -> R.string.engine_error_no_beat
            "no_captions" -> R.string.engine_error_no_captions
            "held" -> R.string.engine_error_held
            "has_effect" -> R.string.engine_error_has_effect
            "cannot_read" -> R.string.engine_error_cannot_read
            "cannot_open" -> R.string.engine_error_cannot_open
            "newer_project" -> R.string.engine_error_newer_project
            "cannot_save" -> R.string.engine_error_cannot_save
            "empty_timeline" -> R.string.engine_error_empty_timeline
            "empty_range" -> R.string.engine_error_empty_range
            "cancelled" -> R.string.engine_error_cancelled
            "download" -> R.string.engine_error_download
            "fine_model_missing" -> R.string.engine_error_fine_model_missing
            "busy" -> R.string.engine_error_busy
            "crashed" -> R.string.engine_error_crashed
            // Nothing the user can do about: the engine's words may help someone who can.
            else -> return context.getString(R.string.engine_error_other, english)
        }
        return context.getString(text)
    }

    private fun loadCatalog() {
        val labels = context.resources.getStringArray(R.array.engine_labels).associate {
            it.substringBefore('=') to it.substringAfter('=')
        }
        work.launch {
            // Lists the fonts and tries the encoders the first time.
            catalog = withContext(Dispatchers.IO) { parseCatalog(ask(patch("op" to "catalog")), labels) }
        }
    }

    // --- Preview and playback ----------------------------------------------

    /** Draws the preview again. */
    fun refresh() {
        frames.trySend(playhead)
    }

    /** Not during a voice-over: the voice would part from the picture. */
    fun seek(time: Double) {
        if (recording != null) return
        playhead = time.coerceIn(0.0, timeline.duration.coerceAtLeast(0.0))
        if (playing) startSound()
        refresh()
    }

    private var player: SoundPlayer? = null
    private val players = mutableListOf<SoundPlayer>()
    private var silent = 0.0
    private var replaying: Job? = null

    /** During a voice-over it ends the take: paused and played again, voice and picture would part. */
    fun togglePlay() = when {
        recording != null -> stopVoiceOver()
        playing -> pause()
        else -> play()
    }

    fun play() {
        if (closed || timeline.duration <= 0.0) return
        if (playhead >= timeline.duration - 0.05) playhead = 0.0
        playing = true
        startSound()
    }

    fun pause() {
        // The voice goes with the picture: one never goes on without the other.
        if (recording != null) stopVoiceOver() else halt()
    }

    private fun halt() {
        if (!playing) return
        playing = false
        replaying?.cancel()
        player?.stop()
        player = null
        refresh()
    }

    /** Called every frame while playing, with seconds elapsed. */
    fun advance(seconds: Double) {
        if (!playing) return
        // Pictures wait for the sound, so both start together.
        if (player?.started == false && silent < SOUND_WAIT) {
            silent += seconds
            return
        }
        recording?.let { if (it.lead == null) it.lead = it.recorder.seconds }
        val next = playhead + seconds
        if (next >= timeline.duration) {
            playhead = timeline.duration
            // A voice may go on past the end.
            halt()
        } else {
            playhead = next
        }
        refresh()
    }

    private fun startSound() {
        player?.stop()
        players.removeAll { !it.isAlive }
        silent = 0.0
        player = SoundPlayer(handle, playhead, muted = recording?.muted == true).also { players += it }
    }

    /** After an edit while playing: hears the change, without stuttering during a drag. */
    private fun replaySoon() {
        replaying?.cancel()
        replaying = work.launch {
            delay(200)
            if (playing) startSound()
        }
    }

    // --- Undo, clipboard, selection ----------------------------------------

    fun undo() { edit("undo") }
    fun redo() { edit("redo") }
    fun copy() { edit("copy") }
    fun paste() { edit("paste", "at" to playhead) }
    /** Copies the selection right after itself. */
    fun duplicate() { edit("duplicate") }
    /** Deletes everything selected. */
    fun delete() { edit("delete") }

    fun selectClip(id: Long, mode: Select = Select.Only) { edit("select", "kind" to "clip", "id" to id, "mode" to mode.key) }

    fun selectItem(kind: ItemKind, id: Long, mode: Select = Select.Only) {
        edit("select", "kind" to kind.key, "id" to id, "mode" to mode.key)
    }

    /** With only some captions (or texts) selected, all of those; then everything. */
    fun selectAll() { edit("select_all") }
    fun selectNone() { edit("select", "kind" to "none") }

    // --- Files -------------------------------------------------------------

    fun import(uri: Uri, target: String) = import(listOf(uri), target)

    /**
     * Copies picked files into the app's storage and adds them as one step.
     * [target] is "main" (at the end), "insert" (at the playhead),
     * "overlay", "audio" or "library".
     */
    fun import(uris: List<Uri>, target: String) {
        val at = playhead
        bringIn(uris) { files ->
            val reply = edited("import", "paths" to files.map { it.absolutePath }, "target" to target, "at" to at)
            // The others are in.
            val result = reply.optJSONObject("result")
            val failed = result?.optInt("failed") ?: 0
            brought(result)
            if (failed > 0) message = context.resources.getQuantityString(R.plurals.media_unreadable, failed, failed)
            reply
        }
    }

    /** The clips that the last import or media from the library brought, for what is worth offering about them. */
    var added by mutableStateOf(emptyList<Long>())
        private set

    private fun brought(result: JSONObject?) {
        val one = result?.optLong("clip")?.takeIf { it > 0 }
        added = result?.optJSONArray("clips")?.let { ids -> List(ids.length(), ids::getLong) } ?: listOfNotNull(one)
    }

    private val importTurn = Mutex()
    private val imports = mutableSetOf<Job>()

    /** Copies picked files in, one import after the other, and hands them to [use], which answers with the engine's reply. */
    private fun bringIn(uris: List<Uri>, use: suspend (List<File>) -> JSONObject) {
        if (closed || uris.isEmpty()) return
        // Undispatched, so that it is on the list before anybody can cancel it.
        work.launch(start = CoroutineStart.UNDISPATCHED) {
            val job = coroutineContext.job
            imports += job
            importing = true
            try {
                importTurn.withLock {
                    // After a restart by the system what was picked may come before the project is open.
                    opening?.join()
                    val files = copyIn(uris)
                    if (files.isEmpty()) return@withLock
                    // Too late to cancel: the engine is reading them.
                    withContext(NonCancellable) {
                        // Refused: nothing in the project points at them.
                        if (use(files).has("error")) withContext(Dispatchers.IO) { files.forEach(MediaFiles::discard) }
                    }
                }
            } finally {
                imports -= job
                importing = imports.isNotEmpty()
                importProgress = null
            }
        }
    }

    /** Stops copying what was picked; nothing of it stays. */
    fun cancelImport() = imports.toList().forEach { it.cancel() }

    /** Says so when some can't be read, or don't fit. */
    private suspend fun copyIn(uris: List<Uri>): List<File> {
        importProgress = null
        val copied = mutableListOf<File>()
        try {
            withContext(Dispatchers.IO) {
                val total = uris.sumOf { MediaFiles.size(context, it) }
                if (!MediaFiles.hasRoom(context.filesDir, total)) {
                    withContext(Dispatchers.Main) { message = context.getString(R.string.media_no_room) }
                    return@withContext
                }
                var done = 0L
                for (uri in uris) {
                    ensureActive()
                    val file = MediaFiles.copyIn(context, uri) { bytes ->
                        ensureActive()
                        done += bytes
                        // In whole percents: the screen needn't follow every block.
                        if (total > 0) importProgress = ((done * 100 / total).coerceAtMost(100)) / 100f
                    }
                    if (file != null) copied += file
                }
                val failed = uris.size - copied.size
                if (failed > 0) withContext(Dispatchers.Main) {
                    message = context.resources.getQuantityString(R.plurals.media_unreadable, failed, failed)
                }
            }
        } catch (cancelled: CancellationException) {
            withContext(NonCancellable + Dispatchers.IO) { copied.forEach(MediaFiles::discard) }
            throw cancelled
        }
        return copied
    }

    fun addMedia(media: Long, place: Place) = brought(edit("add_media", "media" to media, "place" to place.toJson(), "at" to playhead))

    /** [target] as for [import]: "audio" takes only the sound of a video. */
    fun addMedia(media: Long, target: String) = brought(edit("add_media", "media" to media, "target" to target, "at" to playhead))

    fun replaceMedia(clip: Long, media: Long) { edit("replace_media", "id" to clip, "media" to media) }

    fun replaceMedia(clip: Long, uri: Uri) = withFile(uri) { edited("replace_media", "id" to clip, "path" to it.absolutePath) }

    /**
     * Puts a picked video or photo on the main track in the place of this
     * clip, and the clip over it at the same moment. It fills the frame and
     * lasts as long as the clip, a shorter video starting over. Nothing else
     * moves, the frame keeps its shape, and it is one undo step.
     */
    fun putBehind(clip: Long, uri: Uri) = withFile(uri) { file ->
        // Nothing comes between its commands.
        val reply = withContext(Dispatchers.IO) {
            synchronized(turn) {
                sendWaiting()
                putBehind(clip, file)
            }
        }
        accept(reply)
        reply
    }

    /** The commands of it. Hold [turn]. */
    private fun putBehind(id: Long, file: File): JSONObject {
        val before = parseTimeline(ask(patch("op" to "state")))
        val clip = before.main.firstOrNull { it.id == id } ?: return patch("error" to "That clip is gone", "code" to "no_clip")
        if (before.isLocked(clip)) return patch("error" to "That track is locked", "code" to "locked")

        class Refused(val reply: JSONObject) : Exception()
        fun step(name: String, vararg fields: Pair<String, Any?>): JSONObject {
            val reply = ask(patch("op" to name, *fields, "coalesce" to "behind $id"))
            if (reply.has("error")) throw Refused(reply)
            return reply
        }
        return try {
            // "Original" follows the first picture, which will be another.
            if (before.aspect == "Original" && before.main.firstOrNull { it.hasVideo }?.id == id) {
                val nearest = catalog.aspects.filter { it.ratio != null }.minByOrNull { abs(ln(it.ratio!! / before.ratio)) }
                if (nearest != null) step("aspect", "value" to nearest.value)
            }
            val brought = step("import", "path" to file.absolutePath, "target" to "insert", "at" to clip.start)
            val first = brought.getJSONObject("result").getJSONArray("clips").getLong(0)
            val whole = parseTimeline(brought).main.firstOrNull { it.id == first }
                ?: throw Refused(patch("error" to "That file has no picture", "code" to "unsuitable_media"))
            // As many as it takes, all as long: a last one could be too short to be a clip.
            val times = if (whole.held) 1 else ceil(clip.duration / whole.duration - 1e-6).toInt().coerceAtLeast(1)
            val length = clip.duration / times
            val behind = List(times) { index ->
                val piece = if (index == 0) first else {
                    step("add_media", "media" to whole.media, "target" to "insert", "at" to clip.start + index * length)
                        .getJSONObject("result").getLong("clip")
                }
                step("trim", "id" to piece, "edge" to Edge.End.key, "delta" to length - whole.duration)
                piece
            }
            step("fit", "ids" to behind, "fill" to true)
            val over = before.lanes.indexOfLast { it.kind == "overlay" } + 1
            step("move_to", "id" to id, "place" to Place.NewLane(over).toJson(), "start" to clip.start)
            // The one into the next clip went along with it.
            if (clip.transition != null && clip.id != before.main.last().id) {
                step("transition", "id" to behind.last(), "kind" to clip.transition, "duration" to clip.transitionDuration)
            }
            step("select", "kind" to "clip", "id" to id).also { ask(patch("op" to "end_drag")) }
        } catch (refused: Refused) {
            ask(patch("op" to "end_drag"))
            // All or nothing.
            if (parseTimeline(ask(patch("op" to "state"))).edits != before.edits) ask(patch("op" to "undo"))
            refused.reply
        }
    }

    fun relink(media: Long, uri: Uri) = withFile(uri) { edited("relink", "media" to media, "path" to it.absolutePath) }

    private fun withFile(uri: Uri, use: suspend (File) -> JSONObject) = bringIn(listOf(uri)) { use(it.first()) }

    fun renameMedia(media: Long, name: String) { edit("rename_media", "media" to media, "name" to name) }
    /** Along with its clips. */
    fun removeMedia(media: Long) { edit("remove_media", "media" to media) }
    fun removeUnusedMedia() { edit("remove_unused_media") }

    private var opening: Job? = null

    /** Where a new project goes, whoever saves it first. */
    private val fresh by lazy { File(projectsDir(context), "Project ${System.currentTimeMillis()}.gume") }

    /** Whether there is anything to write. A new project without anything in it leaves no file. */
    private fun unsaved(): Boolean {
        val now = timeline
        // Half open, it would write an empty project over the real one.
        if (closed || opening?.isActive == true || !now.dirty) return false
        return file != null || now.media.isNotEmpty() || now.captions.isNotEmpty() || now.texts.isNotEmpty()
    }

    /** False when it couldn't be written; [message] says so. */
    fun save(): Boolean {
        if (!unsaved()) return true
        val target = file ?: fresh
        if (run(patch("op" to "save", "path" to target.absolutePath)).has("error")) return false
        file = target
        return true
    }

    /** Said once, not every half minute. */
    private var warned = false

    private suspend fun autosave() {
        if (!unsaved()) return
        val target = file ?: fresh
        val reply = withContext(Dispatchers.IO) { ask(patch("op" to "save", "path" to target.absolutePath)) }
        if (closed) return
        if (reply.has("error")) {
            if (!warned) message = explain(reply.optString("code"), reply.getString("error"))
            warned = true
            return
        }
        warned = false
        file = target
        accept(reply)
    }

    fun open(project: File) {
        file = project
        pause()
        opening = work.launch {
            val reply = edited("open", "path" to project.absolutePath)
            // Not ours to save over.
            if (reply.has("error")) file = null
            pictures.clear()
        }
    }

    /** Replaces the captions. */
    fun importSrt(uri: Uri) = withFile(uri) { edited("import_srt", "path" to it.absolutePath) }

    /** Writes the captions to a file the user chose. */
    suspend fun exportSrt(uri: Uri): Boolean {
        opening?.join()
        val written = File(context.cacheDir, "captions-${System.nanoTime()}.srt")
        question(patch("op" to "export_srt", "path" to written.absolutePath)) ?: return false
        return withContext(Dispatchers.IO) {
            val copied = runCatching {
                context.contentResolver.openOutputStream(uri, "wt")!!.use { out -> written.inputStream().use { it.copyTo(out) } }
            }
            written.delete()
            copied.isSuccess
        }
    }

    // --- Clips ---------------------------------------------------------------

    /** Cuts what is selected at the playhead, or the main track there. */
    fun split() { edit("split", "at" to playhead) }
    fun splitAll() { edit("split_all", "at" to playhead) }

    /** While [live], [delta] is the total since the drag began. */
    fun trim(id: Long, edge: Edge, delta: Double, live: Boolean = false) =
        slide(live, "trim", "id" to id, "edge" to edge.key, "delta" to delta, total = true)

    /** Cuts away what is before (or after) the playhead, of the selection or the main clip there. */
    fun trimToPlayhead(edge: Edge) {
        val result = edit("trim_to", "edge" to edge.key, "at" to playhead) ?: return
        seek(result.optDouble("playhead", playhead))
    }

    fun moveClipTo(id: Long, place: Place, start: Double) { edit("move_to", "id" to id, "place" to place.toJson(), "start" to start) }

    /** From the main track to an overlay of its own, at the same moment. */
    fun liftToOverlay(id: Long) {
        val clip = timeline.clip(id) ?: return
        moveClipTo(id, Place.NewLane(timeline.lanes.indexOfLast { it.kind == "overlay" } + 1), clip.start)
    }

    /** Lane clips, texts and captions together. While [live], [delta] is the total since the drag began. */
    fun moveSelection(delta: Double, live: Boolean = false) = slide(live, "move_selection", "delta" to delta, total = true)

    /** Drops the selected main-track clips side by side with [id], one of them, before this one of those that stay. */
    fun dropSelectionAt(id: Long, index: Int) { edit("drop_selection", "id" to id, "index" to index) }

    /** Back to normal speed, with sound and picture in step. */
    fun setNormalSpeed(id: Long, together: Boolean = false) {
        edit("speed", "id" to id, "value" to 1.0, "rejoin" to true, "together" to together)
    }

    fun setSpeed(id: Long, speed: Double, together: Boolean = false, live: Boolean = false) =
        slide(live, "speed", "id" to id, "value" to speed, "together" to together, total = true)

    /** Whether the speed is only the picture's: the sound then keeps its normal pace. */
    fun setPictureSpeed(id: Long, on: Boolean, together: Boolean = false) {
        edit("picture_speed", "id" to id, "on" to on, "together" to together)
    }

    fun setFades(id: Long, fadeIn: Double, fadeOut: Double, live: Boolean = false) =
        slide(live, "fades", "id" to id, "in" to fadeIn, "out" to fadeOut)

    fun setFit(id: Long, fill: Boolean, together: Boolean = false) { edit("fit", "id" to id, "fill" to fill, "together" to together) }

    /** Main-track clips, along with what is [behind] them when given. One step. */
    fun setFit(ids: Collection<Long>, fill: Boolean, behind: Background? = null) {
        edit("fit", "ids" to ids, "fill" to fill, "background" to behind)
    }

    fun setReversed(id: Long, on: Boolean, together: Boolean = false) { edit("reverse", "id" to id, "on" to on, "together" to together) }

    /** Holds the main track's picture at the playhead. */
    fun freeze(duration: Double = 2.0) { edit("freeze", "at" to playhead, "duration" to duration) }

    fun detachAudio(id: Long) { edit("detach_audio", "id" to id) }

    // --- Picture ---------------------------------------------------------------

    /** Changes only the fields given, as shown at the playhead: what has keyframes gets one there. */
    fun setLook(id: Long, look: JSONObject, together: Boolean = false, live: Boolean = false) =
        slide(live, "set_look", "id" to id, "look" to look, "at" to playhead, "together" to together)

    /** Removes the background of these clips with the fast quality, as one step. False, and said why, when a track is locked. */
    fun useFastCutout(clips: List<Clip>): Boolean {
        endLive()
        if (clips.any(timeline::isLocked)) {
            message = context.getString(R.string.engine_error_locked)
            return false
        }
        clips.forEach { setLook(it.id, patch("cutout" to patch("quality" to Cutout.FAST)), live = true) }
        endLive()
        return true
    }

    /** Gives every clip the colors and filter of this one. */
    fun colorsToAll(id: Long) { edit("colors_to_all", "id" to id) }

    /** All of them, first laid on first. */
    fun setEffects(id: Long, effects: List<Effect>, live: Boolean = false) = slide(live, "set_effects", "id" to id, "effects" to effects)

    /** For example `patch("enter" to Animation("Fade", 0.5), "repeat" to null)`. */
    fun setAnimations(id: Long, animations: JSONObject, live: Boolean = false) =
        slide(live, "set_animations", "id" to id, "animations" to animations)

    fun setBackground(id: Long, background: Background, live: Boolean = false) =
        slide(live, "set_background", "id" to id, "background" to background)

    fun backgroundToAll(id: Long) { edit("background_to_all", "id" to id) }

    // --- Keyframes ---------------------------------------------------------------

    /** The diamond: adds a keyframe at the playhead, or removes the one there. */
    fun toggleKeyframe(id: Long, property: String) {
        val here = timeline.clip(id)?.hasKeyframe(property, playhead) ?: return
        if (here) removeKeyframe(id, property) else addKeyframe(id, property)
    }

    /** Without [property]: zoom, offset, rotation and opacity together. */
    fun addKeyframe(id: Long, property: String? = null, at: Double = playhead) {
        edit("add_keyframe", "id" to id, "property" to property, "at" to at)
    }

    /** Without [property], here and below: every one. */
    fun removeKeyframe(id: Long, property: String? = null, at: Double = playhead) {
        edit("remove_keyframe", "id" to id, "property" to property, "at" to at)
    }

    /** While [live], [from] stays where the drag began. */
    fun moveKeyframe(id: Long, from: Double, to: Double, property: String? = null, live: Boolean = false) =
        slide(live, "move_keyframe", "id" to id, "property" to property, "from" to from, "to" to to, total = true)

    /** The clip stays as it is shown at the playhead. */
    fun clearKeyframes(id: Long, property: String? = null) {
        edit("clear_keyframes", "id" to id, "property" to property, "at" to playhead)
    }

    /** The way from the keyframe at [at] to the next. */
    fun setEasing(id: Long, easing: String, at: Double = playhead, property: String? = null) {
        edit("set_easing", "id" to id, "property" to property, "at" to at, "easing" to easing)
    }

    // --- Transitions and format ----------------------------------------------------

    /** Between [clip] and the next one; null [kind] takes it off. */
    fun setTransition(clip: Long, kind: String?, duration: Double? = null, live: Boolean = false) =
        slide(live, "transition", "id" to clip, "kind" to (kind ?: "none"), "duration" to duration)

    fun transitionToAll(kind: String?, duration: Double? = null) {
        edit("transition_to_all", "kind" to (kind ?: "none"), "duration" to duration)
    }

    fun setAspect(value: String) { edit("aspect", "value" to value) }

    // --- Sound -----------------------------------------------------------------------

    /** At the playhead when it has volume keyframes, or else the whole clip's. */
    fun setVolume(id: Long, volume: Double, together: Boolean = false, live: Boolean = false) =
        slide(live, "set_volume_at", "id" to id, "volume" to volume, "at" to playhead, "together" to together)

    /** What clips muted here go back to. */
    private val louder = mutableMapOf<Long, Double>()

    /** Whole clips, with one level from start to end: volume keyframes go, or sound would come back in the middle. */
    fun setMuted(ids: Collection<Long>, on: Boolean) {
        endLive()
        val clips = ids.mapNotNull(timeline::clip).filter { it.hasAudio && !timeline.isLocked(it) }
        if (clips.isEmpty()) {
            message = context.getString(R.string.engine_error_locked)
            return
        }
        for (clip in clips) {
            if (on) clip.volumeAt(playhead).takeIf { it > 0 }?.let { louder[clip.id] = it }
            slide(true, "volume", "id" to clip.id, "value" to if (on) 0.0 else louder[clip.id] ?: 1.0)
        }
        endLive()
        if (on && clips.any { it.isKeyframed("Volume") }) message = context.getString(R.string.sound_muted_keyframes)
    }

    /** Any of pan, denoise, equalizer and voice. */
    fun setSound(id: Long, sound: JSONObject, together: Boolean = false, live: Boolean = false) =
        slide(live, "set_sound", "id" to id, "sound" to sound, "together" to together)

    /** Makes clips about equally loud, once measured in the background. */
    fun setNormalized(id: Long, on: Boolean, together: Boolean = false) {
        edit("normalize", "id" to id, "on" to on, "together" to together)
        watchJobs()
    }

    /** Shows or hides the beats of a clip's music, finding them first. */
    fun toggleBeats(id: Long) {
        val clip = timeline.clip(id) ?: return
        edit("beats", "id" to id, "on" to !clip.beatsShown)
        watchJobs()
    }

    private class Recording(val recorder: VoiceRecorder, val start: Double, val muted: Boolean) {
        /** Seconds recorded before the timeline began to play. */
        var lead: Double? = null
    }

    private var recording: Recording? = null

    /** A take that ended is on its way to the timeline. */
    var placingVoice = false
        private set

    /** Records from the playhead on while the timeline plays, without its sound when [muted]. False when the microphone can't be had. */
    fun startVoiceOver(muted: Boolean = false): Boolean {
        if (closed || recording != null) return false
        pause()
        val recorder = runCatching {
            VoiceRecorder(
                onProgress = { seconds, level -> work.launch { followVoice(seconds, level) } },
                onEnd = { work.launch { stopVoiceOver() } },
            )
        }.getOrNull()
        if (recorder == null) {
            message = context.getString(R.string.engine_error_microphone)
            return false
        }
        recording = Recording(recorder, playhead, muted)
        voiceOver = VoiceOver(0.0, 0f)
        // Past the end there is nothing to play along with.
        if (playhead < timeline.duration - 0.05) play() else recording?.lead = 0.0
        return true
    }

    private fun followVoice(seconds: Double, level: Float) {
        val now = recording ?: return
        voiceOver = VoiceOver((seconds - (now.lead ?: seconds)).coerceAtLeast(0.0), level)
    }

    /** Ends it and puts it on a sound track where it started. */
    fun stopVoiceOver() = endVoiceOver(keep = true)

    /** Ends it and throws it away. */
    fun cancelVoiceOver() = endVoiceOver(keep = false)

    private fun endVoiceOver(keep: Boolean) {
        val take = recording ?: return
        recording = null
        voiceOver = null
        pause()
        placingVoice = keep
        work.launch {
            try {
                val path = withContext(Dispatchers.IO) { take.recorder.finish(keep) }
                if (!keep || closed) return@launch
                if (path.isEmpty()) {
                    message = context.getString(R.string.engine_error_cannot_save)
                    return@launch
                }
                val reply = edited("voice_over", "path" to path, "at" to take.start, "lead" to (take.lead ?: 0.0))
                if (reply.has("error")) return@launch
                message = context.getString(R.string.sound_voice_added)
                // It can't be said again, and leaving the app may be what ended it.
                autosave()
            } finally {
                placingVoice = false
            }
        }
    }

    // --- Tracks (0 is the main one) ----------------------------------------------------

    fun setTrackHidden(track: Long, on: Boolean) { edit("set_track", "track" to track, "hidden" to on) }
    fun setTrackMuted(track: Long, on: Boolean) { edit("set_track", "track" to track, "muted" to on) }
    fun setTrackLocked(track: Long, on: Boolean) { edit("set_track", "track" to track, "locked" to on) }
    /** Lowers the track while others have sound. Not for the main one. */
    fun setDuck(track: Long, on: Boolean) { edit("set_track", "track" to track, "duck" to on) }
    /** An empty name goes back to the default one. */
    fun renameTrack(track: Long, name: String) { edit("set_track", "track" to track, "name" to name) }

    fun setTrackVolume(track: Long, volume: Double, live: Boolean = false) =
        slide(live, "set_track", "track" to track, "volume" to volume)

    fun setMasterVolume(volume: Double, live: Boolean = false) = slide(live, "master_volume", "volume" to volume)

    /** [index] among the tracks of its kind, 0 at the bottom. */
    fun moveTrack(track: Long, index: Int) { edit("move_track", "track" to track, "index" to index) }

    fun closeGaps(track: Long) { edit("close_gaps", "track" to track) }

    // --- Texts, shapes and captions ------------------------------------------------------

    /** While [live], what is typed next with [setText] belongs to the same undo step. */
    fun addText(text: String, look: String? = null, live: Boolean = false) {
        if (live) dragging = true else endLive()
        val command = patch("op" to "add_text", "at" to playhead, "text" to text, "look" to look)
        if (live) command.put("coalesce", "drag $drag")
        run(command)
    }
    fun addShape(kind: String) { edit("add_shape", "at" to playhead, "kind" to kind) }
    fun addCaption(text: String) { edit("add_caption", "at" to playhead, "text" to text) }

    fun setText(kind: ItemKind, id: Long, text: String, live: Boolean = false) =
        slide(live, "set_text", "kind" to kind.key, "id" to id, "text" to text)

    /** Changes only the fields given, of every selected text and caption. */
    fun setStyle(style: JSONObject, live: Boolean = false) = slide(live, "set_style", "style" to style)

    /** The same for selected shapes. */
    fun setShape(shape: JSONObject, live: Boolean = false) = slide(live, "set_shape", "shape" to shape)

    fun applyTextLook(look: String) { edit("apply_text_look", "look" to look) }

    /** On the selected captions, or on all when none is. */
    fun applyTemplate(template: String) { edit("apply_template", "template" to template) }

    /** Its center, in fractions of the frame. For captions, only those with an [Item.anchor]. */
    fun placeItem(kind: ItemKind, id: Long, x: Double, y: Double, live: Boolean = false) =
        slide(live, "move_text", "kind" to kind.key, "id" to id, "x" to x, "y" to y)

    /** While [live], [delta] is the total since the drag began. */
    fun trimItem(kind: ItemKind, id: Long, edge: Edge, delta: Double, live: Boolean = false) =
        slide(live, "trim_item", "kind" to kind.key, "id" to id, "edge" to edge.key, "delta" to delta, total = true)

    fun setItemSpan(kind: ItemKind, id: Long, start: Double, end: Double) {
        edit("set_item_span", "kind" to kind.key, "id" to id, "start" to start, "end" to end)
    }

    fun splitItem(kind: ItemKind, id: Long) { edit("split_item", "kind" to kind.key, "id" to id, "at" to playhead) }

    /** Joins the selected neighbors into one. */
    fun mergeSelected() { edit("merge_selected") }
    fun mergeNext(kind: ItemKind, id: Long) { edit("merge_next", "kind" to kind.key, "id" to id) }

    suspend fun find(text: String, matchCase: Boolean = false): List<Pair<ItemKind, Long>> {
        val found = question(patch("op" to "find", "text" to text, "match_case" to matchCase))?.optJSONArray("found") ?: return emptyList()
        return (0 until found.length()).map { index ->
            val one = found.getJSONObject(index)
            ItemKind.entries.first { it.key == one.getString("kind") } to one.getLong("id")
        }
    }

    /** In every caption and text; how many times. */
    fun replaceText(find: String, with: String, matchCase: Boolean = false): Int =
        edit("replace_text", "find" to find, "with" to with, "match_case" to matchCase)?.optInt("count") ?: 0

    // --- Pictures for the timeline ------------------------------------------------------------

    private fun media(id: Long): Media? = if (closed) null else timeline.media.firstOrNull { it.id == id }

    /** Null until read; whoever asked while composing or drawing is called again then. */
    fun thumbnail(media: Long): Bitmap? = media(media)?.let(pictures::thumbnail)

    /** The picture nearest to [time], in seconds into the file (see [Clip.sourceTime]). */
    fun filmstrip(media: Long, time: Double): Bitmap? = media(media)?.let { pictures.filmstrip(it, time) }

    /** Peaks from 0 to 1, 50 a second; empty until read. */
    fun waveform(media: Long): FloatArray = media(media)?.let(pictures::waveform) ?: FloatArray(0)

    /**
     * Pictures for cards: [values] of the catalog's [list] ("filters", "effects" or "transitions") on
     * the thumbnail of [from]; transitions go on to [to]. [found] gets each as soon as it is made.
     */
    suspend fun samples(list: String, values: List<String>, from: Long, to: Long? = null, found: (String, Bitmap) -> Unit) {
        if (closed) return
        val read = { media: Long -> Engine.thumbnail(handle, media, SAMPLE_SIDE, SAMPLE_SIDE) }
        // In the editor's own scope, so that closing waits for it.
        val pictures = work.async(Dispatchers.IO) { read(from) to to?.let(read) }.await()
        val source = pictures.first ?: return
        for (value in values) {
            val picture = withContext(Dispatchers.Default) {
                Engine.toBitmap(Engine.sample(list, value, source, pictures.second ?: ByteArray(0)))
            }
            if (picture != null) found(value, picture)
        }
    }

    /**
     * A picture of a text for menus, wide as two heights, see-through around
     * the letters: `patch("text" to "Hi", "look" to "Neon")`, or "template"
     * or "style" in place of "look". Call it from where the picture is
     * shown: once nobody waits for it, it isn't drawn.
     */
    suspend fun textPicture(request: String): Bitmap? = if (closed) null else pictures.text(request)

    // --- Background jobs ---------------------------------------------------------------------------

    private var watching: Job? = null
    /** Goes up when a job is started or forgotten: an answer asked for before is old news. */
    private var jobChanges = 0

    /** Follows the jobs until none runs, bringing in what they finish. */
    private fun watchJobs() {
        jobChanges++
        if (watching?.isActive == true || closed) return
        watching = work.launch {
            while (true) {
                val asked = jobChanges
                val reply = withContext(Dispatchers.Default) { ask(patch("op" to "jobs")) }
                if (closed) break
                if (asked != jobChanges) continue
                acceptJobs(reply)
                if (!jobs.busy) break
                delay(200)
            }
        }
    }

    private fun acceptJobs(reply: JSONObject) {
        if (reply.has("error")) return
        val now = parseJobs(reply)
        jobs = now.copy(
            export = now.export?.let { it.copy(error = it.error?.let(::explainJob)) },
            captions = now.captions?.let { it.copy(error = it.error?.let(::explainJob)) },
            model = now.model?.let { it.copy(error = it.error?.let(::explainJob)) },
            cutoutModel = now.cutoutModel?.let { it.copy(error = it.error?.let(::explainJob)) },
        )
        val notes = reply.optJSONArray("notes")
        for (index in 0 until (notes?.length() ?: 0)) {
            val note = notes!!.getJSONObject(index)
            val count = note.optInt("count")
            message = when (val code = note.getString("code")) {
                "beats_found" -> context.resources.getQuantityString(R.plurals.engine_beats_found, count, count)
                else -> explain(code, note.optString("text"))
            }
        }
        if (reply.optLong("revision") > timeline.revision) run(patch("op" to "state"))
        // Told here, not in a panel: it may have been closed long ago.
        now.export?.takeIf { it.done }?.let { finishExport(it.error) }
        now.captions?.takeIf { it.done }?.let { done ->
            val written = context.resources.getQuantityString(R.plurals.text_auto_done, done.count, done.count)
            finish("captions", done.error, if (done.count > 0) written else context.getString(R.string.text_auto_nothing))
        }
        now.model?.takeIf { it.done }?.let { finish("model", it.error, null) }
        now.cutoutModel?.takeIf { it.done }?.let { done ->
            // The catalog takes a moment to be read again: nobody should be offered the same download meanwhile.
            if (done.error == null) catalog = catalog.copy(
                cutoutQualities = catalog.cutoutQualities.map { if (it.value == done.quality) it.copy(downloaded = true) else it },
            )
            finish("cutout_model", done.error, context.getString(R.string.look_cutout_ready))
        }
    }

    /** Says how a job ended and forgets it. Who called it off knows. */
    private fun finish(job: String, error: String?, success: String?) {
        clear(job)
        val text = if (error == null) success else explainJob(error).takeIf { !error.startsWith("cancelled:") }
        if (text != null) message = text
    }

    /** The engine puts "code: text" in a job's error. */
    private fun explainJob(error: String) = explain(error.substringBefore(": "), error.substringAfter(": "))

    fun startExport(options: ExportOptions) {
        pause()
        // The hardest work there is for the phone: better not lose anything to it.
        work.launch { autosave() }
        exported = null
        val extension = catalog.formats.firstOrNull { it.value == options.format }?.extension ?: "mp4"
        val out = File(context.cacheDir, "export-${System.currentTimeMillis()}.$extension")
        if (edit("export", "path" to out.absolutePath, *fields(options)) == null) return
        // One that never made it into the gallery.
        exportFile?.delete()
        exportFile = out
        exportFormat = options.format
        jobs = jobs.copy(export = ExportJob(0f, false, null, out.path), busy = true)
        watchJobs()
    }

    private var exportFile: File? = null
    private var exportFormat = ""

    /** How the last export ended; null while there is nothing to tell. */
    var exported by mutableStateOf<Exported?>(null)
        private set
    /** The finished file is being copied into the gallery. */
    var publishing by mutableStateOf(false)
        private set

    fun forgetExport() { exported = null }

    private fun finishExport(error: String?) {
        // Not left to a panel: with the app in the background none is drawn.
        if (error == null) publish()
        clear("export")
        if (error == null) return
        exportFile?.delete()
        exportFile = null
        if (!error.startsWith("cancelled:")) exported = Exported.Failed(explainJob(error))
    }

    private fun fields(options: ExportOptions): Array<Pair<String, Any?>> = arrayOf(
        "format" to options.format,
        "resolution" to options.resolution,
        "frame_rate" to options.frameRate,
        "quality" to options.quality,
        "video_bit_rate" to options.videoBitRate,
        "audio_bit_rate" to options.audioBitRate,
        "gif_size" to options.gifSize,
        "gif_frame_rate" to options.gifFrameRate,
        "range" to options.range?.let { it.start to it.endInclusive },
    )

    /** About how big the file will be. */
    suspend fun estimate(options: ExportOptions): Estimate? = question(patch("op" to "estimate", *fields(options)))?.let {
        Estimate(it.getLong("bytes"), it.getInt("width"), it.getInt("height"), it.getInt("frame_rate"), it.optBoolean("needs_fine_model"))
    }

    /** Moves the finished export into the gallery, under the app's name. When that fails the file stays, to try again. */
    fun publish() {
        val source = exportFile ?: return
        if (publishing) return
        publishing = true
        work.launch {
            val uri = withContext(Dispatchers.IO) { MediaFiles.publish(context, source) }
            if (uri != null) exportFile = null
            exported = if (uri != null) Exported.Saved(uri, exportFormat) else Exported.NotSaved
            publishing = false
        }
    }

    /** Writes captions in the background; they replace the old ones when done. */
    fun startCaptions(options: CaptionOptions) {
        edit("captions", "quality" to options.quality, "language" to options.language, "source" to options.source) ?: return
        work.launch { autosave() }
        jobs = jobs.copy(captions = CaptionsStatus("starting", 0f, false, null), busy = true)
        watchJobs()
    }

    /** Only the speech model, for later. */
    fun downloadModel(quality: String) {
        edit("download_model", "quality" to quality) ?: return
        jobs = jobs.copy(model = ModelJob(quality, 0f, false, null), busy = true)
        watchJobs()
    }

    /** What the fine background removal needs to export. */
    fun downloadCutoutModel(quality: String = Cutout.FINE) {
        edit("download_cutout_model", "quality" to quality) ?: return
        jobs = jobs.copy(cutoutModel = ModelJob(quality, 0f, false, null), busy = true)
        watchJobs()
    }

    /** "export", "captions", "model" or "cutout_model". */
    fun cancel(job: String) { run(patch("op" to "cancel", "job" to job)) }

    /** Forgets a finished job. */
    fun clear(job: String) {
        jobChanges++
        // Not an edit: a drag goes on.
        run(patch("op" to "clear", "job" to job))
        jobs = when (job) {
            "export" -> jobs.copy(export = null)
            "captions" -> jobs.copy(captions = null)
            "cutout_model" -> jobs.copy(cutoutModel = null)
            else -> jobs.copy(model = null)
        }
        // A model may have been downloaded.
        if (job != "export") loadCatalog()
    }

    // ------------------------------------------------------------------------------------------------------

    fun close() {
        if (closed) return
        cancelVoiceOver()
        cancelImport()
        endLive()
        pause()
        listOf("export", "captions", "model", "cutout_model").forEach(::cancel)
        closed = true
        frames.close()
        changes.close()
        watching?.cancel()
        autosaving.cancel()
        pictures.stop()
        // Every call with the handle runs in one of these: free the engine
        // after the last one.
        work.launch {
            val closing = coroutineContext.job
            work.coroutineContext.job.children.filter { it != closing }.forEach { it.join() }
            withContext(Dispatchers.IO) {
                players.forEach { it.join() }
                Engine.destroy(handle)
            }
            alive.update { it - 1 }
            work.cancel()
        }
    }

    companion object {
        private val alive = MutableStateFlow(0)
        /** How many are open or still closing: their files may not be in a saved project yet. */
        val open: StateFlow<Int> get() = alive
    }
}
