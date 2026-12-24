package app.opencut.android.panels

import androidx.annotation.DrawableRes
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import app.opencut.android.Animation
import app.opencut.android.Clip
import app.opencut.android.Editor
import app.opencut.android.LocalEditorUi
import app.opencut.android.MAIN_TRACK
import app.opencut.android.Panel
import app.opencut.android.R
import app.opencut.android.patch
import app.opencut.android.ui.ChipRow
import app.opencut.android.ui.EmptyState
import app.opencut.android.ui.Hint
import app.opencut.android.ui.IconAction
import app.opencut.android.ui.Palette
import app.opencut.android.ui.PanelFrame
import app.opencut.android.ui.PickGrid
import app.opencut.android.ui.PrimaryButton
import app.opencut.android.ui.SecondaryButton
import app.opencut.android.ui.SectionLabel
import app.opencut.android.ui.Space
import app.opencut.android.ui.SwitchRow
import app.opencut.android.ui.ValueSlider
import java.util.Locale
import kotlin.math.ln
import kotlin.math.pow
import kotlin.math.roundToInt

// --- Animations -----------------------------------------------------------

/** One of the three animations a clip can have. */
private enum class Part(val key: String, val first: Double, val longest: Double) {
    In("enter", 0.5, 3.0),
    Out("exit", 0.5, 3.0),
    Loop("repeat", 2.0, 6.0);

    fun of(clip: Clip): Animation? = when (this) {
        In -> clip.animations.enter
        Out -> clip.animations.exit
        Loop -> clip.animations.repeat
    }
}

@DrawableRes
private fun motionIcon(kind: String): Int = when (kind) {
    "Fade" -> R.drawable.ic_blend
    "ZoomIn" -> R.drawable.ic_zoom_in
    "ZoomOut" -> R.drawable.ic_zoom_out
    "SlideLeft" -> R.drawable.ic_arrow_left
    "SlideRight" -> R.drawable.ic_arrow_right
    "SlideUp" -> R.drawable.ic_arrow_up
    "SlideDown" -> R.drawable.ic_arrow_down
    "Spin", "Swing" -> R.drawable.ic_rotate_cw
    "Bounce" -> R.drawable.ic_activity
    "Wipe" -> R.drawable.ic_arrow_right_to_line
    "Pulse" -> R.drawable.ic_circle_dot
    "Float" -> R.drawable.ic_arrow_up_down
    else -> R.drawable.ic_zap
}

@Composable
fun AnimationsPanel(editor: Editor, onClose: () -> Unit) {
    var tab by rememberSaveable { mutableIntStateOf(0) }
    val part = Part.entries[tab]
    val demo = rememberDemo(editor)

    /** Plays the animation just chosen, then rests where the clip is whole again. */
    fun show(clip: Clip) {
        val length = (part.of(clip) ?: return).duration.coerceAtMost(clip.duration)
        when (part) {
            Part.In -> (clip.start + length).let { demo(clip.start, it, it) }
            Part.Out -> (clip.end - length).let { demo(it - 0.3, clip.end - 0.03, it) }
            Part.Loop -> demo(clip.start, clip.start + length, clip.start)
        }
    }
    fun showNow(id: Long) = editor.timeline.clip(id)?.let(::show)

    LookPanel(
        editor, R.string.look_animations, onClose,
        tabs = listOf(R.string.look_animation_in, R.string.look_animation_out, R.string.look_animation_loop).map { stringResource(it) },
        tab = tab,
        onTab = { tab = it },
    ) { chosen ->
        val clip = chosen.clip
        IconChoices(
            listOf(IconChoice(NONE, stringResource(R.string.look_no_animation), R.drawable.ic_x)) +
                (if (part == Part.Loop) editor.catalog.loops else editor.catalog.animations)
                    .map { IconChoice(it.value, it.label, motionIcon(it.value)) },
            chosen.shared { part.of(it)?.kind ?: NONE },
            { kind ->
                chosen.each { each ->
                    val animation = if (kind == NONE) null else Animation(kind, part.of(each)?.duration ?: part.first)
                    editor.setAnimations(each.id, patch(part.key to animation), live = true)
                }
                showNow(clip.id)
            },
        )
        val now = part.of(clip) ?: run {
            Hint(stringResource(R.string.look_animation_hint))
            return@LookPanel
        }
        // Longer than the clip there is nothing to see of it.
        val most = maxOf(clip.duration.coerceIn(0.5, part.longest), now.duration).toFloat()
        ValueSlider(
            stringResource(if (part == Part.Loop) R.string.look_animation_round else R.string.look_duration),
            now.duration.toFloat(),
            { value ->
                chosen.each(live = true) { each ->
                    if (part.of(each) != null) {
                        editor.setAnimations(each.id, patch(part.key to patch("duration" to value)), live = true)
                    }
                }
            },
            range = editor.catalog.limits.animation.start.toFloat()..most,
            default = part.first.toFloat().coerceAtMost(most),
            format = ::seconds,
            onFinished = {
                editor.endLive()
                showNow(clip.id)
            },
        )
        SecondaryButton(stringResource(R.string.look_play_animation), { show(clip) }, Modifier.fillMaxWidth(), icon = R.drawable.ic_play)
    }
}

