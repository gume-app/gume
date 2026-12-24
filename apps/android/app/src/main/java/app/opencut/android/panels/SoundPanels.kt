package app.opencut.android.panels

import android.Manifest
import android.app.Activity
import android.content.Context
import android.content.ContextWrapper
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.provider.Settings
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.core.content.ContextCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import app.opencut.android.Clip
import app.opencut.android.Editor
import app.opencut.android.MAIN_TRACK
import app.opencut.android.Media
import app.opencut.android.Panel
import app.opencut.android.R
import app.opencut.android.VoiceOver
import app.opencut.android.formatTime
import app.opencut.android.patch
import app.opencut.android.ui.ChipRow
import app.opencut.android.ui.EmptyState
import app.opencut.android.ui.Hint
import app.opencut.android.ui.IconAction
import app.opencut.android.ui.Palette
import app.opencut.android.ui.PanelFrame
import app.opencut.android.ui.PrimaryButton
import app.opencut.android.ui.Radius
import app.opencut.android.ui.SecondaryButton
import app.opencut.android.ui.SectionLabel
import app.opencut.android.ui.Space
import app.opencut.android.ui.SwitchRow
import app.opencut.android.ui.ValueSlider
import app.opencut.android.ui.rememberTick
import kotlinx.coroutines.delay
import kotlin.math.log10
import kotlin.math.roundToInt

/** The panels here that work. Until one is listed, the toolbar has no button for it. */
val soundPanelsReady: Set<Panel> = setOf(Panel.Volume, Panel.SoundTools, Panel.Beats, Panel.VoiceOver, Panel.Music)

/** What another clip, picked with a sound panel open, may turn out to be. */
@Composable
private fun Silent() = EmptyState(R.drawable.ic_volume_x, stringResource(R.string.sound_silent))

/** These controls change everything selected, like the desktop's. */
@Composable
private fun TogetherHint(editor: Editor) {
    val count = editor.timeline.selection.size
    if (count > 1) Hint(pluralStringResource(R.plurals.sound_together, count, count))
}

// --- Volume ---------------------------------------------------------------

/** Volume and fades of the clip, and the track it is on. */
@Composable
fun VolumePanel(editor: Editor, onClose: () -> Unit) {
    val clip = editor.timeline.selectedClip ?: return
    var tab by rememberSaveable { mutableIntStateOf(0) }
    ShowClip(editor, clip)
    PanelFrame(
        stringResource(R.string.sound_volume), onClose,
        tabs = listOf(stringResource(R.string.sound_clip), stringResource(R.string.sound_track)),
        tab = tab,
        onTab = { tab = it },
    ) {
        when {
            tab == 1 -> TrackVolume(editor, clip)
            clip.hasAudio -> ClipVolume(editor, clip)
            else -> Silent()
        }
    }
}

