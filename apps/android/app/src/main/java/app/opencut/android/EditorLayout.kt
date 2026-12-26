package app.opencut.android

import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.animate
import androidx.compose.animation.core.tween
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.ime
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.layout.layoutId
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.coerceAtLeast
import androidx.compose.ui.unit.coerceAtMost
import androidx.compose.ui.unit.coerceIn
import androidx.compose.ui.unit.dp
import app.opencut.android.timeline.Metrics
import app.opencut.android.ui.Space
import kotlin.math.roundToInt

// How the editor's height is shared. A tall frame gets all that the timeline
// can do without; a wide one is as high as its width makes it, and the
// timeline has the rest.

/** Room around the frame, so that handles on its corners can be taken. */
val PreviewMargin = 8.dp

/** The words and the button of a timeline with nothing on it. */
private val EmptyTimeline = 236.dp

/** With the keyboard up: a title and about two lines of text. */
private val TypingPanel = 132.dp

/** The same on a short screen: a line, and the button beside it. */
private val TypingLine = 72.dp

/** From this height on, a screen has room for the keyboard and all the rest. */
private const val SHORT_SCREEN = 700

/** Whether everything has to make room when the keyboard is up. It doesn't change while the keyboard moves. */
@Composable
fun isShortScreen(): Boolean = LocalConfiguration.current.screenHeightDp < SHORT_SCREEN

/** Whether the keyboard is up. */
@Composable
fun isTyping(): Boolean {
    val (keyboard, density) = WindowInsets.ime to LocalDensity.current
    return remember(keyboard, density) { derivedStateOf { keyboard.getBottom(density) > 0 } }.value
}

/** Under this height a tall frame would be too small above the timeline and a panel. */
private val RoomForBoth = 620.dp

/** What the timeline would like for its rows, ruler included, and what it can't do without. */
class TimelineNeed(val all: Dp, val least: Dp)

fun Timeline.need(catalog: Catalog): TimelineNeed {
    val rows = Metrics.rowsHeight(this, catalog)
    val least = Metrics.Ruler + Metrics.LeastRows
    return if (isEmpty) TimelineNeed(EmptyTimeline, EmptyTimeline) else TimelineNeed(Metrics.Ruler + rows, least)
}

/** What there is room for around the preview. Heights are for a body of a given size. */
class Split(
    /** How high the preview is wanted: all of the frame, as wide as it can be. */
    val frame: Dp,
    /** Null: as high as its content, for the toolbar. */
    val panel: Dp?,
    val timeline: Dp,
    val showsTimeline: Boolean,
    val showsScrubBar: Boolean,
    val showsTransport: Boolean,
)

/** [panel] is null for the toolbar, or what is as high as one. */
fun split(width: Dp, height: Dp, ratio: Float, need: TimelineNeed, panel: Panel?, offMain: Boolean, typing: Boolean, short: Boolean): Split {
    val frame = (width - PreviewMargin * 2) / ratio + PreviewMargin * 2
    val transport = Space.touch
    if (panel == null) {
        val most = ((height - transport) * 0.34f).coerceAtLeast(Metrics.Ruler + Metrics.LeastRows + 44.dp)
        return Split(frame, null, need.all.coerceIn(need.least.coerceAtMost(most), most), true, false, true)
    }
    if (typing) {
        val high = if (panel == Panel.TextEdit) { if (short) TypingLine else TypingPanel } else (height * 0.4f).coerceAtLeast(TypingPanel)
        // The picture matters more than what moves the playhead.
        val spare = height - high - frame
        return Split(frame, high, 0.dp, false, spare >= transport + Space.touch, spare >= transport)
    }
    // The row being worked on isn't left half under the main track.
    val timeline = Metrics.CompactRuler + Metrics.LeastRows + if (offMain) 52.dp else 0.dp
    val spare = height - transport - timeline - frame
    // Resolution and frame rate at a glance matter more than a large picture.
    val least = height * if (panel == Panel.Export) 0.5f else 0.36f
    val fits = spare >= least
    val shows = fits || panel.timed && height >= RoomForBoth
    val high = if (shows) spare.coerceIn(least, maxOf(least, height * 0.44f)) else least
    return Split(frame, high, timeline, shows, !shows, true)
}

