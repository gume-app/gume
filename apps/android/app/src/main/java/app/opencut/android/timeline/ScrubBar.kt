package app.opencut.android.timeline

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.horizontalDrag
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.systemGestureExclusion
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.drawscope.rotate
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.setProgress
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.unit.dp
import app.opencut.android.Editor
import app.opencut.android.R
import app.opencut.android.formatTime
import app.opencut.android.ui.Palette
import app.opencut.android.ui.Space
import app.opencut.android.ui.rememberTick
import kotlin.math.abs

/**
 * The whole timeline as one line, for when a panel leaves no room for the
 * timeline itself. It shows where what is selected is and a clip's keyframes,
 * which the finger catches on. [alone], over the video in full screen, it
 * shows how much was played instead.
 */
@Composable
fun ScrubBar(editor: Editor, alone: Boolean = false) {
    val tick = rememberTick()
    val name = stringResource(R.string.timeline_name)
    Canvas(
        Modifier
            .fillMaxWidth()
            .background(if (alone) Color.Transparent else Palette.Gutter)
            .height(Space.touch)
            // At the sides of the screen a scrub is ours, not the Back gesture's.
            .systemGestureExclusion()
            .padding(horizontal = Space.lg)
            .pointerInput(editor) {
                awaitEachGesture {
                    val down = awaitFirstDown()
                    val near = 6.dp.toPx() / size.width.coerceAtLeast(1)
                    var caught: Double? = null
                    fun go(x: Float) {
                        val length = editor.timeline.duration
                        val time = (x / size.width.coerceAtLeast(1)).coerceIn(0f, 1f) * length
                        val key = keys(editor).takeIf { !alone }?.minByOrNull { abs(it - time) }?.takeIf { abs(it - time) <= near * length }
                        if (key != null && key != caught) tick()
                        caught = key
                        editor.seek(key ?: time)
                    }
                    down.consume()
                    editor.pause()
                    editor.moving = true
                    try {
                        go(down.position.x)
                        horizontalDrag(down.id) {
                            it.consume()
                            go(it.position.x)
                        }
                    } finally {
                        editor.moving = false
                    }
                }
            }
            .semantics {
                val end = editor.timeline.duration.toFloat()
                contentDescription = name
                stateDescription = formatTime(editor.playhead)
                progressBarRangeInfo = ProgressBarRangeInfo(editor.playhead.toFloat().coerceIn(0f, end), 0f..end)
                setProgress {
                    editor.seek(it.toDouble())
                    true
                }
            },
    ) {
        val length = editor.timeline.duration.takeIf { it > 0 } ?: return@Canvas
        fun x(time: Double) = (time / length).toFloat() * size.width
        val thick = 6.dp.toPx()
        val top = (size.height - thick) / 2
        val round = CornerRadius(thick / 2)
        drawRoundRect(if (alone) Color.White.copy(alpha = 0.3f) else Palette.Accent, Offset(0f, top), Size(size.width, thick), round)
        val timeline = editor.timeline
        val chosen = if (alone) {
            listOf(0.0 to editor.playhead)
        } else {
            timeline.selectedItems.map { it.start to it.end } + listOfNotNull(timeline.selectedClip?.let { it.start to it.end })
        }
        for ((from, to) in chosen) {
            drawRoundRect(if (alone) Palette.Primary else Palette.MutedForeground, Offset(x(from), top), Size(x(to) - x(from), thick), round)
        }
        val half = 4.dp.toPx()
        if (!alone) for (key in keys(editor)) {
            val at = Offset(x(key), size.height / 2)
            rotate(45f, at) { drawRect(Palette.Primary, at - Offset(half, half), Size(2 * half, 2 * half)) }
        }
        val at = x(editor.playhead)
        val tall = 24.dp.toPx()
        drawRoundRect(Color.White, Offset(at - 1.5.dp.toPx(), (size.height - tall) / 2), Size(3.dp.toPx(), tall), CornerRadius(1.5.dp.toPx()))
    }
}

/** The moments with keyframes of the selected clip. */
private fun keys(editor: Editor): List<Double> =
    editor.timeline.selectedClip?.let { clip -> clip.keyframeTimes.map { clip.start + it } }.orEmpty()