@Composable
private fun ClipVolume(editor: Editor, clip: Clip) {
    val limits = editor.catalog.limits
    val volume = clip.volumeAt(editor.playhead).toFloat()
    val keyframed = clip.isKeyframed(VOLUME)
    // With keyframes it may be silent only for a moment.
    val silent = !keyframed && clip.volume == 0.0
    val here = editor.playhead in clip.start..clip.end
    val pinned = here && clip.hasKeyframe(VOLUME, editor.playhead)
    val seconds = stringResource(R.string.sound_seconds)

    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        IconAction(
            if (silent) R.drawable.ic_volume_x else R.drawable.ic_volume_2,
            stringResource(if (silent) R.string.sound_unmute else R.string.sound_mute),
            { editor.setMuted(editor.timeline.selection, !silent) },
        )
        ValueSlider(
            stringResource(R.string.sound_volume), volume,
            { editor.setVolume(clip.id, it.toDouble(), together = true, live = true) },
            Modifier.weight(1f),
            range = limits.volume.toFloats(),
            default = 1f,
            // It would set a keyframe at the clip's nearest end.
            enabled = here || !keyframed,
            onFinished = editor::endLive,
        )
        IconAction(
            if (pinned) R.drawable.ic_diamond_fill else R.drawable.ic_diamond,
            stringResource(if (pinned) R.string.sound_keyframe_remove else R.string.sound_keyframe_add),
            { editor.toggleKeyframe(clip.id, VOLUME) },
            // Elsewhere there is nothing of the clip to pin.
            enabled = here,
            tint = if (pinned) Palette.Primary else Palette.Foreground,
        )
    }
    TogetherHint(editor)
    if (keyframed) {
        Hint(stringResource(R.string.sound_keyframed))
        SecondaryButton(stringResource(R.string.sound_keyframes_clear), { editor.clearKeyframes(clip.id, VOLUME) }, Modifier.fillMaxWidth())
    }

    val longest = ((if (clip.soundIsOver) clip.duration else clip.soundEnd - clip.soundStart) / 2).coerceIn(0.1, limits.fade.endInclusive).toFloat()
    ValueSlider(
        stringResource(R.string.sound_fade_in), clip.fadeIn.toFloat(),
        { editor.setFades(clip.id, it.toDouble(), clip.fadeOut, live = true) },
        range = 0f..longest, default = 0f, format = { seconds.format(it) }, onFinished = editor::endLive,
    )
    ValueSlider(
        stringResource(R.string.sound_fade_out), clip.fadeOut.toFloat(),
        { editor.setFades(clip.id, clip.fadeIn, it.toDouble(), live = true) },
        range = 0f..longest, default = 0f, format = { seconds.format(it) }, onFinished = editor::endLive,
    )
    if (clip.canDetachAudio) {
        SecondaryButton(
            stringResource(R.string.sound_detach),
            { editor.detachAudio(clip.id) },
            Modifier.fillMaxWidth(),
            icon = R.drawable.ic_unlink,
        )
    }
}

/** The engine's name for it. */
private const val VOLUME = "Volume"

@Composable
private fun TrackVolume(editor: Editor, clip: Clip) {
    val timeline = editor.timeline
    val lane = timeline.laneOf(clip)
    val track = lane?.id ?: MAIN_TRACK
    val range = editor.catalog.limits.volume.toFloats()
    ValueSlider(
        stringResource(R.string.sound_track_volume), (lane?.volume ?: timeline.mainTrack.volume).toFloat(),
        { editor.setTrackVolume(track, it.toDouble(), live = true) },
        range = range, default = 1f, onFinished = editor::endLive,
    )
    SwitchRow(
        stringResource(R.string.sound_track_mute),
        lane?.muted ?: timeline.mainTrack.muted,
        { editor.setTrackMuted(track, it) },
    )
    if (lane?.kind == "audio") {
        SwitchRow(
            stringResource(R.string.sound_duck), lane.duck, { editor.setDuck(lane.id, it) },
            hint = stringResource(R.string.sound_duck_hint),
        )
    }
    ValueSlider(
        stringResource(R.string.sound_master_volume), timeline.masterVolume.toFloat(),
        { editor.setMasterVolume(it.toDouble(), live = true) },
        range = range, default = 1f, onFinished = editor::endLive,
    )
}

private fun ClosedFloatingPointRange<Double>.toFloats() = start.toFloat()..endInclusive.toFloat()

// --- Voice tools ----------------------------------------------------------

/** Noise removal, equalizer, voices, pan, loudness. */
@Composable
fun SoundToolsPanel(editor: Editor, onClose: () -> Unit) {
    val clip = editor.timeline.selectedClip ?: return
    val sound = clip.sound
    var tab by rememberSaveable { mutableIntStateOf(0) }
    val untouched = patch("pan" to 0.0, "denoise" to 0.0, "normalize" to false, "equalizer" to "Flat", "voice" to "None")
    val touched = sound.pan != 0.0 || sound.denoise != 0.0 || sound.normalize || clip.measuring ||
        sound.equalizer != "Flat" || sound.voice != "None"
    PanelFrame(
        stringResource(R.string.sound_tools), onClose,
        tabs = listOf(stringResource(R.string.sound_clean_up), stringResource(R.string.sound_effects)),
        tab = tab,
        onTab = { tab = it },
        onReset = if (touched) ({ editor.setSound(clip.id, untouched, together = true) }) else null,
    ) {
        when {
            !clip.hasAudio -> Silent()
            tab == 0 -> CleanUp(editor, clip)
            else -> VoiceEffects(editor, clip)
        }
    }
}

