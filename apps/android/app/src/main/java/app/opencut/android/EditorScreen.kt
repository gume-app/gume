package app.opencut.android

import androidx.activity.compose.BackHandler
import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import app.opencut.android.panels.*
import app.opencut.android.timeline.ScrubBar
import app.opencut.android.ui.ConfirmDialog
import app.opencut.android.ui.FitText
import app.opencut.android.ui.FrameShape
import app.opencut.android.ui.IconAction
import app.opencut.android.ui.MessageBar
import app.opencut.android.ui.Palette
import app.opencut.android.ui.Radius
import app.opencut.android.ui.Space
import app.opencut.android.ui.ToolButton
import app.opencut.android.ui.ToolStrip
import app.opencut.android.ui.percent
import app.opencut.android.ui.ratioName
import java.io.File

/** The panels that work. Tools of the others stay out of the toolbar. */
private val ready: Set<Panel> = textPanelsReady + lookPanelsReady + soundPanelsReady + exportPanelsReady + mediaPanelsReady

/** What there is to say before the project closes. */
private enum class Leaving { Importing, Captions, Model, CutoutModel, NotSaved }

/**
 * The editor: preview on top, transport, timeline, and at the bottom the
 * tools for whatever is selected, or the panel of the tool in use.
 * [onSaved] tells which file the project is in, once it has one.
 */
@Composable
fun EditorScreen(project: File?, onSaved: (File) -> Unit, onClose: () -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val editor = remember { Editor(context, scope).also { if (project != null) it.open(project) } }
    val ui = remember { EditorUi() }
    DisposableEffect(Unit) { onDispose { editor.close() } }

    fun save(): Boolean = editor.save().also { editor.file?.let(onSaved) }
    // It also saves by itself.
    LaunchedEffect(editor.file) { editor.file?.let(onSaved) }
    // Leaving the app may be the last thing that happens to it.
    LifecycleEventEffect(Lifecycle.Event.ON_STOP) {
        // Saves again once the take is in.
        if (editor.voiceOver != null) editor.stopVoiceOver()
        editor.pause()
        save()
    }

    PlaybackClock(editor)
    ClosePanelWithoutSelection(editor, ui)
    OfferFit(editor, ui)

    val pickers = rememberPickers(editor, ui)
    val pick = { target: ImportTarget -> pickers.pictures(target.key) }
    // Nothing yet: ask for the first video right away, once.
    var asked by rememberSaveable { mutableStateOf(project != null) }
    LaunchedEffect(Unit) {
        if (!asked) pick(ImportTarget.Main)
        asked = true
    }

    var leaving by remember { mutableStateOf<Leaving?>(null) }
    fun leave() {
        if (save()) onClose() else leaving = Leaving.NotSaved
    }
    fun close() {
        // Closing would throw the take away: this ends it, and a second tap closes.
        if (editor.voiceOver != null) return editor.stopVoiceOver()
        if (editor.placingVoice) return
        leaving = when {
            editor.importing -> Leaving.Importing
            editor.jobs.captions?.done == false -> Leaving.Captions
            editor.jobs.model?.done == false -> Leaving.Model
            editor.jobs.cutoutModel?.done == false -> Leaving.CutoutModel
            else -> return leave()
        }
    }
    leaving?.let { why -> LeaveDialog(why, onDismiss = { leaving = null }, onLeave = ::leave, onDrop = onClose) }
    BackHandler {
        when {
            ui.fullScreen -> ui.fullScreen = false
            ui.panel != null -> ui.done()
            editor.timeline.selectionSize > 0 -> editor.selectNone()
            ui.group != null -> ui.group = null
            else -> close()
        }
    }

    CompositionLocalProvider(LocalEditorUi provides ui, LocalPickers provides pickers) {
        if (ui.fullScreen) {
            FullScreen(editor) { ui.fullScreen = false }
            return@CompositionLocalProvider
        }
        val bars = WindowInsets.safeDrawing
        Column(
            Modifier
                .fillMaxSize()
                .background(Palette.Gutter)
                .windowInsetsPadding(bars.only(WindowInsetsSides.Top + WindowInsetsSides.Horizontal)),
        ) {
            // A short screen has no room for it above a tall frame and the keyboard.
            AnimatedVisibility(!(isShortScreen() && isTyping() && editor.timeline.ratio < 1)) { TopBar(editor, ui, ::close) }
            BoxWithConstraints(
                Modifier
                    .weight(1f)
                    // The toolbar's colour goes on under the system's bar.
                    .background(Palette.Card)
                    // The keyboard too: a text being typed stays in sight.
                    .windowInsetsPadding(bars.only(WindowInsetsSides.Bottom)),
            ) {
                Body(editor, ui, maxWidth, maxHeight, pick)
            }
        }
    }
}

