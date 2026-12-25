package app.opencut.android.panels

import android.content.ActivityNotFoundException
import android.media.MediaPlayer
import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.activity.result.contract.ActivityResultContracts.PickVisualMedia
import androidx.annotation.StringRes
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import app.opencut.android.Editor
import app.opencut.android.EditorUi
import app.opencut.android.ImportTarget
import app.opencut.android.LocalEditorUi
import app.opencut.android.Media
import app.opencut.android.Panel
import app.opencut.android.Place
import app.opencut.android.R
import app.opencut.android.formatTime
import app.opencut.android.ui.ChipRow
import app.opencut.android.ui.ConfirmDialog
import app.opencut.android.ui.EmptyState
import app.opencut.android.ui.Hint
import app.opencut.android.ui.IconAction
import app.opencut.android.ui.Palette
import app.opencut.android.ui.PanelFrame
import app.opencut.android.ui.PickGrid
import app.opencut.android.ui.PrimaryButton
import app.opencut.android.ui.Radius
import app.opencut.android.ui.SecondaryButton
import app.opencut.android.ui.Space
import app.opencut.android.ui.TextDialog
import app.opencut.android.ui.ToolButton
import app.opencut.android.ui.ToolStrip
import kotlinx.coroutines.launch

/** The panels here that work. Until one is listed, the toolbar has no button for it. */
val mediaPanelsReady: Set<Panel> = setOf(Panel.Import, Panel.Library, Panel.Replace)

// --- The phone's pickers --------------------------------------------------

private val AnyMedia = arrayOf("video/*", "image/*", "audio/*", "application/ogg")
private val Sounds = arrayOf("audio/*", "application/ogg")

/**
 * The phone's pickers. The first four take several files, for the target
 * given (see `Editor.import`); the others one, for what they are named after.
 */
internal class Pickers(
    val pictures: (target: String) -> Unit,
    val videos: (target: String) -> Unit,
    val sounds: (target: String) -> Unit,
    /** Anything, from any folder or cloud app. */
    val files: (target: String) -> Unit,
    /** Another file for a clip; only [sound] for one without a picture. */
    val replace: (clip: Long, sound: Boolean) -> Unit,
    /** Another file for one of the library. */
    val relink: (media: Long) -> Unit,
    /** What shows behind this main-track clip; see `Editor.putBehind`. */
    val behind: (clip: Long) -> Unit,
    val openSubtitles: () -> Unit,
    val saveSubtitles: () -> Unit,
)

/** Made once, by the editor's screen. */
internal val LocalPickers = staticCompositionLocalOf<Pickers> { error("only inside EditorScreen") }

/**
 * For the editor's screen, not for panels: the picker is another app, ours
 * may be ended and started again under it, and then no panel is open that
 * would take the answer. What it is for is saved along.
 */
@Composable
internal fun rememberPickers(editor: Editor, ui: EditorUi): Pickers {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var target by rememberSaveable { mutableStateOf(ImportTarget.Main.key) }
    var clip by rememberSaveable { mutableStateOf<Long?>(null) }
    var media by rememberSaveable { mutableStateOf<Long?>(null) }
    var front by rememberSaveable { mutableStateOf<Long?>(null) }

    fun several(uris: List<Uri>) {
        if (uris.isEmpty()) return
        editor.import(uris, target)
        // Their work is done.
        if (ui.panel == Panel.Import || ui.panel == Panel.Music) ui.closePanel()
    }
    val visual = rememberLauncherForActivityResult(ActivityResultContracts.PickMultipleVisualMedia(), ::several)
    val documents = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments(), ::several)
    fun other(uri: Uri?) {
        val (clipNow, mediaNow, frontNow) = Triple(clip, media, front)
        when {
            uri == null -> {}
            frontNow != null -> editor.putBehind(frontNow, uri)
            clipNow != null -> editor.replaceMedia(clipNow, uri)
            mediaNow != null -> editor.relink(mediaNow, uri)
        }
    }
    val oneVisual = rememberLauncherForActivityResult(PickVisualMedia(), ::other)
    val oneFile = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument(), ::other)
    val subtitles = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { if (it != null) editor.importSrt(it) }
    val newSubtitles = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/x-subrip")) { uri ->
        if (uri != null) scope.launch {
            val saved = editor.exportSrt(uri)
            editor.message = context.getString(if (saved) R.string.text_srt_saved else R.string.engine_error_cannot_save)
        }
    }
    val open = rememberOpener(editor)
    return remember(editor) {
        Pickers(
            pictures = { target = it; open { visual.launch(PickVisualMediaRequest(PickVisualMedia.ImageAndVideo)) } },
            videos = { target = it; open { visual.launch(PickVisualMediaRequest(PickVisualMedia.VideoOnly)) } },
            sounds = { target = it; open { documents.launch(Sounds) } },
            files = { target = it; open { documents.launch(AnyMedia) } },
            replace = { id, sound ->
                clip = id
                media = null
                front = null
                open {
                    if (sound) oneFile.launch(Sounds)
                    else oneVisual.launch(PickVisualMediaRequest(PickVisualMedia.ImageAndVideo))
                }
            },
            relink = {
                clip = null
                media = it
                front = null
                open { oneFile.launch(AnyMedia) }
            },
            behind = {
                front = it
                open { oneVisual.launch(PickVisualMediaRequest(PickVisualMedia.ImageAndVideo)) }
            },
            // Few apps know what an SRT file is, so any can be picked.
            openSubtitles = { open { subtitles.launch(arrayOf("*/*")) } },
            saveSubtitles = { open { newSubtitles.launch("${context.getString(R.string.text_srt_name)}.srt") } },
        )
    }
}