@Composable
private fun CleanUp(editor: Editor, clip: Clip) {
    val sound = clip.sound
    TogetherHint(editor)
    ValueSlider(
        stringResource(R.string.sound_denoise), sound.denoise.toFloat(),
        { editor.setSound(clip.id, patch("denoise" to it), together = true, live = true) },
        default = 0f, onFinished = editor::endLive,
    )
    SwitchRow(
        stringResource(R.string.sound_normalize),
        sound.normalize || clip.measuring,
        { editor.setNormalized(clip.id, it, together = true) },
        hint = when {
            clip.measuring -> stringResource(R.string.sound_measuring)
            sound.normalize -> stringResource(R.string.sound_gain, 20 * log10(sound.normalizeGain.coerceAtLeast(1e-6)))
            else -> stringResource(R.string.sound_normalize_hint)
        },
    )
    val center = stringResource(R.string.sound_pan_center)
    val left = stringResource(R.string.sound_pan_left)
    val right = stringResource(R.string.sound_pan_right)
    ValueSlider(
        stringResource(R.string.sound_pan), sound.pan.toFloat(),
        { editor.setSound(clip.id, patch("pan" to it), together = true, live = true) },
        range = -1f..1f,
        default = 0f,
        format = {
            val share = (it * 100).roundToInt()
            if (share == 0) center else if (share < 0) left.format(-share) else right.format(share)
        },
        onFinished = editor::endLive,
    )
}

@Composable
private fun VoiceEffects(editor: Editor, clip: Clip) {
    val catalog = editor.catalog
    TogetherHint(editor)
    SectionLabel(stringResource(R.string.sound_voice))
    ChipRow(
        catalog.voices.map { it.label to it.value }, clip.sound.voice,
        { editor.setSound(clip.id, patch("voice" to it), together = true) },
    )
    SectionLabel(stringResource(R.string.sound_equalizer))
    ChipRow(
        catalog.equalizers.map { it.label to it.value }, clip.sound.equalizer,
        { editor.setSound(clip.id, patch("equalizer" to it), together = true) },
    )
    Hint(stringResource(R.string.sound_effects_hint))
}

// --- Beats ----------------------------------------------------------------

/** Marks the beats of the clip's music, for cuts to land on. */
@Composable
fun BeatsPanel(editor: Editor, onClose: () -> Unit) {
    val clip = editor.timeline.selectedClip ?: return
    PanelFrame(stringResource(R.string.sound_beats), onClose) {
        if (!clip.hasAudio) {
            Silent()
            return@PanelFrame
        }
        SwitchRow(
            stringResource(R.string.sound_beats_show),
            clip.beatsShown,
            { editor.toggleBeats(clip.id) },
            hint = stringResource(R.string.sound_beats_hint),
        )
        if (clip.findingBeats) {
            LinearProgressIndicator(Modifier.fillMaxWidth())
            Hint(stringResource(R.string.sound_beats_finding))
        }
        if (clip.beatsShown && !clip.findingBeats && clip.beats.isEmpty()) Hint(stringResource(R.string.sound_beats_elsewhere))
        if (clip.beats.isNotEmpty()) {
            val beats = clip.beats.map { clip.start + it }.sorted()
            val before = beats.lastOrNull { it < editor.playhead - SAME_MOMENT }
            val after = beats.firstOrNull { it > editor.playhead + SAME_MOMENT }
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                IconAction(
                    R.drawable.ic_step_back, stringResource(R.string.sound_beat_before),
                    { before?.let(editor::seek) }, enabled = before != null,
                )
                Text(
                    pluralStringResource(R.plurals.sound_beats_count, beats.size, beats.size),
                    Modifier.padding(horizontal = Space.sm),
                    color = Palette.Foreground,
                    style = MaterialTheme.typography.bodyMedium,
                )
                IconAction(
                    R.drawable.ic_step_forward, stringResource(R.string.sound_beat_after),
                    { after?.let(editor::seek) }, enabled = after != null,
                )
            }
        }
    }
}

