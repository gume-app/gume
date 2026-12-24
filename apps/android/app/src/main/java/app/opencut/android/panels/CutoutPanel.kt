package app.opencut.android.panels

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import app.opencut.android.Clip
import app.opencut.android.Cutout
import app.opencut.android.Editor
import app.opencut.android.LocalEditorUi
import app.opencut.android.Panel
import app.opencut.android.QualityChoice
import app.opencut.android.R
import app.opencut.android.Timeline
import app.opencut.android.patch
import app.opencut.android.ui.ChipRow
import app.opencut.android.ui.ConfirmDialog
import app.opencut.android.ui.Hint
import app.opencut.android.ui.Palette
import app.opencut.android.ui.PrimaryButton
import app.opencut.android.ui.SecondaryButton
import app.opencut.android.ui.Space
import app.opencut.android.ui.SwitchRow
import app.opencut.android.ui.ValueSlider
import kotlin.math.abs
import kotlin.math.roundToInt
import org.json.JSONObject

// Taking away what is behind people, and the download its fine quality needs
// for exports, offered here and in the export panel.

/** Changes how the background is removed, in the clips where it is. */
private fun Chosen.cutout(live: Boolean = false, change: JSONObject) =
    look(live) { _, look -> look.cutout?.let { patch("cutout" to change) } }

/** Keeps the people in the picture and clears the rest. */
@Composable
fun CutoutPanel(editor: Editor, onClose: () -> Unit) = LookPanel(editor, R.string.look_cutout, onClose) { chosen ->
    val cut = chosen.all.filter { it.look.cutout != null }
    SwitchRow(
        stringResource(R.string.look_cutout_on),
        cut.size == chosen.all.size,
        // Clips that had it on already keep their settings.
        { on -> chosen.look { _, _ -> if (on) patch("cutout" to JSONObject()) else patch("cutout" to null) } },
        hint = stringResource(if (cut.isEmpty()) R.string.look_cutout_hint else R.string.look_cutout_people),
    )
    if (cut.isEmpty()) {
        FineProgress(editor)
        return@LookPanel
    }
    Behind(editor, cut)

    val qualities = editor.catalog.cutoutQualities
    val fine = qualities.firstOrNull { it.value == Cutout.FINE }
    ChipRow(
        qualities.map { (if (it.downloaded) it.label else stringResource(R.string.look_cutout_size, it.label, it.megabytes)) to it.value },
        cut.map { it.look.cutout?.quality }.distinct().singleOrNull(),
        { quality -> chosen.cutout(change = patch("quality" to quality)) },
    )
    val fast = qualities.firstOrNull { it.value == Cutout.FAST }
    if (fine != null && fast != null) Hint(stringResource(R.string.look_cutout_fine_hint, fine.label, fast.label))
    if (editor.jobs.cutoutModel != null) FineProgress(editor)
    else if (fine?.downloaded == false && cut.any { it.look.cutout?.quality == Cutout.FINE }) {
        FineDownload(editor, fine) { text, onClick -> SecondaryButton(text, onClick, Modifier.fillMaxWidth(), icon = R.drawable.ic_download) }
    }

    val shown = chosen.clip.look.cutout ?: cut.first().look.cutout ?: return@LookPanel
    val rest = Cutout()
    val limits = editor.catalog.limits
    val normal = stringResource(R.string.look_cutout_edge_normal)
    val tighter = stringResource(R.string.look_cutout_tighter)
    val looser = stringResource(R.string.look_cutout_looser)
    ValueSlider(
        stringResource(R.string.look_cutout_edge),
        shown.edge.toFloat(),
        { chosen.cutout(live = true, patch("edge" to it)) },
        range = limits.cutoutEdge.toFloats(),
        default = rest.edge.toFloat(),
        format = { value ->
            val whole = (abs(value) * 100).roundToInt()
            if (whole == 0) normal else (if (value < 0) tighter else looser).format(whole)
        },
        onFinished = editor::endLive,
    )
    ValueSlider(
        stringResource(R.string.look_cutout_softness),
        shown.softness.toFloat(),
        { chosen.cutout(live = true, patch("softness" to it)) },
        range = limits.cutoutSoftness.toFloats(),
        default = rest.softness.toFloat(),
        onFinished = editor::endLive,
    )
}

