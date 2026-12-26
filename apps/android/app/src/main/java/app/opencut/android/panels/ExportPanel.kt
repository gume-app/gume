package app.opencut.android.panels

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Environment
import android.text.format.Formatter
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import app.opencut.android.Editor
import app.opencut.android.Estimate
import app.opencut.android.ExportOptions
import app.opencut.android.Exported
import app.opencut.android.LocalEditorUi
import app.opencut.android.MediaFiles
import app.opencut.android.Panel
import app.opencut.android.R
import app.opencut.android.Timeline
import app.opencut.android.formatTime
import app.opencut.android.ui.ChipRow
import app.opencut.android.ui.Hint
import app.opencut.android.ui.Palette
import app.opencut.android.ui.PanelFrame
import app.opencut.android.ui.PrimaryButton
import app.opencut.android.ui.ProgressDialog
import app.opencut.android.ui.SecondaryButton
import app.opencut.android.ui.SectionLabel
import app.opencut.android.ui.Space
import app.opencut.android.ui.ValueSlider
import kotlinx.coroutines.launch
import kotlin.math.roundToInt

/** The panels here that work. Until one is listed, the toolbar has no button for it. */
val exportPanelsReady: Set<Panel> = setOf(Panel.Export, Panel.Format, Panel.Fit)

/** The shortest part of a video that can be exported, in seconds. */
private const val SHORTEST = 0.5

@Composable
fun ExportPanel(editor: Editor, onClose: () -> Unit) {
    val ui = LocalEditorUi.current
    var canceled by remember { mutableStateOf(false) }
    // Opened again, it is about the next export; one not saved can still be.
    DisposableEffect(editor) { onDispose { if (editor.exported != Exported.NotSaved) editor.forgetExport() } }

    PanelFrame(stringResource(R.string.export_title), onClose, scroll = false) {
        val end = editor.exported
        if (end != null) {
            Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(Space.sm)) {
                Result(editor, end, editor::publish, editor::forgetExport)
            }
        } else {
            Column(
                Modifier.weight(1f).fillMaxWidth().verticalScroll(rememberScrollState()),
                verticalArrangement = Arrangement.spacedBy(Space.sm),
            ) {
                Settings(editor, ui.export) { ui.export = it }
            }
            Go(editor, ui.export) {
                canceled = false
                editor.startExport(ui.export.over(editor.timeline, editor.playhead))
            }
        }
    }

    val job = editor.jobs.export
    if (job != null || editor.publishing) KeepScreenOn()
    if (editor.publishing) {
        ProgressDialog(stringResource(R.string.export_saving), null, null)
    } else if (job != null) {
        ProgressDialog(
            stringResource(if (canceled) R.string.export_stopping else R.string.export_running),
            if (canceled) null else job.progress,
            if (canceled) null else ({ canceled = true; editor.cancel("export") }),
            stringResource(R.string.export_keep_open),
        )
    }
}

// --- Settings -------------------------------------------------------------

/** Video first, then what else there is; each with the formats behind it. */
private val Kinds = listOf(
    R.string.export_kind_video to listOf("Mp4", "Hevc"),
    R.string.export_kind_sound to listOf("M4a", "Wav"),
    R.string.export_kind_gif to listOf("Gif"),
    R.string.export_kind_picture to listOf("Png"),
)

