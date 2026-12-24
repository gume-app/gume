package app.opencut.android.panels

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import app.opencut.android.AspectChoice
import app.opencut.android.Background
import app.opencut.android.Clip
import app.opencut.android.Editor
import app.opencut.android.LocalEditorUi
import app.opencut.android.R
import app.opencut.android.Timeline
import app.opencut.android.ui.ChipRow
import app.opencut.android.ui.FitText
import app.opencut.android.ui.FrameShape
import app.opencut.android.ui.IconAction
import app.opencut.android.ui.Palette
import app.opencut.android.ui.PanelFrame
import app.opencut.android.ui.Radius
import app.opencut.android.ui.SectionLabel
import app.opencut.android.ui.Space
import app.opencut.android.ui.inSquare
import app.opencut.android.ui.ratioName

// The shape of the video, and clips that have another.

// --- Format ---------------------------------------------------------------

/** The shape of the video: tall ones first, and where each is used. */
@Composable
fun FormatPanel(editor: Editor, onClose: () -> Unit) {
    val timeline = editor.timeline
    // The project's own shape, that has no number, goes last.
    val aspects = editor.catalog.aspects.sortedBy { ratioOf(it.value) ?: Float.MAX_VALUE }
    PanelFrame(stringResource(R.string.export_format), onClose) {
        Column(Modifier.selectableGroup(), verticalArrangement = Arrangement.spacedBy(Space.sm)) {
            aspects.chunked(3).forEach { row ->
                Row(horizontalArrangement = Arrangement.spacedBy(Space.sm)) {
                    row.forEach { aspect ->
                        AspectCard(aspect, ratioOf(aspect.value) ?: timeline.originalRatio(), aspect.value == timeline.aspect) {
                            if (aspect.value != timeline.aspect) editor.setAspect(aspect.value)
                        }
                    }
                }
            }
        }
        val misfits = timeline.misfits
        if (misfits.isNotEmpty()) {
            SectionLabel(stringResource(R.string.export_misfits))
            FitChoices(editor, misfits)
        }
    }
}

@Composable
private fun RowScope.AspectCard(aspect: AspectChoice, ratio: Float, on: Boolean, onPick: () -> Unit) = Row(
    Modifier
        .weight(1f)
        .heightIn(min = 64.dp)
        .clip(Radius.md)
        .background(Palette.Secondary)
        .border(2.dp, if (on) Palette.Primary else Color.Transparent, Radius.md)
        .selectable(on, role = Role.RadioButton, onClick = onPick)
        .padding(horizontal = 6.dp, vertical = 6.dp),
    verticalAlignment = Alignment.CenterVertically,
    horizontalArrangement = Arrangement.spacedBy(6.dp),
) {
    val color = if (on) Palette.Primary else Palette.Foreground
    FrameShape(ratio, 26.dp, color)
    Column(Modifier.weight(1f)) {
        // "Original" says which shape that is in its place.
        FitText(ratioName(ratio), color, MaterialTheme.typography.labelLarge)
        Text(
            if (ratioOf(aspect.value) == null) aspect.label else aspect.hint,
            color = Palette.MutedForeground,
            style = MaterialTheme.typography.labelSmall,
            maxLines = 3,
            overflow = TextOverflow.Ellipsis,
        )
    }
}

/** "16:9" as a number; null for "Original". */
private fun ratioOf(aspect: String): Float? {
    val (width, height) = aspect.split(':').mapNotNull(String::toFloatOrNull).takeIf { it.size == 2 } ?: return null
    return width / height
}

/** Of the first clip with a picture, which "Original" follows. */
private fun Timeline.originalRatio(): Float {
    val clips = main + lanes.flatMap { it.clips }
    val first = clips.firstNotNullOfOrNull { clip -> mediaOf(clip)?.takeIf { it.width > 0 && it.height > 0 } }
    return first?.let { it.width.toFloat() / it.height } ?: (16f / 9)
}

// --- Clips of another shape -------------------------------------------------

/** How a clip of another shape sits in the frame. */
private enum class Fit(val label: Int) {
    Whole(R.string.look_fit),
    Fill(R.string.look_fill),
    Blurred(R.string.export_fit_blurred),
}

/** How it is now; null with a colour behind it, which isn't one of these. */
private fun fitOf(clip: Clip): Fit? = when {
    clip.fill -> Fit.Fill
    clip.background is Background.Blur -> Fit.Blurred
    clip.background == Background.Black -> Fit.Whole
    else -> null
}

/** The middle of the desktop's slider. */
private const val BLUR = 0.5

