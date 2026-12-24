package app.opencut.android.ui

import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.DpSize
import androidx.compose.ui.unit.dp
import java.util.Locale
import kotlin.math.abs
import kotlin.math.roundToInt

/** The largest shape this [ratio] wide for its height in a square of [side]. */
fun inSquare(ratio: Float, side: Dp): DpSize {
    // A very long one would be only a line.
    val shown = ratio.coerceIn(0.4f, 2.5f)
    return if (shown < 1) DpSize(side * shown, side) else DpSize(side, side / shown)
}

/** The outline of a frame, in a square of [side]. */
@Composable
fun FrameShape(ratio: Float, side: Dp, color: Color, modifier: Modifier = Modifier) {
    Box(modifier.size(side), contentAlignment = Alignment.Center) {
        Box(Modifier.size(inSquare(ratio, side)).border(1.5.dp, color, RoundedCornerShape(side / 9)))
    }
}

private val known = listOf(9 to 16, 16 to 9, 1 to 1, 4 to 5, 5 to 4, 3 to 4, 4 to 3, 2 to 3, 3 to 2)

/** "9:16" for 1080 by 1920, and "9:19.5" for what has no name of its own. */
fun ratioName(ratio: Float): String {
    known.firstOrNull { (width, height) -> abs(ratio * height / width - 1) < 0.01f }?.let { (width, height) -> return "$width:$height" }
    val long = (90 * maxOf(ratio, 1 / ratio)).roundToInt() / 10f
    val side = if (long % 1 == 0f) "${long.toInt()}" else "%.1f".format(Locale.getDefault(), long)
    return if (ratio < 1) "9:$side" else "$side:9"
}