/** Runs what opens another app, and says so when there is none for it. */
@Composable
internal fun rememberOpener(editor: Editor): (() -> Unit) -> Unit {
    val none = stringResource(R.string.media_no_app)
    return { launch ->
        try {
            launch()
        } catch (_: ActivityNotFoundException) {
            editor.message = none
        }
    }
}

// --- Import ---------------------------------------------------------------

/** What the "+" on the timeline opens. `LocalEditorUi.current.importTarget` says where the picture goes. */
@Composable
fun ImportPanel(editor: Editor, onClose: () -> Unit) {
    val ui = LocalEditorUi.current
    val pickers = LocalPickers.current
    val overlay = ui.importTarget == ImportTarget.Overlay
    var atPlayhead by rememberSaveable { mutableStateOf(false) }
    val target = if (overlay) ImportTarget.Overlay.key else if (atPlayhead) "insert" else ImportTarget.Main.key
    PanelFrame(stringResource(R.string.media_add), onClose) {
        if (overlay) {
            Hint(stringResource(R.string.media_overlay_hint))
        } else {
            ChipRow(
                listOf(stringResource(R.string.media_at_end) to false, stringResource(R.string.media_at_playhead) to true),
                atPlayhead,
                { atPlayhead = it },
            )
        }
        PrimaryButton(stringResource(R.string.media_add_video), { pickers.pictures(target) }, Modifier.fillMaxWidth(), icon = R.drawable.ic_film)
        SecondaryButton(
            stringResource(R.string.media_add_sound), { pickers.sounds(ImportTarget.Audio.key) },
            Modifier.fillMaxWidth(), icon = R.drawable.ic_music,
        )
        SecondaryButton(stringResource(R.string.media_add_files), { pickers.files(target) }, Modifier.fillMaxWidth(), icon = R.drawable.ic_folder_open)
        if (editor.timeline.media.isNotEmpty()) {
            SecondaryButton(
                stringResource(R.string.media_from_project), { ui.open(Panel.Library) },
                Modifier.fillMaxWidth(), icon = R.drawable.ic_layout_grid,
            )
        }
    }
}

// --- Library --------------------------------------------------------------

private enum class Show(@StringRes val label: Int, val fits: (Media) -> Boolean) {
    All(R.string.media_all, { true }),
    Videos(R.string.media_videos, { it.hasVideo && !it.still }),
    Photos(R.string.media_photos, { it.still }),
    Sounds(R.string.media_sounds, { !it.hasVideo }),
    Unused(R.string.media_unused, { !it.used }),
}