/** Only the settings the format has. */
@Composable
private fun Settings(editor: Editor, options: ExportOptions, onChange: (ExportOptions) -> Unit) {
    val catalog = editor.catalog
    val format = options.format
    // The catalog lists only what this phone can write.
    val available = catalog.formats.associate { it.value to it.label }
    val kinds = Kinds.mapNotNull { (label, formats) -> formats.filter { it in available }.ifEmpty { null }?.let { label to it } }
    val kind = kinds.firstOrNull { format in it.second }?.second
    ChipRow(kinds.map { (label, formats) -> stringResource(label) to formats }, kind, { if (it != kind) onChange(options.copy(format = it.first())) })
    if (kind != null && kind.size > 1) {
        ChipRow(kind.map { available.getValue(it) to it }, format, { onChange(options.copy(format = it)) })
    }

    val video = format == "Mp4" || format == "Hevc"
    if (video || format == "Png") {
        SectionLabel(stringResource(R.string.export_resolution))
        ChipRow(catalog.resolutions.map { it.label to it.value }, options.resolution, { onChange(options.copy(resolution = it)) })
    }
    if (video) {
        SectionLabel(stringResource(R.string.export_frame_rate))
        val same = stringResource(R.string.export_same, editor.timeline.frameRate.roundToInt())
        // Its own type: a null in a chip row means that nothing is chosen.
        ChipRow(
            // The highest first: at the end of the row nobody finds it.
            catalog.frameRates.sortedByDescending { it ?: Int.MAX_VALUE }.map { (it?.toString() ?: same) to (it ?: 0) }, options.frameRate ?: 0,
            { onChange(options.copy(frameRate = it.takeIf { rate -> rate > 0 })) },
        )
        SectionLabel(stringResource(R.string.export_quality))
        val megabits = stringResource(R.string.export_megabits)
        // One list: a quality, or exactly so many bits.
        ChipRow<Any>(
            catalog.exportQualities.map { it.label to it.value } +
                catalog.videoBitRates.filterNotNull().map { megabits.format(it / 1_000_000) to it },
            options.videoBitRate ?: options.quality,
            { onChange(if (it is Int) options.copy(videoBitRate = it) else options.copy(quality = it as String, videoBitRate = null)) },
        )
    }
    if (format == "Gif") {
        SectionLabel(stringResource(R.string.export_size))
        ChipRow(catalog.gifSizes.map { it.label to it.value }, options.gifSize, { onChange(options.copy(gifSize = it)) })
        SectionLabel(stringResource(R.string.export_frame_rate))
        ChipRow(catalog.gifFrameRates.map { "$it" to it }, options.gifFrameRate, { onChange(options.copy(gifFrameRate = it)) })
    }
    if (video || format == "M4a") {
        SectionLabel(stringResource(R.string.export_sound))
        val kilobits = stringResource(R.string.export_kilobits)
        ChipRow(catalog.audioBitRates.map { kilobits.format(it / 1000) to it }, options.audioBitRate, { onChange(options.copy(audioBitRate = it)) })
    }
    if (format == "Png") Hint(stringResource(R.string.export_frame_at, formatTime(editor.playhead)))
    else Range(editor, options, onChange)
}

/** All of the video or a part of it. The preview follows its ends. */
@Composable
private fun Range(editor: Editor, options: ExportOptions, onChange: (ExportOptions) -> Unit) {
    val timeline = editor.timeline
    val length = timeline.duration
    if (length <= SHORTEST) return
    SectionLabel(stringResource(R.string.export_range))
    val range = options.over(timeline, editor.playhead).range
    ChipRow(
        listOf(stringResource(R.string.export_range_all) to false, stringResource(R.string.export_range_part) to true),
        range != null,
        { part ->
            if (part == (range != null)) return@ChipRow
            // The selected clip is the likely part.
            val clip = timeline.selectedClip?.takeIf { it.duration >= SHORTEST }
            onChange(options.copy(range = if (part) (clip?.start ?: 0.0)..(clip?.end ?: length) else null))
        },
    )
    if (range == null) return
    fun set(from: Double, to: Double, shown: Double) {
        onChange(options.copy(range = from..to))
        editor.seek(shown)
    }
    val time = { at: Float -> formatTime(at.toDouble()) }
    ValueSlider(
        stringResource(R.string.export_from), range.start.toFloat(),
        { val from = it.toDouble().coerceAtMost(range.endInclusive - SHORTEST).coerceAtLeast(0.0); set(from, range.endInclusive, from) },
        range = 0f..length.toFloat(), format = time,
    )
    ValueSlider(
        stringResource(R.string.export_to), range.endInclusive.toFloat(),
        { val to = it.toDouble().coerceAtLeast(range.start + SHORTEST).coerceAtMost(length); set(range.start, to, to) },
        range = 0f..length.toFloat(), format = time,
    )
}

/** These options for the timeline as it is now: it may have got shorter since the part was chosen. */
private fun ExportOptions.over(timeline: Timeline, playhead: Double): ExportOptions {
    if (format == "Png") return copy(range = playhead..playhead)
    val part = range ?: return this
    val to = part.endInclusive.coerceAtMost(timeline.duration)
    // A hair less: the shortest part mustn't vanish in rounding.
    return copy(range = if (to - part.start < SHORTEST - 1e-6) null else part.start..to)
}