/** Nearer than this the playhead is on the beat, in seconds. */
private const val SAME_MOMENT = 0.01

// --- Voice-over -----------------------------------------------------------

private const val COUNTDOWN = 3

/** [Blocked]: Android won't ask again, only its settings can allow it. */
private enum class Refusal { Asked, Blocked }

/** Records the microphone while the timeline plays, as a new sound at the playhead. */
@Composable
fun VoiceOverPanel(editor: Editor, onClose: () -> Unit) {
    val context = LocalContext.current
    val tick = rememberTick()
    var countdown by remember { mutableStateOf<Int?>(null) }
    var refusal by remember { mutableStateOf<Refusal?>(null) }
    var muted by rememberSaveable { mutableStateOf(false) }
    val take = editor.voiceOver

    fun begin() {
        refusal = null
        editor.pause()
        countdown = COUNTDOWN
    }
    val ask = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        val again = context.activity()?.shouldShowRequestPermissionRationale(Manifest.permission.RECORD_AUDIO) == true
        if (granted) begin() else refusal = if (again) Refusal.Asked else Refusal.Blocked
    }
    LaunchedEffect(countdown) {
        val left = countdown ?: return@LaunchedEffect
        tick()
        delay(1000)
        if (left > 1) {
            countdown = left - 1
        } else {
            editor.startVoiceOver(muted)
            countdown = null
        }
    }
    // Leaving the panel ends the take and keeps it: it can't be said again.
    DisposableEffect(editor) {
        onDispose { if (editor.voiceOver != null) editor.stopVoiceOver() }
    }
    LifecycleEventEffect(Lifecycle.Event.ON_STOP) { countdown = null }
    // Back from the system's settings.
    LifecycleEventEffect(Lifecycle.Event.ON_RESUME) { if (context.mayRecord()) refusal = null }

    PanelFrame(stringResource(R.string.sound_voice_over), onClose) {
        val left = countdown
        when {
            take != null -> Recording(editor, take)
            left != null -> Column(
                Modifier.fillMaxWidth(),
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.spacedBy(Space.sm),
            ) {
                val said = stringResource(R.string.sound_starting_in, left)
                Text(
                    "$left",
                    Modifier.clearAndSetSemantics {
                        contentDescription = said
                        liveRegion = LiveRegionMode.Assertive
                    },
                    color = Palette.Primary,
                    style = MaterialTheme.typography.displayLarge,
                )
                SecondaryButton(stringResource(R.string.shell_cancel), { countdown = null }, Modifier.fillMaxWidth())
            }
            else -> {
                PrimaryButton(
                    stringResource(R.string.sound_record),
                    { if (context.mayRecord()) begin() else ask.launch(Manifest.permission.RECORD_AUDIO) },
                    Modifier.fillMaxWidth(),
                    icon = R.drawable.ic_mic,
                )
                when (refusal) {
                    null -> Hint(stringResource(R.string.sound_record_hint, formatTime(editor.playhead)))
                    Refusal.Asked -> Refused(stringResource(R.string.sound_mic_needed))
                    Refusal.Blocked -> {
                        Refused(stringResource(R.string.sound_mic_blocked))
                        SecondaryButton(
                            stringResource(R.string.sound_open_settings), context::openAppSettings,
                            Modifier.fillMaxWidth(), icon = R.drawable.ic_settings,
                        )
                    }
                }
                SwitchRow(
                    stringResource(R.string.sound_record_muted), muted, { muted = it },
                    hint = stringResource(if (muted) R.string.sound_record_muted_hint else R.string.sound_headphones_hint),
                )
            }
        }
    }
}

@Composable
private fun Refused(text: String) = Text(
    text,
    Modifier.semantics { liveRegion = LiveRegionMode.Polite },
    color = Palette.Destructive,
    style = MaterialTheme.typography.bodyMedium,
)