/** One tap each, for all of [clips] at once. */
@Composable
private fun FitChoices(editor: Editor, clips: List<Clip>, modifier: Modifier = Modifier) {
    val now = clips.map(::fitOf).distinct().singleOrNull()
    val frame = editor.timeline.ratio
    val clip = editor.timeline.ratioOf(clips.first()) ?: frame
    Row(modifier.fillMaxWidth().selectableGroup(), horizontalArrangement = Arrangement.spacedBy(Space.sm)) {
        Fit.entries.forEach { fit ->
            val on = fit == now
            Column(
                Modifier
                    .weight(1f)
                    .heightIn(min = 56.dp)
                    .clip(Radius.md)
                    .background(Palette.Secondary)
                    .border(2.dp, if (on) Palette.Primary else Color.Transparent, Radius.md)
                    .selectable(on, role = Role.RadioButton) {
                        // What is picked has to be seen.
                        if (clips.none(editor::isAt)) editor.seek(clips.first().start)
                        editor.setFit(
                            clips.map { it.id }, fit == Fit.Fill,
                            when (fit) {
                                Fit.Whole -> Background.Black
                                Fit.Fill -> null
                                Fit.Blurred -> Background.Blur(BLUR)
                            },
                        )
                    }
                    .padding(horizontal = 6.dp, vertical = 6.dp),
                verticalArrangement = Arrangement.spacedBy(Space.xs, Alignment.CenterVertically),
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                FitPicture(fit, frame, clip, 24.dp)
                FitText(stringResource(fit.label), if (on) Palette.Primary else Palette.Foreground, MaterialTheme.typography.labelSmall)
            }
        }
    }
}

private fun Editor.isAt(clip: Clip) = playhead >= clip.start && playhead < clip.end

/** A frame with a clip of another shape in it. */
@Composable
private fun FitPicture(fit: Fit, frame: Float, clip: Float, side: Dp) {
    val size = inSquare(frame, side)
    val behind = when (fit) {
        Fit.Whole -> Color.Black
        Fit.Fill -> Palette.TrackVideo
        Fit.Blurred -> Palette.TrackVideo.copy(alpha = 0.45f)
    }
    Box(Modifier.size(size).clip(RoundedCornerShape(3.dp)).background(behind), contentAlignment = Alignment.Center) {
        if (fit != Fit.Fill) {
            val (across, down) = if (clip > frame) size.width to size.width / clip else size.height * clip to size.height
            Box(Modifier.size(across, down).background(Palette.TrackVideo))
        }
    }
}

/** Which clips a choice is for. */
private enum class Scope { One, Asked, All }

/**
 * What to do with clips whose shape isn't the frame's: the ones just
 * imported, or the one selected. Nothing changes until something is picked,
 * and others change only when they are asked for.
 */
@Composable
fun FitPanel(editor: Editor, onClose: () -> Unit) {
    val ui = LocalEditorUi.current
    val misfits = editor.timeline.misfits
    val asked = misfits.filter { it.id in ui.fitting }.ifEmpty { return }
    var scope by remember(ui.fitting) { mutableStateOf(if (asked.size > 1) Scope.Asked else Scope.One) }
    // Never one that isn't asked about, even when that is what is seen.
    val clip = asked.firstOrNull(editor::isAt) ?: asked.first()
    LaunchedEffect(ui.fitting) { if (!editor.isAt(clip)) editor.seek(clip.start) }
    val title = stringResource(R.string.export_fit_title)
    val done: @Composable () -> Unit = {
        IconAction(R.drawable.ic_check, stringResource(R.string.shell_done), onClose, tint = Palette.Primary)
    }
    Column(Modifier.fillMaxWidth().background(Palette.Card).semantics { paneTitle = title }.padding(vertical = Space.xs)) {
        val several = misfits.size > 1
        if (several) {
            val options = listOfNotNull(
                stringResource(R.string.export_fit_one) to Scope.One,
                (stringResource(R.string.export_fit_these, asked.size) to Scope.Asked).takeIf { asked.size in 2..<misfits.size },
                stringResource(R.string.export_fit_all, misfits.size) to Scope.All,
            )
            // Asked about all of them: that is the last one.
            val on = if (scope == Scope.Asked && asked.size == misfits.size) Scope.All else scope
            Row(Modifier.padding(start = Space.lg, end = Space.xs), verticalAlignment = Alignment.CenterVertically) {
                ChipRow(options, on, { scope = it }, Modifier.weight(1f))
                done()
            }
        }
        Row(Modifier.padding(start = Space.lg, end = if (several) Space.lg else Space.xs), verticalAlignment = Alignment.CenterVertically) {
            val clips = when (scope) {
                Scope.One -> listOf(clip)
                Scope.Asked -> asked
                Scope.All -> misfits
            }
            FitChoices(editor, clips, Modifier.weight(1f))
            if (!several) done()
        }
    }
}