/** Follows whether a finger is down anywhere, without taking anything from whoever is under it. */
fun Modifier.watchTouch(onChange: (Boolean) -> Unit) = pointerInput(Unit) {
    awaitEachGesture {
        try {
            do {
                val event = awaitPointerEvent(PointerEventPass.Initial)
                val down = event.changes.any { it.pressed }
                onChange(down)
            } while (down)
        } finally {
            onChange(false)
        }
    }
}

/** From how high the preview was to how high it goes; [left] is what is left of the way. */
private class Move(val from: Int?) {
    var left by mutableFloatStateOf(if (from == null) 0f else 1f)
}

/**
 * The preview, what is right under it ([middle]: transport, scrub bar), the
 * timeline and the panel or toolbar. [state] is what the heights come from:
 * when it changes they move there, and otherwise (the keyboard rising)
 * they follow at once.
 */
@Composable
fun SplitLayout(
    split: Split,
    state: Any,
    preview: @Composable () -> Unit,
    middle: @Composable () -> Unit,
    timeline: @Composable () -> Unit,
    bottom: @Composable () -> Unit,
    modifier: Modifier = Modifier,
) {
    // Not a state: only the next move asks for it.
    val shown = remember { arrayOfNulls<Int>(1) }
    val move = remember(state) { Move(shown[0]) }
    LaunchedEffect(move) {
        if (move.left > 0) animate(1f, 0f, animationSpec = tween(220, easing = FastOutSlowInEasing)) { left, _ -> move.left = left }
    }
    Layout(
        content = {
            Box(Modifier.layoutId(Part.Preview)) { preview() }
            Box(Modifier.layoutId(Part.Middle)) { middle() }
            if (split.showsTimeline) Box(Modifier.layoutId(Part.Timeline)) { timeline() }
            Box(Modifier.layoutId(Part.Bottom)) { bottom() }
        },
        modifier = modifier.clipToBounds(),
    ) { parts, constraints ->
        val (width, height) = constraints.maxWidth to constraints.maxHeight
        fun part(which: Part) = parts.firstOrNull { it.layoutId == which }
        val wide = Constraints(minWidth = width, maxWidth = width)
        fun high(pixels: Int) = Constraints.fixed(width, pixels.coerceAtLeast(0))
        val middlePart = part(Part.Middle)!!.measure(wide)
        val bottomPart = part(Part.Bottom)!!.measure(split.panel?.let { high(it.roundToPx()) } ?: wide)
        val room = (height - middlePart.height - bottomPart.height).coerceAtLeast(0)
        val timelinePart = part(Part.Timeline)
        val least = if (timelinePart == null) 0 else split.timeline.roundToPx().coerceAtMost(room)
        val rest = room - least
        val target = if (timelinePart == null) rest else split.frame.roundToPx().coerceAtMost(rest)
        val top = move.from?.let { (target + (it - target) * move.left).roundToInt() } ?: target
        shown[0] = top
        val previewPart = part(Part.Preview)!!.measure(high(top))
        // While the preview grows the timeline fills what it has left. While
        // it shrinks, everything under it slides in from below.
        val timelinePlaced = timelinePart?.measure(high(room - minOf(top, target)))
        layout(width, height) {
            previewPart.place(0, 0)
            var y = top
            for (each in listOfNotNull(middlePart, timelinePlaced, bottomPart)) {
                each.place(0, y)
                y += each.height
            }
        }
    }
}

private enum class Part { Preview, Middle, Timeline, Bottom }

/** [value] as it was when a finger came down, until it is lifted: nothing moves under it. */
@Composable
fun <T> stillWhile(touched: Boolean, value: T): T {
    var kept by remember { mutableStateOf(value) }
    val now = if (touched) kept else value
    LaunchedEffect(now) { kept = now }
    return now
}