private fun ClosedFloatingPointRange<Double>.toFloats() = start.toFloat()..endInclusive.toFloat()

/** What to put behind the people of main-track clips. An overlay shows what is below it. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Behind(editor: Editor, cut: List<Clip>) {
    val ui = LocalEditorUi.current
    val pickers = LocalPickers.current
    if (cut.none(editor.timeline::isOnMain)) return
    // One row where it fits: on a small screen the qualities below should show.
    FlowRow(horizontalArrangement = Arrangement.spacedBy(Space.sm), verticalArrangement = Arrangement.spacedBy(Space.sm)) {
        Hint(stringResource(R.string.look_cutout_behind), Modifier.align(Alignment.CenterVertically))
        SecondaryButton(stringResource(R.string.look_cutout_color), { ui.open(Panel.Background, back = Panel.Cutout) })
        val one = cut.singleOrNull()
        if (one != null) SecondaryButton(stringResource(R.string.look_cutout_video), { pickers.behind(one.id) })
    }
}

/** Those an export of [range] shows with the fine quality, as `cuts_out_finely` in the engine has it; null is everything. */
internal fun Timeline.fineClips(range: ClosedFloatingPointRange<Double>?): List<Clip> {
    fun Clip.shows(before: Double = 0.0, after: Double = 0.0): Boolean {
        val from = start - before
        // A single picture is the one at the start.
        return range == null || (from < range.endInclusive || from <= range.start) && end + after >= range.start
    }
    // A transition shows both clips on either side of the cut.
    fun beyond(clip: Clip?, next: Clip?) =
        if (clip?.transition == null || next == null) 0.0 else minOf(clip.transitionDuration, clip.duration, next.duration) / 2
    val onMain = if (mainTrack.hidden) emptyList() else main.filterIndexed { index, clip ->
        clip.shows(beyond(main.getOrNull(index - 1), clip), beyond(clip, main.getOrNull(index + 1)))
    }
    val over = lanes.filter { it.kind == "overlay" && !it.hidden }.flatMap { it.clips }.filter { it.shows() }
    return (onMain + over).filter { it.look.cutout?.quality == Cutout.FINE }
}

/** A button that asks before it downloads: how much, and best on Wi-Fi. */
@Composable
private fun FineDownload(editor: Editor, fine: QualityChoice, button: @Composable (text: String, onClick: () -> Unit) -> Unit) {
    var asking by remember { mutableStateOf(false) }
    button(stringResource(R.string.look_cutout_download, fine.megabytes)) { asking = true }
    if (!asking) return
    ConfirmDialog(
        stringResource(R.string.look_cutout_ask_title), stringResource(R.string.look_cutout_ask, fine.megabytes),
        stringResource(R.string.look_cutout_ask_yes), { editor.downloadCutoutModel(fine.value) }, { asking = false },
    )
}

/** How far the download is, while there is one. It goes on without this being shown. */
@Composable
internal fun FineProgress(editor: Editor) {
    val job = editor.jobs.cutoutModel?.takeIf { !it.done } ?: return
    Hint(stringResource(R.string.look_cutout_downloading))
    ProgressRow(job.progress) { editor.cancel("cutout_model") }
}

/** In place of the export button while the export would fail: the download, or [onFast]. */
@Composable
internal fun FineMissing(editor: Editor, onFast: () -> Unit) {
    val fine = editor.catalog.cutoutQualities.firstOrNull { it.value == Cutout.FINE } ?: return
    Text(
        stringResource(R.string.look_cutout_missing), Modifier.padding(top = Space.sm),
        color = Palette.Foreground, style = MaterialTheme.typography.bodyMedium,
    )
    FineProgress(editor)
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(Space.sm)) {
        SecondaryButton(stringResource(R.string.look_cutout_use_fast), onFast, Modifier.weight(1f))
        if (editor.jobs.cutoutModel == null) {
            FineDownload(editor, fine) { text, onClick -> PrimaryButton(text, onClick, Modifier.weight(1f), icon = R.drawable.ic_download) }
        }
    }
}