/** Asks before closing ends work under way, or loses what couldn't be saved. */
@Composable
private fun LeaveDialog(why: Leaving, onDismiss: () -> Unit, onLeave: () -> Unit, onDrop: () -> Unit) {
    val drop = stringResource(R.string.shell_close_unsaved)
    if (why == Leaving.NotSaved) {
        ConfirmDialog(
            stringResource(R.string.shell_not_saved), stringResource(R.string.shell_not_saved_text),
            stringResource(R.string.shell_try_again), onLeave, onDismiss, other = drop to onDrop,
        )
        return
    }
    val text = when (why) {
        Leaving.Importing -> R.string.shell_close_importing
        Leaving.Captions -> R.string.shell_close_captions
        Leaving.CutoutModel -> R.string.shell_close_cutout_model
        else -> R.string.shell_close_model
    }
    ConfirmDialog(
        stringResource(R.string.shell_close_title), stringResource(text), stringResource(R.string.shell_close_now),
        onLeave, onDismiss, destructive = true,
    )
}

/** Moves the playhead with the screen while playing. */
@Composable
private fun PlaybackClock(editor: Editor) {
    // Watching takes no touches.
    if (editor.playing) KeepScreenOn()
    LaunchedEffect(editor.playing) {
        var last = withFrameNanos { it }
        while (editor.playing) {
            val now = withFrameNanos { it }
            editor.advance((now - last) / 1e9)
            last = now
        }
    }
}

/** A panel for a clip has nothing to say once the clip is gone. */
@Composable
private fun ClosePanelWithoutSelection(editor: Editor, ui: EditorUi) {
    val timeline = editor.timeline
    val met = when (ui.panel?.need) {
        Need.Clip -> timeline.selectedClip != null
        Need.Item -> timeline.selectedItems.isNotEmpty()
        else -> ui.panel != Panel.Fit || ui.stillFits(timeline)
    }
    LaunchedEffect(met) { if (!met) ui.closePanel() }
}

@Composable
private fun Body(editor: Editor, ui: EditorUi, width: Dp, height: Dp, pick: (ImportTarget) -> Unit) {
    val panel = ui.panel
    // In the toolbar's place and hardly higher, it takes nothing from the timeline.
    val large = panel.takeIf { it != Panel.Fit }
    // Touching these would part the voice from the picture.
    val recording by remember(editor) { derivedStateOf { editor.voiceOver != null } }
    val timeline = editor.timeline
    val touched = ui.touched
    val need = stillWhile(touched, remember(timeline, editor.catalog) { timeline.need(editor.catalog) })
    val offMain = stillWhile(touched, timeline.hasSelectionOffMain)
    // The first picture may arrive under a finger, and bring its shape.
    val ratio = stillWhile(touched, timeline.ratio)
    val typing = isTyping()
    val split = split(width, height, ratio, need, large, offMain, typing, isShortScreen())
    SplitLayout(
        split,
        state = listOf(ratio, need.all, panel, offMain, typing),
        modifier = Modifier.fillMaxSize().watchTouch { ui.touched = it },
        preview = {
            Box(Modifier.fillMaxSize().background(Palette.Gutter)) {
                PreviewArea(editor, Modifier.fillMaxSize().clipToBounds())
                if (recording) HandsOff(0f)
                Notices(editor, ui)
            }
        },
        middle = {
            Column {
                if (split.showsTransport) Transport(editor, ui)
                if (split.showsScrubBar) ScrubBar(editor)
            }
        },
        timeline = {
            Box(Modifier.fillMaxSize().background(Palette.Background).clipToBounds()) {
                TimelineView(
                    editor,
                    compact = large != null,
                    onAdd = { ui.openImport(ImportTarget.Main) },
                    onCut = { clip -> ui.openTransitions(clip.id) },
                )
                if (recording) HandsOff(0.5f)
            }
        },
        bottom = {
            Box(Modifier.fillMaxWidth().background(Palette.Card)) {
                if (panel == null) Toolbar(editor, ui, pick) else PanelHost(panel, editor, ui::done)
            }
        },
    )
}