/** Everything imported into the project. */
@Composable
fun LibraryPanel(editor: Editor, onClose: () -> Unit) {
    val all = editor.timeline.media
    var show by rememberSaveable { mutableStateOf(Show.All) }
    var pickedId by rememberSaveable { mutableStateOf<Long?>(null) }
    // Newest first.
    val shown = all.filter(show.fits).asReversed()
    val picked = shown.firstOrNull { it.id == pickedId }
    val pickers = LocalPickers.current
    val listening = rememberListening(editor)
    // The button that stops it is gone.
    LaunchedEffect(picked?.id) { listening.stop() }

    PanelFrame(stringResource(R.string.media_library), onClose, scroll = false) {
        if (picked != null) {
            LibraryTools(editor, picked, listening) { pickedId = null }
        } else {
            Row(horizontalArrangement = Arrangement.spacedBy(Space.sm), verticalAlignment = Alignment.CenterVertically) {
                IconAction(R.drawable.ic_plus, stringResource(R.string.media_import), { pickers.files("library") }, tint = Palette.Primary)
                ChipRow(Show.entries.map { stringResource(it.label) to it }, show, { show = it }, Modifier.weight(1f))
            }
            val missing = all.count { it.missing }
            if (missing > 0) {
                Text(
                    pluralStringResource(R.plurals.media_missing_count, missing, missing),
                    color = Palette.Destructive,
                    style = MaterialTheme.typography.bodySmall,
                )
            }
            if (show == Show.Unused && shown.isNotEmpty()) {
                SecondaryButton(
                    pluralStringResource(R.plurals.media_remove_unused, shown.size, shown.size),
                    editor::removeUnusedMedia, Modifier.fillMaxWidth(), icon = R.drawable.ic_trash_2,
                )
            }
        }
        if (shown.isEmpty()) {
            EmptyState(
                R.drawable.ic_folder_open,
                stringResource(if (all.isEmpty()) R.string.media_empty else R.string.media_none_here),
            )
        } else {
            PickGrid(shown, picked, { pickedId = if (it.id == pickedId) null else it.id }, { it.name }) { MediaPicture(editor, it) }
        }
    }
}

/** What can be done with the file picked in the library. */
@Composable
private fun LibraryTools(editor: Editor, media: Media, listening: Listening, onDone: () -> Unit) {
    var renaming by remember(media.id) { mutableStateOf(false) }
    var removing by remember(media.id) { mutableStateOf(false) }
    val pickers = LocalPickers.current
    ToolStrip {
        IconAction(R.drawable.ic_x, stringResource(R.string.media_unpick), onDone, Modifier.align(Alignment.CenterVertically))
        if (!media.missing) {
            if (media.hasVideo) {
                ToolButton(R.drawable.ic_plus, stringResource(R.string.media_insert), { editor.addMedia(media.id, Place.Main) })
                ToolButton(R.drawable.ic_arrow_right_to_line, stringResource(R.string.media_append), { editor.addMedia(media.id, Place.End) })
                ToolButton(R.drawable.ic_layers, stringResource(R.string.media_overlay), { editor.addMedia(media.id, ImportTarget.Overlay.key) })
            }
            if (media.hasAudio) {
                ToolButton(
                    if (media.hasVideo) R.drawable.ic_audio_lines else R.drawable.ic_plus,
                    stringResource(if (media.hasVideo) R.string.media_only_sound else R.string.media_insert),
                    { editor.addMedia(media.id, ImportTarget.Audio.key) },
                )
                val on = listening.media == media.id
                ToolButton(
                    if (on) R.drawable.ic_square else R.drawable.ic_headphones,
                    stringResource(if (on) R.string.media_stop else R.string.media_listen),
                    { listening.toggle(media) },
                    active = on,
                )
            }
        }
        ToolButton(
            if (media.missing) R.drawable.ic_search else R.drawable.ic_replace,
            stringResource(if (media.missing) R.string.media_find else R.string.media_swap),
            { pickers.relink(media.id) },
        )
        ToolButton(R.drawable.ic_pencil, stringResource(R.string.media_rename), { renaming = true })
        ToolButton(
            R.drawable.ic_trash_2, stringResource(R.string.media_remove),
            // Undo brings it back, but clips going with it would be a surprise.
            { if (media.used) removing = true else editor.removeMedia(media.id) },
        )
    }
    if (renaming) {
        TextDialog(
            stringResource(R.string.media_rename), media.name, stringResource(R.string.media_rename),
            { editor.renameMedia(media.id, it) }, { renaming = false },
        )
    }
    if (removing) {
        ConfirmDialog(
            stringResource(R.string.media_remove_title), stringResource(R.string.media_remove_text, media.name),
            stringResource(R.string.media_remove), { editor.removeMedia(media.id) }, { removing = false }, destructive = true,
        )
    }
}