/** What will come out, about how big, and the button. */
@Composable
private fun Go(editor: Editor, options: ExportOptions, onGo: () -> Unit) {
    val context = LocalContext.current
    val timeline = editor.timeline
    val scope = rememberCoroutineScope()
    // The size of a picture doesn't change with the playhead, but what it needs does.
    val sized = options.over(timeline, 0.0)
    val fineHere by remember(timeline, options.format) {
        derivedStateOf { options.format == "Png" && timeline.fineClips(editor.playhead..editor.playhead).isNotEmpty() }
    }
    var estimate by remember { mutableStateOf<Estimate?>(null) }
    // What it needs may have been downloaded meanwhile.
    val models = editor.catalog.cutoutQualities
    LaunchedEffect(sized, timeline.edits, timeline.duration, models, fineHere) {
        estimate = editor.estimate(options.over(timeline, editor.playhead))
    }
    var checking by remember { mutableStateOf(false) }
    // Asks once more: the answer above may be from a moment ago.
    val go = {
        if (!checking) {
            checking = true
            scope.launch {
                val now = editor.estimate(options.over(editor.timeline, editor.playhead))
                checking = false
                if (now != null) estimate = now
                if (now?.needsFineModel == true) editor.message = context.getString(R.string.engine_error_fine_model_missing) else onGo()
            }
        }
    }
    if (estimate?.needsFineModel == true) {
        FineMissing(editor) { if (editor.useFastCutout(timeline.fineClips(options.over(timeline, editor.playhead).range))) go() }
        return
    }
    FineProgress(editor)
    Row(
        Modifier.fillMaxWidth(),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Space.md),
    ) {
        Column(Modifier.weight(1f)) {
            estimate?.let {
                Hint(summary(context, sized, it, timeline.duration))
                // Once while it is made, and again in the gallery.
                if (context.cacheDir.usableSpace < it.bytes * 2) {
                    Text(stringResource(R.string.export_no_room), color = Palette.Destructive, style = MaterialTheme.typography.bodySmall)
                }
            }
        }
        PrimaryButton(stringResource(R.string.export_start), go, enabled = timeline.duration > 0, icon = R.drawable.ic_download)
    }
}

private fun summary(context: Context, options: ExportOptions, estimate: Estimate, duration: Double): String {
    val size = context.getString(R.string.export_about, Formatter.formatShortFileSize(context, estimate.bytes))
    val length = formatTime(options.range?.let { it.endInclusive - it.start } ?: duration)
    val picture = "${estimate.width} × ${estimate.height}"
    val parts = when (options.format) {
        "Mp4", "Hevc" -> listOf(picture, context.getString(R.string.export_fps, estimate.frameRate), length, size)
        "Gif" -> listOf(context.getString(R.string.export_fps, options.gifFrameRate), length, size)
        "Png" -> listOf(picture, size)
        else -> listOf(length, size)
    }
    return parts.joinToString(" · ")
}

// --- Afterwards -----------------------------------------------------------

/** Where `MediaFiles.publish` puts each kind. */
private fun folder(context: Context, format: String) = MediaFiles.album(
    context,
    when (format) {
        "M4a", "Wav" -> Environment.DIRECTORY_MUSIC
        "Gif", "Png" -> Environment.DIRECTORY_PICTURES
        else -> Environment.DIRECTORY_MOVIES
    },
)

@Composable
private fun Result(editor: Editor, end: Exported, onRetry: () -> Unit, onAgain: () -> Unit) {
    val context = LocalContext.current
    val open = rememberOpener(editor)
    val text = when (end) {
        is Exported.Saved -> stringResource(R.string.export_saved, folder(context, end.format))
        Exported.NotSaved -> stringResource(R.string.export_not_saved)
        is Exported.Failed -> stringResource(R.string.export_failed, end.why)
    }
    Text(text, color = if (end is Exported.Saved) Palette.Foreground else Palette.Destructive, style = MaterialTheme.typography.bodyMedium)
    when (end) {
        is Exported.Saved -> {
            val shareWith = stringResource(R.string.export_share)
            PrimaryButton(
                shareWith, { open { context.startActivity(Intent.createChooser(context.sending(end.uri), shareWith)) } },
                Modifier.fillMaxWidth(), icon = R.drawable.ic_upload,
            )
            SecondaryButton(
                stringResource(R.string.export_open), { open { context.startActivity(context.viewing(end.uri)) } },
                Modifier.fillMaxWidth(), icon = R.drawable.ic_play,
            )
        }
        Exported.NotSaved -> PrimaryButton(stringResource(R.string.export_retry), onRetry, Modifier.fillMaxWidth())
        is Exported.Failed -> {}
    }
    SecondaryButton(stringResource(R.string.export_again), onAgain, Modifier.fillMaxWidth())
}

private fun Context.typeOf(uri: Uri) = contentResolver.getType(uri) ?: "*/*"

private fun Context.sending(uri: Uri) = Intent(Intent.ACTION_SEND)
    .setType(typeOf(uri))
    .putExtra(Intent.EXTRA_STREAM, uri)
    .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)

private fun Context.viewing(uri: Uri) = Intent(Intent.ACTION_VIEW)
    .setDataAndType(uri, typeOf(uri))
    .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
