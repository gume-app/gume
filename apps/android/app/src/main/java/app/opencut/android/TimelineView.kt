package app.opencut.android

import androidx.activity.compose.BackHandler
import androidx.compose.animation.core.animate
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.systemGestureExclusion
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.graphics.nativeCanvas
import androidx.compose.ui.graphics.drawscope.drawIntoCanvas
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.setProgress
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import app.opencut.android.timeline.Hands
import app.opencut.android.timeline.Heads
import app.opencut.android.timeline.Metrics
import app.opencut.android.timeline.TimelinePainter
import app.opencut.android.timeline.TimelineState
import app.opencut.android.ui.EmptyState
import app.opencut.android.ui.IconAction
import app.opencut.android.ui.Palette
import app.opencut.android.ui.PrimaryButton
import app.opencut.android.ui.Space
import app.opencut.android.ui.rememberTick

/**
 * The timeline. The playhead stays in the middle and the tracks slide under
 * it. One finger scrubs, or scrolls the tracks; two zoom. A tap selects,
 * the edges of what is selected trim it, and holding still lifts a clip, a
 * text, a keyframe or a whole track, to be put somewhere else.
 *
 * It fills the height it is given (see `EditorLayout`). [compact] is for
 * the little room above an open panel. `timeline/` has the parts: `Rows` where things are,
 * `Hands` and `Drags` what fingers do, `Paint` and `Heads` what is seen.
 */
@Composable
fun TimelineView(editor: Editor, compact: Boolean, onAdd: () -> Unit, onCut: (Clip) -> Unit) {
    if (editor.timeline.isEmpty) {
        Empty(compact, onAdd)
    } else {
        Tracks(editor, LocalEditorUi.current.timeline, compact, onAdd, onCut)
    }
}

@Composable
private fun Empty(compact: Boolean, onAdd: () -> Unit) {
    val button = @Composable { PrimaryButton(stringResource(R.string.timeline_add_media), onAdd, icon = R.drawable.ic_plus) }
    Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
        if (compact) {
            button()
        } else {
            EmptyState(R.drawable.ic_clapperboard, stringResource(R.string.timeline_empty), hint = stringResource(R.string.timeline_empty_hint), action = button)
        }
    }
}

@Composable
private fun Tracks(editor: Editor, state: TimelineState, compact: Boolean, onAdd: () -> Unit, onCut: (Clip) -> Unit) {
    val density = LocalDensity.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val haptics = LocalHapticFeedback.current
    val tick = rememberTick()
    val metrics = remember(density, compact) { Metrics(density, compact) }
    val painter = remember(density, editor) { TimelinePainter(context, density, editor) }
    val hands = remember(editor, state) {
        Hands(editor, state, scope, tick) { haptics.performHapticFeedback(HapticFeedbackType.LongPress) }
    }
    val lockedText = stringResource(R.string.engine_error_locked)
    val add = rememberUpdatedState(onAdd)
    val cut = rememberUpdatedState(onCut)
    val rows = remember(editor.timeline, metrics) {
        hands.metrics = metrics
        hands.rows(editor.timeline)
    }
    SideEffect {
        hands.onAdd = { add.value() }
        hands.onCut = { cut.value(it) }
        hands.onLocked = { editor.message = lockedText }
        if (state.scale == 0f) state.scale = 64 * metrics.dp
    }

    BoxWithConstraints(Modifier.fillMaxSize().clipToBounds()) {
        val height = constraints.maxHeight.toFloat()
        SideEffect {
            hands.width = constraints.maxWidth.toFloat()
            hands.height = height
        }
        ShowSelected(state, hands, rows.single?.let { (row, block) -> row.key to block.line }, height)
        Box(
            Modifier
                .fillMaxSize()
                // At the sides of the screen a scrub is ours, not the Back gesture's.
                .systemGestureExclusion()
                .pointerInput(hands) { hands.follow(this) },
        ) {
            Canvas(Modifier.fillMaxSize().spoken(editor, hands)) {
                // Everything that changes by the frame is read here, so a scrub only draws.
                if (state.scale == 0f || hands.width == 0f) return@Canvas
                drawIntoCanvas { painter.paint(it.nativeCanvas, hands.sight(), state.shown) }
            }
            Heads(editor, state, rows, height)
            when {
                state.selecting -> SelectionBar(editor, state, with(density) { maxOf(metrics.ruler, 40 * metrics.dp).toDp() })
                !compact -> Corners(state, with(density) { metrics.ruler.toDp() }, tick)
            }
        }
    }

    // Before the panel's and the selection's own way back.
    val ui = LocalEditorUi.current
    BackHandler(state.selecting && ui.panel == null) { state.selecting = false }
}

/** Brings what was just selected into sight: its row, and its line of it. */
@Composable
private fun ShowSelected(state: TimelineState, hands: Hands, place: Pair<String, Int>?, height: Float) {
    LaunchedEffect(place, height) {
        val rows = hands.rows()
        if (!state.placed) {
            // The first time, as much above the main track as below.
            state.placed = true
            state.scroll = (rows.main.top + rows.main.height / 2 - (height - rows.metrics.ruler) / 2).coerceIn(0f, rows.mostScroll(height))
        }
        // While something is held it stays under the finger.
        if (state.held != null) return@LaunchedEffect
        val (row, block) = rows.single ?: return@LaunchedEffect
        val to = rows.scrollTo(row, block, height, state.scroll)
        if (to != state.scroll) animate(state.scroll, to) { value, _ -> state.scroll = value }
    }
}