/** The take under way: how long it is, how loud, and its end. */
@Composable
private fun Recording(editor: Editor, take: VoiceOver) {
    KeepScreenOn()
    val name = stringResource(R.string.sound_recording)
    Row(
        Modifier.fillMaxWidth().semantics(mergeDescendants = true) { contentDescription = name },
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Space.md),
    ) {
        Box(Modifier.size(12.dp).clip(CircleShape).background(Palette.Destructive))
        Text(formatTime(take.seconds), color = Palette.Foreground, style = MaterialTheme.typography.headlineMedium)
    }
    // Turns red just before the sound breaks up.
    Box(Modifier.fillMaxWidth().height(8.dp).clip(CircleShape).background(Palette.Accent)) {
        val color = if (take.level > 0.95f) Palette.Destructive else Palette.Primary
        Box(Modifier.fillMaxHeight().fillMaxWidth(take.level.coerceIn(0f, 1f)).background(color))
    }
    PrimaryButton(stringResource(R.string.sound_stop), editor::stopVoiceOver, Modifier.fillMaxWidth(), icon = R.drawable.ic_square)
    SecondaryButton(stringResource(R.string.sound_discard), editor::cancelVoiceOver, Modifier.fillMaxWidth(), icon = R.drawable.ic_trash_2)
}

private fun Context.mayRecord() =
    ContextCompat.checkSelfPermission(this, Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED

private fun Context.openAppSettings() {
    val page = Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", packageName, null))
    runCatching { startActivity(page) }
}

private tailrec fun Context.activity(): Activity? = when (this) {
    is Activity -> this
    is ContextWrapper -> baseContext.activity()
    else -> null
}

/** How many things keep the screen on: one that ends must not end the others'. */
private var awake = 0

/** For what must not be cut short by the screen going dark. */
@Composable
internal fun KeepScreenOn() {
    val view = LocalView.current
    DisposableEffect(view) {
        awake++
        view.keepScreenOn = true
        onDispose { view.keepScreenOn = --awake > 0 }
    }
}

// --- Music ----------------------------------------------------------------

/** Music and sounds, onto an audio track at the playhead. */
@Composable
fun MusicPanel(editor: Editor, onClose: () -> Unit) {
    val pickers = LocalPickers.current
    val listening = rememberListening(editor)
    // Newest first.
    val sounds = editor.timeline.media.filter { it.hasAudio && !it.hasVideo && !it.missing }.asReversed()
    PanelFrame(stringResource(R.string.sound_music), onClose) {
        PrimaryButton(
            stringResource(R.string.sound_pick), { pickers.sounds("audio") },
            Modifier.fillMaxWidth(), icon = R.drawable.ic_file_audio,
        )
        SecondaryButton(
            stringResource(R.string.sound_from_video), { pickers.videos("audio") },
            Modifier.fillMaxWidth(), icon = R.drawable.ic_film,
        )
        Hint(stringResource(R.string.sound_pick_hint))
        if (sounds.isNotEmpty()) SectionLabel(stringResource(R.string.sound_in_project))
        sounds.forEach { media ->
            SoundRow(editor, media, listening) {
                editor.addMedia(media.id, "audio")
                onClose()
            }
        }
    }
}

/** A sound to listen to and to use. */
@Composable
private fun SoundRow(editor: Editor, media: Media, listening: Listening, onAdd: () -> Unit) {
    val on = listening.media == media.id
    Row(
        Modifier.fillMaxWidth().clip(Radius.md).background(Palette.Secondary).padding(vertical = Space.xs),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        IconAction(
            if (on) R.drawable.ic_square else R.drawable.ic_play,
            stringResource(if (on) R.string.media_listen_stop else R.string.media_listen_to, media.name),
            { listening.toggle(media) },
        )
        Column(Modifier.weight(1f)) {
            Row(horizontalArrangement = Arrangement.spacedBy(Space.sm)) {
                Text(
                    media.name, Modifier.weight(1f),
                    color = Palette.Foreground, style = MaterialTheme.typography.bodySmall,
                    maxLines = 1, overflow = TextOverflow.Ellipsis,
                )
                Text(formatTime(media.duration), color = Palette.MutedForeground, style = MaterialTheme.typography.labelSmall)
            }
            Outline(editor, media, Modifier.fillMaxWidth().height(20.dp))
        }
        IconAction(R.drawable.ic_plus, stringResource(R.string.sound_add, media.name), onAdd, tint = Palette.Primary)
    }
}