/** What is under way, and what there is to say, over the preview. */
@Composable
private fun BoxScope.Notices(editor: Editor, ui: EditorUi) {
    Column(Modifier.align(Alignment.TopCenter), horizontalAlignment = Alignment.CenterHorizontally) {
        if (editor.importing) Working(stringResource(R.string.shell_importing), editor.importProgress, editor::cancelImport)
        val captions = editor.jobs.captions
        if (captions?.done == false && ui.panel != Panel.AutoCaptions) {
            // Nobody knows how long the other stages take.
            val progress = captions.progress.takeIf { captions.stage == "downloading" || captions.stage == "listening" }
            Working(stringResource(R.string.shell_captioning), progress, { editor.cancel("captions") }) { ui.open(Panel.AutoCaptions) }
        }
        val fine = editor.jobs.cutoutModel
        // Whether the panel would have something to say about what is selected.
        val timeline = editor.timeline
        val fits = timeline.selectedClips.any { isPicture(timeline, it) && !timeline.isLocked(it) }
        val shown = when (ui.panel) {
            Panel.Cutout -> fits
            Panel.Export -> editor.exported == null
            else -> false
        }
        if (fine?.done == false && !shown) {
            val open = { ui.open(Panel.Cutout) }.takeIf { fits }
            Working(stringResource(R.string.look_cutout_downloading), fine.progress, { editor.cancel("cutout_model") }, open)
        }
        MessageBar(editor.message, { editor.message = null })
    }
}

/** Clips just added that have another shape than the frame: asks how they should sit in it, once. */
@Composable
private fun OfferFit(editor: Editor, ui: EditorUi) {
    var offered by remember { mutableStateOf(emptyList<Long>()) }
    val added = editor.added
    // Nor does it take the place of the tools under a finger.
    val free = ui.panel == null && !ui.touched
    LaunchedEffect(added, free) {
        if (!free || added === offered) return@LaunchedEffect
        offered = added
        val clips = editor.timeline.misfits.map { it.id }.filter { it in added }
        if (clips.isEmpty()) return@LaunchedEffect
        ui.openFit(clips, editor.timeline)
        // What was added last is selected, and may be one that fits: it isn't what this is about.
        if (editor.timeline.selection.any { it !in clips }) editor.selectNone()
    }
}

/** Lies over something and takes its touches, dimming it by [dim]. */
@Composable
private fun BoxScope.HandsOff(dim: Float) = Box(
    Modifier.matchParentSize().background(Palette.Background.copy(alpha = dim)).pointerInput(Unit) {
        awaitPointerEventScope { while (true) awaitPointerEvent().changes.forEach { it.consume() } }
    },
)

/** Something that takes a while and goes on by itself. */
@Composable
private fun Working(name: String, progress: Float?, onCancel: () -> Unit, onOpen: (() -> Unit)? = null) {
    Row(
        Modifier
            .padding(Space.sm)
            .clip(Radius.md)
            .background(Palette.Popover)
            .then(if (onOpen == null) Modifier else Modifier.clickable(onClick = onOpen))
            .padding(start = Space.lg),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Space.sm),
    ) {
        if (progress == null) CircularProgressIndicator(Modifier.size(18.dp), strokeWidth = 2.dp)
        else CircularProgressIndicator({ progress }, Modifier.size(18.dp), strokeWidth = 2.dp)
        Text(
            if (progress == null) name else "$name ${percent(progress)}",
            color = Palette.Foreground,
            style = MaterialTheme.typography.bodyMedium,
        )
        IconAction(R.drawable.ic_x, stringResource(R.string.shell_cancel), onCancel, tint = Palette.MutedForeground)
    }
}

// --- Bars -----------------------------------------------------------------