/** The two switches on the ruler: choosing several things, and catching on edges. */
@Composable
private fun Corners(state: TimelineState, height: Dp, tick: () -> Unit) {
    Box(Modifier.fillMaxWidth().height(height)) {
        IconAction(
            R.drawable.ic_circle_check, stringResource(R.string.timeline_select_several), { state.selecting = true },
            Modifier.align(Alignment.CenterStart).size(Space.touch, height).background(Palette.Background),
            tint = Palette.MutedForeground, iconSize = 18.dp,
        )
        val told = stringResource(if (state.snapping) R.string.timeline_on else R.string.timeline_off)
        IconAction(
            R.drawable.ic_magnet, stringResource(R.string.timeline_snapping),
            {
                state.snapping = !state.snapping
                tick()
            },
            Modifier
                .align(Alignment.CenterEnd)
                .size(Space.touch, height)
                .background(Palette.Background)
                .semantics { stateDescription = told },
            tint = if (state.snapping) Palette.Primary else Palette.MutedForeground, iconSize = 18.dp,
        )
    }
}

/** In place of the ruler while taps add to the selection. */
@Composable
private fun SelectionBar(editor: Editor, state: TimelineState, height: Dp) {
    Row(
        Modifier.fillMaxWidth().height(height).background(Palette.Popover),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        IconAction(R.drawable.ic_check, stringResource(R.string.shell_done), { state.selecting = false }, tint = Palette.Primary)
        val count = editor.timeline.selectionSize
        Text(
            if (count == 0) stringResource(R.string.timeline_tap_to_select) else pluralStringResource(R.plurals.timeline_selected, count, count),
            Modifier.weight(1f).padding(start = Space.xs),
            color = Palette.Foreground,
            style = MaterialTheme.typography.labelMedium,
            maxLines = 1,
        )
        TextButton(editor::selectAll) {
            Text(stringResource(R.string.timeline_select_all), color = Palette.Primary, style = MaterialTheme.typography.labelMedium, maxLines = 1)
        }
    }
}

/** Something to select by its name: a clip when [kind] is null. */
private data class Named(val name: String, val kind: ItemKind?, val id: Long)

/** Everything there is at [time], on every track. */
private fun Timeline.thingsAt(time: Double, catalog: Catalog): List<Named> {
    val clips = listOfNotNull(clipAt(time)) + lanes.flatMap { it.clips }.filter { time >= it.start && time < it.end }
    val items = captions.map { ItemKind.Caption to it } + texts.map { ItemKind.Text to it }
    return clips.map { Named(it.name, null, it.id) } +
        items.filter { (_, item) -> time >= item.start && time < item.end }.map { (kind, item) -> Named(catalog.title(item), kind, item.id) }
}

/** What a screen reader says of the timeline, and what it can do instead of the gestures. */
@Composable
private fun Modifier.spoken(editor: Editor, hands: Hands): Modifier {
    // Mostly the same from one frame to the next while it plays.
    val things by remember(editor) { derivedStateOf { editor.timeline.thingsAt(editor.playhead, editor.catalog) } }
    val cutHere by remember(editor) { derivedStateOf { editor.timeline.clipBeforeCut(editor.playhead)?.id } }
    val name = stringResource(R.string.timeline_name)
    val select = stringResource(R.string.timeline_select_here)
    val earlier = stringResource(R.string.timeline_move_earlier)
    val later = stringResource(R.string.timeline_move_later)
    val transition = stringResource(R.string.timeline_edit_transition)
    val add = stringResource(R.string.timeline_add_media)
    val next = stringResource(R.string.timeline_next_cut)
    val previous = stringResource(R.string.timeline_previous_cut)
    val closer = stringResource(R.string.timeline_zoom_in)
    val further = stringResource(R.string.timeline_zoom_out)
    fun action(label: String, act: () -> Boolean) = CustomAccessibilityAction(label, act)
    fun go(time: Double?): Boolean {
        editor.seek(time ?: return false)
        return true
    }
    return semantics {
        val end = editor.timeline.duration.toFloat()
        contentDescription = name
        stateDescription = formatTime(editor.playhead)
        progressBarRangeInfo = ProgressBarRangeInfo(editor.playhead.toFloat().coerceIn(0f, end), 0f..end)
        setProgress { go(it.toDouble()) }
        val main = editor.timeline.main
        val at = main.indexOfFirst { it.id == editor.timeline.selected }
        fun move(to: Int) = action(if (to < at) earlier else later) {
            editor.moveClipTo(main[at].id, Place.At(to), 0.0)
            true
        }
        customActions = things.map { (label, kind, id) ->
            action(select.format(label)) {
                val mode = if (hands.state.selecting) Select.Toggle else Select.Only
                if (kind == null) editor.selectClip(id, mode) else editor.selectItem(kind, id, mode)
                true
            }
        } + listOfNotNull(
            if (at > 0) move(at - 1) else null,
            if (at >= 0 && at < main.lastIndex) move(at + 1) else null,
            cutHere?.let { before ->
                action(transition) {
                    editor.timeline.clip(before)?.let(hands.onCut) != null
                }
            },
            action(add) {
                hands.onAdd()
                true
            },
            action(next) { go(hands.cuts().firstOrNull { it > editor.playhead + 1e-3 }) },
            action(previous) { go(hands.cuts().lastOrNull { it < editor.playhead - 1e-3 }) },
            action(closer) {
                hands.zoom(1.5f)
                true
            },
            action(further) {
                hands.zoom(1 / 1.5f)
                true
            },
        )
    }
}