/** A file as a card: its picture or its outline, how long it is, and whether it is lost. */
@Composable
private fun MediaPicture(editor: Editor, media: Media) {
    Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
        val picture = if (media.hasVideo) editor.thumbnail(media.id) else null
        when {
            media.missing -> Icon(
                painterResource(R.drawable.ic_triangle_alert), stringResource(R.string.media_missing),
                Modifier.size(24.dp), tint = Palette.Destructive,
            )
            picture != null -> Image(picture.asImageBitmap(), null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
            media.hasVideo -> Icon(painterResource(R.drawable.ic_film), null, Modifier.size(24.dp), tint = Palette.MutedForeground)
            else -> Outline(editor, media, Modifier.fillMaxWidth().height(32.dp).padding(horizontal = 6.dp))
        }
        if (!media.still) {
            Text(
                formatTime(media.duration).substringBefore('.'),
                Modifier.align(Alignment.BottomEnd).padding(Space.xs).clip(Radius.sm).background(Color.Black.copy(alpha = 0.6f)).padding(horizontal = 4.dp),
                color = Color.White,
                style = MaterialTheme.typography.labelSmall,
            )
        }
    }
}

/** All of a sound as bars. */
@Composable
internal fun Outline(editor: Editor, media: Media, modifier: Modifier = Modifier) {
    val peaks = editor.waveform(media.id)
    Canvas(modifier) {
        val step = 3.dp.toPx()
        val bars = (size.width / step).toInt().coerceAtLeast(1)
        for (bar in 0 until bars) {
            val from = (peaks.size.toLong() * bar / bars).toInt()
            val to = (peaks.size.toLong() * (bar + 1) / bars).toInt().coerceIn(minOf(from + 1, peaks.size), peaks.size)
            var peak = 0f
            for (index in from until to) peak = maxOf(peak, peaks[index])
            val tall = (peak * size.height).coerceIn(step / 2, size.height)
            drawRoundRect(
                Palette.TrackAudio, Offset(bar * step, (size.height - tall) / 2), Size(step * 0.65f, tall), CornerRadius(step / 3),
            )
        }
    }
}

// --- Listening to a file --------------------------------------------------

/** Plays a file of the library by itself, one at a time. */
internal class Listening(private val editor: Editor, private val unreadable: String) {
    /** The one being heard. */
    var media by mutableStateOf<Long?>(null)
        private set
    private var player: MediaPlayer? = null

    fun toggle(wanted: Media) {
        val same = media == wanted.id
        stop()
        if (same) return
        // Not over the timeline's own sound.
        editor.pause()
        val next = MediaPlayer()
        player = next
        media = wanted.id
        val started = runCatching {
            next.setOnPreparedListener { it.start() }
            next.setOnCompletionListener { stop() }
            next.setOnErrorListener { _, _, _ -> fail(); true }
            next.setDataSource(wanted.path)
            next.prepareAsync()
        }
        if (started.isFailure) fail()
    }

    private fun fail() {
        stop()
        editor.message = unreadable
    }

    fun stop() {
        media = null
        player?.release()
        player = null
    }
}

/** It goes quiet when the timeline plays, and when the panel or the app goes away. */
@Composable
internal fun rememberListening(editor: Editor): Listening {
    val unreadable = stringResource(R.string.engine_error_cannot_read)
    val listening = remember(editor) { Listening(editor, unreadable) }
    DisposableEffect(listening) { onDispose { listening.stop() } }
    LifecycleEventEffect(Lifecycle.Event.ON_STOP) { listening.stop() }
    LaunchedEffect(editor.playing) { if (editor.playing) listening.stop() }
    return listening
}

// --- Replace --------------------------------------------------------------

/** Another file in the selected clip's place. */
@Composable
fun ReplacePanel(editor: Editor, onClose: () -> Unit) {
    val clip = editor.timeline.selectedClip ?: return
    val sound = editor.timeline.laneOf(clip)?.kind == "audio" || !clip.hasVideo
    val pickers = LocalPickers.current
    // The engine takes only what suits the clip's track.
    val fitting = editor.timeline.media.filter { !it.missing && if (sound) it.hasAudio else it.hasVideo }.asReversed()
    PanelFrame(stringResource(R.string.media_replace), onClose, scroll = false) {
        SecondaryButton(
            stringResource(R.string.media_replace_pick),
            { pickers.replace(clip.id, sound) },
            Modifier.fillMaxWidth(),
            icon = if (sound) R.drawable.ic_file_audio else R.drawable.ic_film,
        )
        Hint(stringResource(R.string.media_replace_hint))
        PickGrid(
            fitting, fitting.firstOrNull { it.id == clip.media },
            { if (it.id != clip.media) editor.replaceMedia(clip.id, it.id) }, { it.name },
        ) { MediaPicture(editor, it) }
    }
}
