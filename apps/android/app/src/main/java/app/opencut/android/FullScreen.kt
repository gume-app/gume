package app.opencut.android

import android.app.Activity
import android.content.Context
import android.content.ContextWrapper
import android.content.pm.ActivityInfo
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.displayCutout
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalAccessibilityManager
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import app.opencut.android.timeline.ScrubBar
import app.opencut.android.ui.IconAction
import app.opencut.android.ui.Space
import kotlinx.coroutines.delay

/** How long the controls stay over a playing video, in milliseconds. */
private const val STAY = 2500L

/**
 * The video and nothing else, the way up that suits it. The controls lie
 * over it: they go while it plays and come back with a tap.
 */
@Composable
fun FullScreen(editor: Editor, onExit: () -> Unit) {
    WholeScreen(wide = editor.timeline.ratio > 1)
    val playing = editor.playing
    var shown by remember { mutableStateOf(true) }
    // Goes up with each touch of the controls: they stay for as long again.
    var touches by remember { mutableStateOf(0) }
    val accessibility = LocalAccessibilityManager.current
    // Once it stops they are there, and a tap still clears the picture.
    LaunchedEffect(playing) { if (!playing) shown = true }
    LaunchedEffect(playing, shown, touches) {
        if (!playing || !shown) return@LaunchedEffect
        // Those who need more time, or a screen reader, get it.
        delay(accessibility?.calculateRecommendedTimeoutMillis(STAY, containsIcons = true, containsText = true, containsControls = true) ?: STAY)
        shown = false
    }
    val name = stringResource(R.string.shell_controls)
    Box(Modifier.fillMaxSize().background(Color.Black)) {
        PreviewArea(editor, Modifier.fillMaxSize().padding(cutout()), alone = true)
        Box(
            Modifier.fillMaxSize().clickable(remember { MutableInteractionSource() }, null, onClickLabel = name) {
                shown = !shown
            },
        )
        AnimatedVisibility(shown, Modifier.align(Alignment.BottomCenter), enter = fadeIn(), exit = fadeOut()) {
            Column(
                Modifier
                    .fillMaxWidth()
                    .background(Brush.verticalGradient(listOf(Color.Transparent, Color.Black.copy(alpha = 0.8f))))
                    .pointerInput(Unit) {
                        awaitPointerEventScope {
                            while (true) {
                                awaitPointerEvent(PointerEventPass.Initial)
                                touches++
                            }
                        }
                    }
                    .padding(cutout(evenDown = false))
                    .padding(start = Space.sm, end = Space.sm, top = Space.xl, bottom = Space.sm),
            ) {
                ScrubBar(editor, alone = true)
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(
                        "${formatTime(editor.playhead)} / ${formatTime(editor.timeline.duration)}",
                        Modifier.weight(1f).padding(start = Space.sm),
                        color = Color.White,
                        style = MaterialTheme.typography.labelMedium,
                        maxLines = 1,
                    )
                    PlayButton(editor)
                    Box(Modifier.weight(1f), contentAlignment = Alignment.CenterEnd) {
                        IconAction(R.drawable.ic_minimize, stringResource(R.string.shell_exit_full_screen), onExit)
                    }
                }
            }
        }
    }
}

@Composable
fun PlayButton(editor: Editor) = IconAction(
    if (editor.playing) R.drawable.ic_pause else R.drawable.ic_play,
    stringResource(if (editor.playing) R.string.shell_pause else R.string.shell_play),
    editor::togglePlay,
    enabled = editor.timeline.duration > 0,
    iconSize = 26.dp,
)

/**
 * Clear of the camera, by as much on the other side: the picture stays in the
 * middle. Not [evenDown], what is at the bottom may go all the way.
 */
@Composable
private fun cutout(evenDown: Boolean = true): PaddingValues {
    val inset = WindowInsets.displayCutout.asPaddingValues()
    val direction = LocalLayoutDirection.current
    val side = maxOf(inset.calculateLeftPadding(direction), inset.calculateRightPadding(direction))
    val (top, bottom) = inset.calculateTopPadding() to inset.calculateBottomPadding()
    return if (evenDown) PaddingValues(side, maxOf(top, bottom)) else PaddingValues(side, 0.dp, side, bottom)
}

/** Turns the phone for a [wide] video and hides the system's bars, for as long as this is there. */
@Composable
private fun WholeScreen(wide: Boolean) {
    val activity = LocalContext.current.activity() ?: return
    DisposableEffect(activity) {
        val bars = WindowCompat.getInsetsController(activity.window, activity.window.decorView)
        bars.systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
        bars.hide(WindowInsetsCompat.Type.systemBars())
        onDispose {
            bars.show(WindowInsetsCompat.Type.systemBars())
            activity.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_PORTRAIT
        }
    }
    LaunchedEffect(activity, wide) {
        activity.requestedOrientation =
            if (wide) ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE else ActivityInfo.SCREEN_ORIENTATION_PORTRAIT
    }
}

private tailrec fun Context.activity(): Activity? = when (this) {
    is Activity -> this
    is ContextWrapper -> baseContext.activity()
    else -> null
}