@Composable
private fun TopBar(editor: Editor, ui: EditorUi, onClose: () -> Unit) {
    val timeline = editor.timeline
    Row(
        Modifier.fillMaxWidth().padding(horizontal = Space.xs),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        IconAction(R.drawable.ic_x, stringResource(R.string.shell_close), onClose)
        IconAction(R.drawable.ic_undo_2, stringResource(R.string.shell_undo), editor::undo, enabled = timeline.canUndo)
        IconAction(R.drawable.ic_redo_2, stringResource(R.string.shell_redo), editor::redo, enabled = timeline.canRedo)
        val name = ratioName(timeline.ratio)
        val told = "${stringResource(R.string.shell_format)}, $name"
        // With large letters on a narrow phone, this is what gets shorter.
        Box(Modifier.weight(1f), contentAlignment = Alignment.CenterEnd) {
            TextButton(
                { ui.open(Panel.Format) },
                Modifier.heightIn(min = Space.touch).semantics { contentDescription = told },
                contentPadding = PaddingValues(horizontal = Space.sm),
            ) {
                FrameShape(timeline.ratio, 20.dp, Palette.Foreground)
                FitText(name, Palette.Foreground, MaterialTheme.typography.labelLarge, Modifier.padding(start = Space.sm).clearAndSetSemantics {})
            }
        }
        ExportButton(ui.export.summary(editor), enabled = timeline.duration > 0) { ui.open(Panel.Export) }
    }
}

/** "1080p", or the format when that says more. */
private fun ExportOptions.summary(editor: Editor): String {
    val timeline = editor.timeline
    val catalog = editor.catalog
    return when {
        format != "Mp4" && format != "Hevc" -> format.uppercase()
        resolution == "Source" -> "${minOf(timeline.width, timeline.height)}p"
        else -> catalog.resolutions.firstOrNull { it.value == resolution }?.label ?: "${resolution.removePrefix("P")}p"
    }
}

/** Export, over what will come out of it. */
@Composable
private fun ExportButton(summary: String, enabled: Boolean, onClick: () -> Unit) {
    Button(
        onClick,
        Modifier.padding(Space.xs).heightIn(min = Space.touch),
        enabled,
        shape = Radius.md,
        colors = ButtonDefaults.buttonColors(containerColor = Palette.Primary, contentColor = Palette.OnPrimary),
        contentPadding = PaddingValues(horizontal = Space.lg, vertical = Space.xs),
    ) {
        Column(horizontalAlignment = Alignment.CenterHorizontally) {
            Text(stringResource(R.string.shell_export), style = MaterialTheme.typography.titleSmall, maxLines = 1)
            Text(summary, style = MaterialTheme.typography.labelSmall, maxLines = 1)
        }
    }
}

@Composable
private fun Transport(editor: Editor, ui: EditorUi) {
    Row(
        Modifier.fillMaxWidth().background(Palette.Gutter).padding(horizontal = Space.xs),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        // Equal sides keep Play in the middle.
        Text(
            "${formatTime(editor.playhead)} / ${formatTime(editor.timeline.duration)}",
            Modifier.weight(1f).padding(start = Space.sm),
            color = Palette.MutedForeground,
            style = MaterialTheme.typography.labelSmall,
            maxLines = 1,
        )
        PlayButton(editor)
        Row(Modifier.weight(1f), verticalAlignment = Alignment.CenterVertically) {
            Spacer(Modifier.weight(1f))
            KeyframeButton(editor)
            if (editor.timeline.covered != null) CoveredToggle(ui)
            IconAction(
                R.drawable.ic_maximize, stringResource(R.string.shell_full_screen), { ui.fullScreen = true },
                enabled = editor.timeline.duration > 0,
            )
        }
    }
}

/** Not over the picture: beside a 2:3 frame, or on a very tall phone, there is no room for it. */
@Composable
private fun CoveredToggle(ui: EditorUi) {
    val told = stringResource(if (ui.showsCovered) R.string.timeline_on else R.string.timeline_off)
    IconAction(
        R.drawable.ic_frame, stringResource(R.string.shell_covered), { ui.showsCovered = !ui.showsCovered },
        Modifier.semantics { stateDescription = told },
        tint = if (ui.showsCovered) Palette.Primary else Palette.MutedForeground,
    )
}

// --- Tools ----------------------------------------------------------------

/** A tool: what it shows, whether it is on, and what it does. */
private class Tool(
    @DrawableRes val icon: Int,
    @StringRes val label: Int,
    val on: Boolean = false,
    val action: () -> Unit,
)

/** The tool that opens [panel], or nothing while that panel does not work yet. */
private fun EditorUi.tool(panel: Panel, @DrawableRes icon: Int, @StringRes label: Int): Tool? =
    if (panel in ready) Tool(icon, label) { open(panel) } else null