// --- Keyframes ----------------------------------------------------------------

/** Values that can have keyframes, by the engine's names: what a clip shows, and how loud it is. */
private val pictureProperties = listOf("Zoom", "Offset", "Rotation", "Opacity")
private const val VOLUME = "Volume"

/** The diamond beside a slider: pins that value at the playhead, or lets it go. For one clip at a time. */
@Composable
internal fun KeyButton(chosen: Chosen, property: String) {
    if (chosen.all.size > 1) return
    val (editor, clip) = chosen.editor to chosen.clip
    val here by remember(clip) { derivedStateOf { chosen.isHere() } }
    val on by remember(clip) { derivedStateOf { chosen.isHere() && clip.hasKeyframe(property, editor.playhead) } }
    val name = editor.catalog.properties.firstOrNull { it.value == property }?.label ?: property
    IconAction(
        if (on) R.drawable.ic_diamond_fill else R.drawable.ic_diamond,
        stringResource(if (on) R.string.look_key_remove_of else R.string.look_key_add_of, name),
        { editor.toggleKeyframe(clip.id, property) },
        enabled = here,
        // Lit wherever the value moves, filled where it is pinned.
        tint = if (clip.isKeyframed(property)) Palette.Primary else Palette.MutedForeground,
        iconSize = 18.dp,
    )
}

/** The diamond in the transport row; nothing while no clip is selected. */
@Composable
fun KeyframeButton(editor: Editor) {
    val timeline = editor.timeline
    val clip = timeline.selectedClip ?: return
    if (timeline.selection.size > 1 || timeline.isLocked(clip)) return
    // For a sound, or with its volume open, that is what gets pinned; else place, size, turn and opacity.
    val property = VOLUME.takeIf { !isPicture(timeline, clip) || LocalEditorUi.current.panel == Panel.Volume }
    val chosen = Chosen(editor, clip, listOf(clip))
    val here by remember(clip) { derivedStateOf { chosen.isHere() } }
    val on by remember(clip, property) { derivedStateOf { chosen.isHere() && clip.hasKeyframe(property, editor.playhead) } }
    IconAction(
        if (on) R.drawable.ic_diamond_minus else R.drawable.ic_diamond_plus,
        stringResource(if (on) R.string.look_key_remove else R.string.look_key_add),
        { if (on) editor.removeKeyframe(clip.id, property) else editor.addKeyframe(clip.id, property) },
        enabled = here,
        tint = if (on) Palette.Primary else Palette.Foreground,
    )
}

/** How the values go on from the keyframe at the playhead, if there is one. */
@Composable
internal fun Easing(chosen: Chosen) {
    if (chosen.all.size > 1) return
    val (editor, clip) = chosen.editor to chosen.clip
    val key by remember(clip) { derivedStateOf { if (chosen.isHere()) clip.keyframeAt(null, editor.playhead) else null } }
    val now = key ?: return
    SectionLabel(stringResource(R.string.look_easing))
    ChipRow(editor.catalog.easings.map { it.label to it.value }, now.easing, { editor.setEasing(clip.id, it) })
}

