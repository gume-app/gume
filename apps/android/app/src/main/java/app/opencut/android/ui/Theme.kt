package app.opencut.android.ui

import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Shapes
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.opencut.android.R
import kotlin.math.PI
import kotlin.math.cos
import kotlin.math.pow
import kotlin.math.sin

/** The desktop app's dark colours (apps/desktop/src/theme.rs, `dark()`), under the same names. */
object Palette {
    val Background = oklch(0.185f, 0.012f, 300f)
    val Foreground = oklch(0.95f, 0.006f, 300f)
    val Card = oklch(0.225f, 0.013f, 300f)
    val Popover = oklch(0.27f, 0.016f, 300f)
    val Primary = oklch(0.72f, 0.17f, 40f)
    val OnPrimary = oklch(0.18f, 0.03f, 40f)
    val Secondary = oklch(0.3f, 0.016f, 300f)
    val Muted = Secondary
    val MutedForeground = oklch(0.7f, 0.018f, 300f)
    val Accent = oklch(0.34f, 0.02f, 300f)
    val Destructive = oklch(0.7f, 0.19f, 22f)
    val Border = Color.White.copy(alpha = 0.1f)
    val Input = Color.White.copy(alpha = 0.15f)

    /** The space around the panels, behind the preview and the timeline. */
    val Gutter = oklch(0.16f, 0.01f, 300f)

    // One colour per kind of track, for its clips and its icon.
    val TrackVideo = oklch(0.5f, 0.09f, 285f)
    val TrackOverlay = oklch(0.5f, 0.11f, 255f)
    val TrackAudio = oklch(0.5f, 0.085f, 165f)
    val TrackText = oklch(0.56f, 0.13f, 50f)
    val TrackCaption = oklch(0.52f, 0.13f, 345f)
}

/** The gaps every screen uses. */
object Space {
    val xs = 4.dp
    val sm = 8.dp
    val md = 12.dp
    val lg = 16.dp
    val xl = 24.dp

    /** The smallest thing a finger should have to hit. */
    val touch = 48.dp
}

object Radius {
    val sm = RoundedCornerShape(6.dp)
    val md = RoundedCornerShape(10.dp)
    val lg = RoundedCornerShape(16.dp)
}

val Inter = FontFamily(
    Font(R.font.inter_regular, FontWeight.Normal),
    Font(R.font.inter_medium, FontWeight.Medium),
    Font(R.font.inter_semibold, FontWeight.SemiBold),
    Font(R.font.inter_bold, FontWeight.Bold),
)

private fun type(size: TextUnit, line: TextUnit, weight: FontWeight = FontWeight.Normal) =
    TextStyle(fontFamily = Inter, fontSize = size, lineHeight = line, fontWeight = weight)

// Nothing below 11sp.
private val type = Typography(
    displayLarge = type(40.sp, 48.sp, FontWeight.Bold),
    displayMedium = type(34.sp, 42.sp, FontWeight.Bold),
    displaySmall = type(30.sp, 38.sp, FontWeight.Bold),
    headlineLarge = type(28.sp, 36.sp, FontWeight.Bold),
    headlineMedium = type(24.sp, 32.sp, FontWeight.Bold),
    headlineSmall = type(20.sp, 28.sp, FontWeight.SemiBold),
    titleLarge = type(18.sp, 24.sp, FontWeight.SemiBold),
    titleMedium = type(16.sp, 22.sp, FontWeight.SemiBold),
    titleSmall = type(14.sp, 20.sp, FontWeight.SemiBold),
    bodyLarge = type(16.sp, 24.sp),
    bodyMedium = type(14.sp, 20.sp),
    bodySmall = type(12.sp, 16.sp),
    labelLarge = type(14.sp, 20.sp, FontWeight.Medium),
    labelMedium = type(12.sp, 16.sp, FontWeight.Medium),
    labelSmall = type(11.sp, 14.sp, FontWeight.Medium),
)

private val colors = darkColorScheme(
    primary = Palette.Primary,
    onPrimary = Palette.OnPrimary,
    primaryContainer = Palette.Accent,
    onPrimaryContainer = Palette.Foreground,
    secondary = Palette.Primary,
    onSecondary = Palette.OnPrimary,
    secondaryContainer = Palette.Accent,
    onSecondaryContainer = Palette.Foreground,
    tertiary = Palette.TrackOverlay,
    onTertiary = Palette.Foreground,
    background = Palette.Background,
    onBackground = Palette.Foreground,
    surface = Palette.Card,
    onSurface = Palette.Foreground,
    surfaceVariant = Palette.Secondary,
    onSurfaceVariant = Palette.MutedForeground,
    surfaceTint = Color.Transparent,
    surfaceContainerLowest = Palette.Gutter,
    surfaceContainerLow = Palette.Background,
    surfaceContainer = Palette.Card,
    surfaceContainerHigh = Palette.Popover,
    surfaceContainerHighest = Palette.Secondary,
    inverseSurface = Palette.Foreground,
    inverseOnSurface = Palette.Background,
    error = Palette.Destructive,
    onError = Palette.Background,
    outline = Palette.Input,
    outlineVariant = Palette.Border,
)

/** Always dark: pictures are judged better with nothing bright around them. */
@Composable
fun GumeTheme(content: @Composable () -> Unit) {
    MaterialTheme(
        colorScheme = colors,
        typography = type,
        shapes = Shapes(Radius.sm, Radius.sm, Radius.md, Radius.lg, Radius.lg),
        content = content,
    )
}

/** The same conversion as the desktop's theme.rs, so both apps show the same colour. */
fun oklch(lightness: Float, chroma: Float, hueDegrees: Float): Color {
    val hue = hueDegrees * PI.toFloat() / 180f
    val a = chroma * cos(hue)
    val b = chroma * sin(hue)
    val l = (lightness + 0.396_337_78f * a + 0.215_803_76f * b).pow(3)
    val m = (lightness - 0.105_561_346f * a - 0.063_854_17f * b).pow(3)
    val s = (lightness - 0.089_484_18f * a - 1.291_485_5f * b).pow(3)
    return Color(
        red = encoded(4.076_741_7f * l - 3.307_711_6f * m + 0.230_969_94f * s),
        green = encoded(-1.268_438f * l + 2.609_757_4f * m - 0.341_319_4f * s),
        blue = encoded(-0.004_196_086_3f * l - 0.703_418_6f * m + 1.707_614_7f * s),
    )
}

/** Linear light to an sRGB channel. */
private fun encoded(channel: Float): Float =
    (if (channel >= 0.003_130_8f) 1.055f * channel.pow(1f / 2.4f) - 0.055f else 12.92f * channel).coerceIn(0f, 1f)