@Composable
private fun Toolbar(editor: Editor, ui: EditorUi, pick: (ImportTarget) -> Unit) {
    val timeline = editor.timeline
    val clip = timeline.selectedClip
    val item = timeline.selectedText ?: timeline.selectedCaption
    val group = ui.group
    // Each set of tools starts scrolled to its first one.
    val set = Triple(clip != null, item != null, group)
    val tools = when {
        clip != null -> clipTools(editor, ui, clip)
        item != null -> itemTools(editor, ui, item)
        group != null -> ui.groupTools(group)
        else -> mainTools(editor, ui, pick)
    }
    Row(verticalAlignment = Alignment.CenterVertically) {
        // Always in reach, however far the tools are scrolled.
        if (clip != null || item != null || group != null) {
            IconAction(R.drawable.ic_chevron_left, stringResource(R.string.shell_back), {
                if (clip != null || item != null) editor.selectNone() else ui.group = null
            })
        }
        key(set) {
            ToolStrip(Modifier.weight(1f), remember { ui.toolScroll(set) }) {
                tools.forEach { ToolButton(it.icon, stringResource(it.label), it.action, active = it.on) }
            }
        }
    }
}

private fun EditorUi.groupTools(group: ToolGroup): List<Tool> = when (group) {
    ToolGroup.Audio -> listOfNotNull(
        tool(Panel.Music, R.drawable.ic_music, R.string.shell_music),
        tool(Panel.VoiceOver, R.drawable.ic_mic, R.string.shell_voice_over),
    )
    ToolGroup.Text -> listOfNotNull(
        tool(Panel.TextEdit, R.drawable.ic_type, R.string.shell_add_text),
        tool(Panel.TextTemplates, R.drawable.ic_swatch_book, R.string.shell_templates),
        tool(Panel.Shapes, R.drawable.ic_shapes, R.string.shell_shapes),
    )
    ToolGroup.Captions -> listOfNotNull(
        tool(Panel.AutoCaptions, R.drawable.ic_sparkles, R.string.shell_auto_captions),
        tool(Panel.CaptionsList, R.drawable.ic_list, R.string.shell_captions_list),
    )
}

private fun mainTools(editor: Editor, ui: EditorUi, pick: (ImportTarget) -> Unit): List<Tool> {
    /** A category with one tool that works goes straight to it. */
    fun category(group: ToolGroup, icon: Int, label: Int): Tool? {
        val tools = ui.groupTools(group)
        return when (tools.size) {
            0 -> null
            1 -> Tool(icon, label, action = tools[0].action)
            else -> Tool(icon, label) { ui.group = group }
        }
    }

    /** The looks belong to a clip: the one at the playhead, when none is selected. */
    fun onClipHere(tool: Tool?): Tool? {
        val here = editor.clipAtPlayhead() ?: return null
        return tool?.let {
            Tool(it.icon, it.label) {
                editor.selectClip(here.id)
                it.action()
            }
        }
    }
    return listOfNotNull(
        onClipHere(Tool(R.drawable.ic_scissors, R.string.shell_edit) {}),
        // Near the start, to be in sight after a copy.
        editor.pasteTool(),
        ui.tool(Panel.Library, R.drawable.ic_folder, R.string.shell_media),
        category(ToolGroup.Audio, R.drawable.ic_music, R.string.shell_audio),
        category(ToolGroup.Text, R.drawable.ic_type, R.string.shell_text),
        category(ToolGroup.Captions, R.drawable.ic_captions, R.string.shell_captions),
        Tool(R.drawable.ic_layers, R.string.shell_overlay) { pick(ImportTarget.Overlay) },
        onClipHere(ui.tool(Panel.Effects, R.drawable.ic_wand_sparkles, R.string.shell_effects)),
        onClipHere(ui.tool(Panel.Filters, R.drawable.ic_aperture, R.string.shell_filters)),
        onClipHere(ui.tool(Panel.Adjust, R.drawable.ic_sliders_horizontal, R.string.shell_adjust)),
        ui.tool(Panel.Format, R.drawable.ic_proportions, R.string.shell_format),
        onClipHere(ui.tool(Panel.Background, R.drawable.ic_paint_bucket, R.string.shell_background)),
        editor.timeline.clipBeforeCut(editor.playhead)?.let { transitionTool(ui, it) },
        Tool(R.drawable.ic_split, R.string.shell_split_all, action = editor::splitAll).takeIf { editor.timeline.duration > 0 },
    )
}

private fun Editor.pasteTool() =
    Tool(R.drawable.ic_clipboard_paste, R.string.shell_paste, action = ::paste).takeIf { timeline.canPaste }

