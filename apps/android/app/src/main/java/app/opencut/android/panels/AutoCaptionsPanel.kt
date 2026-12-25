package app.opencut.android.panels

import androidx.compose.foundation.clickable
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import app.opencut.android.CaptionOptions
import app.opencut.android.CaptionsStatus
import app.opencut.android.Clip
import app.opencut.android.Editor
import app.opencut.android.LocalEditorUi
import app.opencut.android.Panel
import app.opencut.android.QualityChoice
import app.opencut.android.R
import app.opencut.android.ui.Hint
import app.opencut.android.ui.IconAction
import app.opencut.android.ui.Palette
import app.opencut.android.ui.PanelFrame
import app.opencut.android.ui.PrimaryButton
import app.opencut.android.ui.Radius
import app.opencut.android.ui.SectionLabel
import app.opencut.android.ui.Space
import app.opencut.android.ui.percent
import java.util.Locale

/** One already here beats one to download. */
private val Preferred = listOf("Better", "Best", "Fast")

/** Something with sound to listen to: what `CaptionOptions.source` calls it, its name, and its clips. */
private class Source(val value: String, val label: String, val clips: List<Clip>) {
    val heard get() = clips.any { it.hasAudio }
}

/** Writes captions from the speech, on the phone itself. It goes on while the panel is closed. */
@Composable
fun AutoCaptionsPanel(editor: Editor, onClose: () -> Unit) {
    val ui = LocalEditorUi.current
    val timeline = editor.timeline
    val catalog = editor.catalog
    val job = editor.jobs.captions
    val sources = sources(editor)
    var picked by rememberSaveable { mutableStateOf("all") }
    // A track or clip may be gone by now.
    val source = sources.firstOrNull { it.value == picked } ?: sources.first()
    // Most people caption the language their phone speaks.
    val own = Locale.getDefault().language.takeIf { own -> catalog.languages.any { it.value == own } }
    var spoken by rememberSaveable { mutableStateOf<String?>(null) }
    val language = spoken ?: own ?: "auto"
    var wanted by rememberSaveable { mutableStateOf<String?>(null) }
    val models = catalog.captionQualities
    val quality = models.firstOrNull { it.value == wanted }
        ?: Preferred.firstNotNullOfOrNull { name -> models.firstOrNull { it.value == name && it.downloaded } }
        ?: models.firstOrNull()

    // Captions that arrive while this is open are shown.
    var before by remember { mutableStateOf(if (job != null) timeline.captions else null) }
    LaunchedEffect(job == null) {
        val old = before
        if (job != null || old == null) return@LaunchedEffect
        before = null
        val now = editor.timeline.captions
        if (now.isNotEmpty() && now != old) ui.open(Panel.CaptionsList)
    }

    PanelFrame(stringResource(R.string.text_auto), onClose) {
        if (job != null) {
            Writing(job) { editor.cancel("captions") }
            return@PanelFrame
        }
        SelectField(
            stringResource(R.string.text_language), catalog.languages.map { it.label to it.value }, language, { spoken = it },
        )
        SelectField(stringResource(R.string.text_source), sources.map { it.label to it.value }, source.value, { picked = it })
        SectionLabel(stringResource(R.string.text_model))
        Column(Modifier.selectableGroup()) {
            models.forEach { ModelRow(editor, it, on = it == quality) { wanted = it.value } }
        }
        PrimaryButton(
            stringResource(R.string.text_generate),
            {
                if (quality != null) {
                    before = timeline.captions
                    editor.startCaptions(CaptionOptions(quality.value, language, source.value))
                }
            },
            Modifier.fillMaxWidth(),
            // One download of the model at a time.
            enabled = source.heard && quality != null && editor.jobs.model == null,
            icon = R.drawable.ic_sparkles,
        )
        when {
            !source.heard -> Hint(stringResource(R.string.text_no_sound))
            timeline.captions.isEmpty() -> Unit
            source.value == "all" -> Hint(stringResource(R.string.text_replaces_all))
            else -> Hint(stringResource(R.string.text_replaces_some))
        }
        Hint(stringResource(R.string.text_private))
    }
}