@Composable
fun KeyframesPanel(editor: Editor, onClose: () -> Unit) = LookPanel(
    editor, R.string.look_keyframes, onClose,
    picks = { _, _ -> true },
) { chosen ->
    if (chosen.all.size > 1) {
        EmptyState(R.drawable.ic_diamond, stringResource(R.string.look_keys_one_clip))
        return@LookPanel
    }
    val clip = chosen.clip
    val picture = isPicture(editor.timeline, clip)
    val times = clip.keyframeTimes.map { clip.start + it }
    // A keyframe the playhead is on is neither before nor after it.
    val before by remember(clip) { derivedStateOf { times.lastOrNull { it < editor.playhead - 0.01 } } }
    val after by remember(clip) { derivedStateOf { times.firstOrNull { it > editor.playhead + 0.01 } } }
    val here by remember(clip) { derivedStateOf { chosen.isHere() } }
    val on by remember(clip) { derivedStateOf { chosen.isHere() && clip.hasKeyframe(null, editor.playhead) } }

    SliderRow {
        IconAction(R.drawable.ic_step_back, stringResource(R.string.look_key_before), { before?.let(editor::seek) }, enabled = before != null)
        PrimaryButton(
            stringResource(if (on) R.string.look_key_remove else R.string.look_key_add),
            {
                when {
                    on -> editor.removeKeyframe(clip.id)
                    picture -> editor.addKeyframe(clip.id)
                    else -> editor.addKeyframe(clip.id, VOLUME)
                }
            },
            Modifier.weight(1f),
            enabled = here,
            icon = if (on) R.drawable.ic_diamond_minus else R.drawable.ic_diamond_plus,
        )
        IconAction(R.drawable.ic_step_forward, stringResource(R.string.look_key_after), { after?.let(editor::seek) }, enabled = after != null)
    }
    Easing(chosen)
    Hint(
        when (times.size) {
            0 -> stringResource(R.string.look_keys_none)
            1 -> stringResource(R.string.look_keys_first)
            else -> pluralStringResource(R.plurals.look_keys_count, times.size, times.size)
        },
    )

    val properties = pictureProperties.filter { picture } + listOf(VOLUME).filter { clip.hasAudio }
    properties.forEach { property ->
        val name = editor.catalog.properties.firstOrNull { it.value == property }?.label ?: property
        val count = clip.keyframes[property].orEmpty().size
        Row(Modifier.fillMaxWidth().heightIn(min = Space.touch), verticalAlignment = Alignment.CenterVertically) {
            Text(
                if (count == 0) name else "$name ($count)",
                Modifier.weight(1f),
                color = if (count == 0) Palette.MutedForeground else Palette.Foreground,
                style = MaterialTheme.typography.bodyMedium,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            if (count > 0) {
                IconAction(
                    R.drawable.ic_trash_2, stringResource(R.string.look_keys_clear_of, name),
                    { editor.clearKeyframes(clip.id, property) },
                    tint = Palette.MutedForeground,
                )
            }
            KeyButton(chosen, property)
        }
    }
    if (clip.keyframes.isNotEmpty()) {
        SecondaryButton(
            stringResource(R.string.look_keys_clear), { editor.clearKeyframes(clip.id) }, Modifier.fillMaxWidth(),
            icon = R.drawable.ic_trash_2,
        )
    }
}

// --- Transitions ------------------------------------------------------------------

/** The engine's own first length. */
private const val DEFAULT_TRANSITION = 0.6

/** Into the next clip. The cut is `LocalEditorUi.current.cut`, the clip before it. */
@Composable
fun TransitionsPanel(editor: Editor, onClose: () -> Unit) {
    val timeline = editor.timeline
    val index = timeline.main.indexOfFirst { it.id == LocalEditorUi.current.cut }
    val clip = timeline.main.getOrNull(index)
    val next = timeline.main.getOrNull(index + 1)
    if (clip == null || next == null) {
        // The cut went away, by undoing for example.
        LaunchedEffect(Unit) { onClose() }
        return
    }
    val title = stringResource(R.string.look_transition)
    if (timeline.mainTrack.locked) {
        PanelFrame(title, onClose) { LockedTrack(editor, MAIN_TRACK) }
        return
    }

    val demo = rememberDemo(editor)
    /** Plays the cut as it is now, and rests where both pictures show. */
    fun show() {
        val now = editor.timeline.clip(clip.id)?.takeIf { it.transition != null } ?: return
        val length = now.transitionDuration
        demo(now.end - length / 2 - 0.3, now.end + length / 2 + 0.2, now.end - length * 0.15)
    }
    LaunchedEffect(clip.id) {
        if (!editor.playing) editor.seek(clip.end - clip.transitionDuration * 0.15)
    }

    PanelFrame(title, onClose, scroll = false) {
        val choices = editor.catalog.transitions
        val other = next.media.takeIf { it != clip.media }
        val samples = rememberSamples(editor, "transitions", remember(choices) { choices.map { it.value } }, clip.media, other)
        val limits = editor.catalog.limits.transition
        val length = if (clip.transition == null) DEFAULT_TRANSITION else clip.transitionDuration
        SliderRow {
            ValueSlider(
                stringResource(R.string.look_duration),
                length.toFloat(),
                { value -> clip.transition?.let { editor.setTransition(clip.id, it, value.toDouble(), live = true) } },
                Modifier.weight(1f),
                range = limits.start.toFloat()..limits.endInclusive.toFloat(),
                default = DEFAULT_TRANSITION.toFloat(),
                format = ::seconds,
                enabled = clip.transition != null,
                onFinished = {
                    editor.endLive()
                    show()
                },
            )
            if (timeline.main.size > 2) {
                ApplyToAll(editor, R.string.look_transition_applied) {
                    editor.transitionToAll(clip.transition, clip.transitionDuration.takeIf { clip.transition != null })
                }
            }
        }
        PickGrid(
            listOf(NONE) + choices.map { it.value },
            clip.transition ?: NONE,
            { kind ->
                editor.setTransition(clip.id, kind.takeIf { it != NONE })
                show()
            },
            { kind -> choices.firstOrNull { it.value == kind }?.label ?: stringResource(R.string.look_transition_none) },
            Modifier.weight(1f),
        ) { kind -> Sample(samples[kind], if (kind == NONE) R.drawable.ic_x else R.drawable.ic_arrow_left_right) }
    }
}

// --- Speed -----------------------------------------------------------------------------

private val speeds = listOf(0.25, 0.5, 1.0, 1.5, 2.0, 4.0)

private fun times(speed: Double): String =
    String.format(Locale.getDefault(), "%.2f", speed).trimEnd('0').trimEnd('.', ',') + "×"

@Composable
fun SpeedPanel(editor: Editor, onClose: () -> Unit) {
    fun Chosen.speed(speed: Double, live: Boolean = false) =
        editor.setSpeed(clip.id, speed, together = all.size > 1, live = live)

    // Asked for outright, not passed on the slider's way.
    fun Chosen.normal() = editor.setNormalSpeed(clip.id, together = all.size > 1)

    LookPanel(
        editor, R.string.look_speed, onClose,
        // A photo or freeze frame has no speed.
        picks = { _, clip -> !clip.held },
        nothing = R.string.look_speed_held,
        onReset = { chosen -> chosen.normal() },
    ) { chosen ->
        val clip = chosen.clip
        ChipRow(speeds.map { times(it) to it }, chosen.shared { it.speed }, { if (it == 1.0) chosen.normal() else chosen.speed(it) })
        // A log scale: twice as fast is as far from normal as half as fast.
        fun log(speed: Double) = (ln(speed) / ln(2.0)).toFloat()
        // In steps of 0.05, as nobody means 1.03.
        fun speed(position: Float) = (2.0.pow(position.toDouble()) * 20).roundToInt() / 20.0
        val limits = editor.catalog.limits.speed
        ValueSlider(
            stringResource(R.string.look_speed),
            log(clip.speed),
            { chosen.speed(speed(it), live = true) },
            range = log(limits.start)..log(limits.endInclusive),
            default = 0f,
            format = { times(speed(it)) },
            onFinished = editor::endLive,
        )
        Hint(
            if (chosen.all.size > 1) {
                stringResource(R.string.look_speed_hint)
            } else {
                stringResource(R.string.look_speed_lasts, clip.duration)
            },
        )
        val both = chosen.all.filter { it.canSpeedPictureOnly }
        if (both.isNotEmpty()) {
            SwitchRow(
                stringResource(R.string.look_speed_picture),
                both.all { it.pictureSpeedOnly },
                { on -> editor.setPictureSpeed(clip.id, on, together = chosen.all.size > 1) },
                hint = stringResource(
                    if (both.any { it.speed == 1.0 && !it.reversed && !it.soundInStep }) {
                        R.string.look_speed_picture_apart
                    } else {
                        R.string.look_speed_picture_hint
                    },
                ),
            )
        }
        if (chosen.all.any { isPicture(editor.timeline, it) }) {
            SwitchRow(
                stringResource(R.string.look_reverse),
                chosen.all.all { it.reversed },
                { on -> editor.setReversed(clip.id, on, together = chosen.all.size > 1) },
            )
        }
    }
}