/** Into the clip after [before]. */
private fun transitionTool(ui: EditorUi, before: Clip) =
    Tool(R.drawable.ic_arrow_left_right, R.string.shell_transition, on = before.transition != null) { ui.openTransitions(before.id) }

private fun Editor.clipAtPlayhead(): Clip? =
    timeline.clipAt(playhead)
        // At the very end, the last one.
        ?: timeline.main.lastOrNull()?.takeIf { playhead >= it.end - 1e-3 }

private fun clipTools(editor: Editor, ui: EditorUi, clip: Clip): List<Tool> {
    val timeline = editor.timeline
    val lane = timeline.laneOf(clip)
    val onMain = lane == null
    // Tools for the picture stay away from sounds, and the other way around.
    fun picture(tool: Tool?) = tool.takeIf { clip.hasVideo && lane?.kind != "audio" }
    fun sound(tool: Tool?) = tool.takeIf { clip.hasAudio }
    val several = timeline.selection.size > 1
    // A photo or freeze frame has no speed or direction.
    fun moving(tool: Tool?) = tool.takeIf { !clip.held }
    val misfits = timeline.misfits.map { it.id }
    return listOfNotNull(
        Tool(R.drawable.ic_expand, R.string.shell_fit) { ui.openFit(misfits.filter { it in timeline.selection }, timeline) }
            .takeIf { clip.id in misfits && !timeline.isLocked(clip) },
        Tool(R.drawable.ic_square_split_horizontal, R.string.shell_split, action = editor::split),
        Tool(R.drawable.ic_trash_2, R.string.shell_delete, action = editor::delete),
        // In sight on the narrowest screens too.
        picture(ui.tool(Panel.Cutout, R.drawable.ic_eraser, R.string.shell_cutout)),
        Tool(R.drawable.ic_arrow_left_to_line, R.string.shell_trim_start) { editor.trimToPlayhead(Edge.Start) },
        Tool(R.drawable.ic_arrow_right_to_line, R.string.shell_trim_end) { editor.trimToPlayhead(Edge.End) },
        moving(ui.tool(Panel.Speed, R.drawable.ic_gauge, R.string.shell_speed)),
        sound(ui.tool(Panel.Volume, R.drawable.ic_volume_2, R.string.shell_volume)),
        picture(ui.tool(Panel.Animations, R.drawable.ic_zap, R.string.shell_animations)),
        transitionTool(ui, clip).takeIf { onMain && clip.id != timeline.main.last().id },
        picture(ui.tool(Panel.Transform, R.drawable.ic_crop, R.string.shell_transform)),
        picture(ui.tool(Panel.Filters, R.drawable.ic_aperture, R.string.shell_filters)),
        picture(ui.tool(Panel.Adjust, R.drawable.ic_sliders_horizontal, R.string.shell_adjust)),
        picture(ui.tool(Panel.Effects, R.drawable.ic_wand_sparkles, R.string.shell_effects)),
        picture(ui.tool(Panel.Blend, R.drawable.ic_blend, R.string.shell_blend)),
        picture(ui.tool(Panel.Mask, R.drawable.ic_square_dashed, R.string.shell_mask)),
        picture(ui.tool(Panel.ChromaKey, R.drawable.ic_pipette, R.string.shell_chroma_key)),
        picture(ui.tool(Panel.Background, R.drawable.ic_paint_bucket, R.string.shell_background)).takeIf { onMain },
        ui.tool(Panel.Keyframes, R.drawable.ic_diamond, R.string.shell_keyframes),
        sound(ui.tool(Panel.SoundTools, R.drawable.ic_audio_lines, R.string.shell_sound_tools)),
        sound(ui.tool(Panel.Beats, R.drawable.ic_drum, R.string.shell_beats)),
        lane?.takeIf { it.kind == "audio" }?.let {
            Tool(R.drawable.ic_audio_waveform, R.string.shell_duck, on = it.duck) { editor.setDuck(it.id, !it.duck) }
        },
        Tool(R.drawable.ic_unlink, R.string.shell_detach_audio) { editor.detachAudio(clip.id) }.takeIf { clip.canDetachAudio },
        moving(picture(Tool(R.drawable.ic_rewind, R.string.shell_reverse, on = clip.reversed) { editor.setReversed(clip.id, !clip.reversed, several) })),
        moving(picture(Tool(R.drawable.ic_snowflake, R.string.shell_freeze) { editor.freeze() })).takeIf { onMain },
        picture(Tool(R.drawable.ic_layers, R.string.shell_overlay) { editor.liftToOverlay(clip.id) }).takeIf { onMain },
        ui.tool(Panel.Replace, R.drawable.ic_replace, R.string.shell_replace),
        Tool(R.drawable.ic_square_stack, R.string.shell_duplicate, action = editor::duplicate),
        Tool(R.drawable.ic_copy, R.string.shell_copy, action = editor::copy),
        editor.pasteTool(),
    )
}