/** All that is heard, one track, or the selected clip. */
@Composable
private fun sources(editor: Editor): List<Source> {
    val timeline = editor.timeline
    val found = mutableListOf(
        Source("all", stringResource(R.string.text_source_all), timeline.allClips),
        Source("main", timeline.mainTrack.name.ifEmpty { stringResource(R.string.text_source_main) }, timeline.main),
    )
    for ((kind, name) in listOf("overlay" to R.string.text_source_overlay, "audio" to R.string.text_source_audio)) {
        timeline.lanes.filter { it.kind == kind }.forEachIndexed { index, lane ->
            val source = Source("${lane.id}", lane.name.ifEmpty { stringResource(name, index + 1) }, lane.clips)
            if (source.heard) found += source
        }
    }
    timeline.selectedClip?.let { found += Source("${it.id}", stringResource(R.string.text_source_clip, it.name), listOf(it)) }
    return found
}

@Composable
private fun Writing(job: CaptionsStatus, onCancel: () -> Unit) {
    val stage = when (job.stage) {
        "downloading" -> R.string.text_stage_downloading
        "reading" -> R.string.text_stage_reading
        "listening" -> R.string.text_stage_listening
        else -> R.string.text_stage_working
    }
    Text(stringResource(stage), color = Palette.Foreground, style = MaterialTheme.typography.bodyMedium)
    // Nobody knows how long these two take.
    val progress = job.progress.takeIf { job.stage == "downloading" || job.stage == "listening" }
    ProgressRow(progress, onCancel)
    Hint(stringResource(R.string.text_go_on))
}

@Composable
internal fun ProgressRow(progress: Float?, onCancel: () -> Unit) {
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.sm)) {
        if (progress == null) {
            LinearProgressIndicator(Modifier.weight(1f), color = Palette.Primary, trackColor = Palette.Accent)
        } else {
            LinearProgressIndicator({ progress.coerceIn(0f, 1f) }, Modifier.weight(1f), Palette.Primary, Palette.Accent)
            Text(percent(progress), color = Palette.Foreground, style = MaterialTheme.typography.labelMedium)
        }
        IconAction(R.drawable.ic_x, stringResource(R.string.shell_cancel), onCancel, tint = Palette.MutedForeground)
    }
}

/** A speech model: its size, and whether it is here, coming, or to be downloaded. */
@Composable
private fun ModelRow(editor: Editor, model: QualityChoice, on: Boolean, onPick: () -> Unit) {
    val coming = editor.jobs.model
    Column {
        Row(
            Modifier
                .fillMaxWidth()
                .heightIn(min = 52.dp)
                .clip(Radius.md)
                .selectable(on, role = Role.RadioButton, onClick = onPick),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(Space.md),
        ) {
            RadioButton(on, null, Modifier.padding(start = Space.xs))
            Column(Modifier.weight(1f)) {
                Text(model.label, color = Palette.Foreground, style = MaterialTheme.typography.bodyMedium)
                Hint(
                    stringResource(if (model.downloaded) R.string.text_model_here else R.string.text_model_size, model.megabytes),
                )
            }
            when {
                model.downloaded ->
                    Icon(painterResource(R.drawable.ic_check), null, Modifier.padding(Space.md).size(20.dp), Palette.Primary)
                coming == null -> IconAction(
                    R.drawable.ic_download, stringResource(R.string.text_model_download, model.label),
                    { editor.downloadModel(model.value) },
                )
            }
        }
        if (coming?.quality == model.value && !coming.done) ProgressRow(coming.progress) { editor.cancel("model") }
    }
}

/** One of many choices behind a field. */
@Composable
private fun SelectField(label: String, options: List<Pair<String, String>>, selected: String, onSelect: (String) -> Unit) {
    var open by remember { mutableStateOf(false) }
    Box {
        Row(
            Modifier
                .fillMaxWidth()
                .heightIn(min = 52.dp)
                .clip(Radius.md)
                .background(Palette.Secondary)
                .clickable(role = Role.DropdownList) { open = true }
                .padding(horizontal = Space.md),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(Space.sm),
        ) {
            Column(Modifier.weight(1f).padding(vertical = Space.xs)) {
                Hint(label)
                Text(
                    options.firstOrNull { it.second == selected }?.first.orEmpty(),
                    color = Palette.Foreground,
                    style = MaterialTheme.typography.bodyMedium,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
            Icon(painterResource(R.drawable.ic_chevron_down), null, Modifier.size(20.dp), Palette.MutedForeground)
        }
        DropdownMenu(open, { open = false }, Modifier.heightIn(max = 320.dp), containerColor = Palette.Popover) {
            options.forEach { (name, value) ->
                DropdownMenuItem(
                    text = {
                        Text(
                            name,
                            color = if (value == selected) Palette.Primary else Palette.Foreground,
                            style = MaterialTheme.typography.bodyMedium,
                        )
                    },
                    onClick = {
                        open = false
                        onSelect(value)
                    },
                )
            }
        }
    }
}
