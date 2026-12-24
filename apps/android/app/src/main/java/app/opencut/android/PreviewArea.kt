package app.opencut.android

import androidx.compose.foundation.Canvas
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.FilterQuality
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.rotate
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextMeasurer
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.toSize
import app.opencut.android.preview.Area
import app.opencut.android.preview.Grab
import app.opencut.android.preview.Handle
import app.opencut.android.preview.PreviewHands
import app.opencut.android.ui.Palette
import app.opencut.android.ui.rememberTick
import kotlinx.coroutines.flow.drop
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.withTimeoutOrNull

/**
 * The frame at the playhead, as large as the space it is given allows, and
 * what is selected in it with handles. A tap selects, one finger moves, two
 * resize and turn. [alone], it is only the picture.
 */
@Composable
fun PreviewArea(editor: Editor, modifier: Modifier = Modifier, alone: Boolean = false) {
    val ui = LocalEditorUi.current
    val density = LocalDensity.current
    val typing = isTyping()
    val tick = rememberTick()
    val hands = remember(editor, ui) { PreviewHands(editor, ui, tick) }
    val measurer = rememberTextMeasurer()
    val noteStyle = MaterialTheme.typography.labelMedium.copy(color = Palette.Foreground)
    hands.dp = density.density
    hands.typing = typing

    // After a drag the box stays where it was left until the engine tells the new places.
    LaunchedEffect(hands.holding) {
        if (hands.holding || hands.grab == null) return@LaunchedEffect
        withTimeoutOrNull(600) { snapshotFlow { editor.boxes }.drop(1).first() }
        hands.grab = null
    }

    val name = stringResource(R.string.timeline_preview)
    val next = stringResource(R.string.timeline_preview_next)
    Canvas(
        modifier
            .onSizeChanged { hands.view = it.toSize() }
            .pointerInput(hands) { hands.follow(this) }
            .semantics {
                contentDescription = name
                customActions = listOf(CustomAccessibilityAction(next) {
                    val things = hands.things().map { it.first }
                    val now = things.indexOfLast(hands::isSelected)
                    things.getOrNull((now + 1) % things.size.coerceAtLeast(1))?.let(hands::select) != null
                })
            },
    ) {
        val timeline = editor.timeline
        val frame = fitted(size, timeline.ratio, if (alone) 0f else PreviewMargin.toPx())
        hands.frame = frame
        drawRect(Color.Black, frame.topLeft, frame.size)
        editor.preview?.let {
            drawImage(
                it.asImageBitmap(),
                dstOffset = IntOffset(frame.left.toInt(), frame.top.toInt()),
                dstSize = IntSize(frame.width.toInt(), frame.height.toInt()),
                filterQuality = FilterQuality.Medium,
            )
        }
        if (alone || frame.isEmpty) return@Canvas
        timeline.covered?.takeIf { ui.showsCovered || hands.overCovered() }?.let {
            translate(frame.left, frame.top) { covered(it, frame.size) }
        }
        // Handles would hide a short word being typed. What is dragged shows where it is all the same.
        if (editor.playing || typing && !hands.holding) return@Canvas
        translate(frame.left, frame.top) { overlay(hands, frame.size, measurer, noteStyle) }
    }
}

/** The largest frame of this shape in the middle of the space. */
private fun fitted(space: Size, ratio: Float, margin: Float): Rect {
    val room = Size((space.width - 2 * margin).coerceAtLeast(0f), (space.height - 2 * margin).coerceAtLeast(0f))
    val width = minOf(room.width, room.height * ratio)
    val size = Size(width, width / ratio)
    return Rect(Offset((space.width - size.width) / 2, (space.height - size.height) / 2), size)
}

/** The parts of the picture that TikTok, Reels and Shorts write over: a guide, never part of the video. */
private fun DrawScope.covered(covered: Covered, frame: Size) {
    val line = 1.dp.toPx()
    for (area in covered.areas(frame)) {
        drawRect(Color.Black.copy(alpha = 0.35f), area.topLeft, area.size)
        drawRect(Palette.Primary.copy(alpha = 0.18f), area.topLeft, area.size)
        drawRect(Color.White.copy(alpha = 0.55f), area.topLeft, area.size, style = Stroke(line))
    }
    val faint = Color.White.copy(alpha = 0.6f)
    // What is there: the buttons, and the lines of the description.
    val (_, bottom, side) = covered.areas(frame)
    val radius = side.width * 0.28f
    repeat(4) { drawCircle(faint, radius, Offset(side.center.x, side.top + side.height * (it + 0.5f) / 4)) }
    val thick = frame.height * 0.012f
    listOf(0.35f, 0.6f, 0.45f).forEachIndexed { index, width ->
        val at = Offset(frame.width * 0.05f, bottom.top + bottom.height * (0.22f + 0.2f * index))
        drawRoundRect(faint, at, Size(frame.width * width, thick), CornerRadius(thick / 2))
    }
}

/** Guides, outlines and handles. */
private fun DrawScope.overlay(hands: PreviewHands, frame: Size, measurer: TextMeasurer, noteStyle: TextStyle) {
    val grab = hands.grab
    val held = grab?.let { it.subject to it.area } ?: hands.held()
    for ((subject, area) in hands.things()) {
        if (subject != held?.first && hands.isSelected(subject)) outline(area, Palette.Primary)
    }
    grab?.guides?.x?.let { drawLine(Palette.Primary, Offset(it, 0f), Offset(it, frame.height), 1.5.dp.toPx()) }
    grab?.guides?.y?.let { drawLine(Palette.Primary, Offset(0f, it), Offset(frame.width, it), 1.5.dp.toPx()) }
    val (subject, area) = held ?: return
    outline(area, Color.White)
    // While something moves the handles would only hide it.
    if (!hands.holding) {
        for ((handle, at) in hands.handles(subject, area)) when (handle) {
            Handle.Turn -> dot(at, 9.dp.toPx(), Palette.Primary)
            is Handle.Side -> dot(at, 5.dp.toPx(), Color.White)
            else -> dot(at, 7.dp.toPx(), Color.White)
        }
    }
    if (hands.holding) grab?.let { note(it, frame, measurer, noteStyle) }
}

private fun DrawScope.outline(area: Area, color: Color) {
    val topLeft = area.center - Offset(area.size.width / 2, area.size.height / 2)
    rotate(area.rotation, area.center) {
        // A dark line around it, for bright pictures.
        drawRect(Color.Black.copy(alpha = 0.35f), topLeft, area.size, style = Stroke(3.dp.toPx()))
        drawRect(color, topLeft, area.size, style = Stroke(1.5.dp.toPx()))
    }
}

private fun DrawScope.dot(at: Offset, radius: Float, color: Color) {
    drawCircle(Color.Black.copy(alpha = 0.35f), radius + 1.5.dp.toPx(), at)
    drawCircle(color, radius, at)
}

/** The size or angle, at the top of the frame: away from the fingers. */
private fun DrawScope.note(grab: Grab, frame: Size, measurer: TextMeasurer, style: TextStyle) {
    val text = measurer.measure(grab.note ?: return, style, maxLines = 1)
    val pad = Offset(8.dp.toPx(), 4.dp.toPx())
    val size = Size(text.size.width + 2 * pad.x, text.size.height + 2 * pad.y)
    val at = Offset((frame.width - size.width) / 2, 8.dp.toPx())
    drawRoundRect(Palette.Popover, at, size, CornerRadius(size.height / 2))
    drawText(text, topLeft = at + pad)
}