private fun itemTools(editor: Editor, ui: EditorUi, item: Item): List<Tool> {
    val kind = if (editor.timeline.selectedText != null) ItemKind.Text else ItemKind.Caption
    val words = item.shape == null
    return listOfNotNull(
        ui.tool(Panel.TextEdit, R.drawable.ic_pencil, R.string.shell_edit_text).takeIf { words },
        ui.tool(Panel.Shapes, R.drawable.ic_shapes, R.string.shell_shapes).takeIf { !words },
        ui.tool(Panel.TextStyle, R.drawable.ic_palette, R.string.shell_style).takeIf { words },
        ui.tool(Panel.TextTemplates, R.drawable.ic_swatch_book, R.string.shell_templates).takeIf { words },
        ui.tool(Panel.TextAnimation, R.drawable.ic_zap, R.string.shell_animations),
        Tool(R.drawable.ic_square_split_horizontal, R.string.shell_split) { editor.splitItem(kind, item.id) },
        Tool(R.drawable.ic_arrow_left_to_line, R.string.shell_trim_start) { editor.trimToPlayhead(Edge.Start) },
        Tool(R.drawable.ic_arrow_right_to_line, R.string.shell_trim_end) { editor.trimToPlayhead(Edge.End) },
        Tool(R.drawable.ic_square_stack, R.string.shell_duplicate, action = editor::duplicate),
        Tool(R.drawable.ic_copy, R.string.shell_copy, action = editor::copy),
        editor.pasteTool(),
        Tool(R.drawable.ic_trash_2, R.string.shell_delete, action = editor::delete),
    )
}

@Composable
private fun PanelHost(panel: Panel, editor: Editor, onClose: () -> Unit) {
    when (panel) {
        Panel.Import -> ImportPanel(editor, onClose)
        Panel.Library -> LibraryPanel(editor, onClose)
        Panel.Replace -> ReplacePanel(editor, onClose)
        Panel.TextEdit -> TextEditPanel(editor, onClose)
        Panel.TextStyle -> TextStylePanel(editor, onClose)
        Panel.TextAnimation -> TextAnimationPanel(editor, onClose)
        Panel.TextTemplates -> TextTemplatesPanel(editor, onClose)
        Panel.Shapes -> ShapesPanel(editor, onClose)
        Panel.CaptionsList -> CaptionsListPanel(editor, onClose)
        Panel.AutoCaptions -> AutoCaptionsPanel(editor, onClose)
        Panel.Cutout -> CutoutPanel(editor, onClose)
        Panel.Filters -> FiltersPanel(editor, onClose)
        Panel.Adjust -> AdjustPanel(editor, onClose)
        Panel.Effects -> EffectsPanel(editor, onClose)
        Panel.Transform -> TransformPanel(editor, onClose)
        Panel.Mask -> MaskPanel(editor, onClose)
        Panel.ChromaKey -> ChromaKeyPanel(editor, onClose)
        Panel.Blend -> BlendPanel(editor, onClose)
        Panel.Background -> BackgroundPanel(editor, onClose)
        Panel.Animations -> AnimationsPanel(editor, onClose)
        Panel.Keyframes -> KeyframesPanel(editor, onClose)
        Panel.Speed -> SpeedPanel(editor, onClose)
        Panel.Transitions -> TransitionsPanel(editor, onClose)
        Panel.Volume -> VolumePanel(editor, onClose)
        Panel.SoundTools -> SoundToolsPanel(editor, onClose)
        Panel.Beats -> BeatsPanel(editor, onClose)
        Panel.VoiceOver -> VoiceOverPanel(editor, onClose)
        Panel.Music -> MusicPanel(editor, onClose)
        Panel.Export -> ExportPanel(editor, onClose)
        Panel.Format -> FormatPanel(editor, onClose)
        Panel.Fit -> FitPanel(editor, onClose)
    }
}
