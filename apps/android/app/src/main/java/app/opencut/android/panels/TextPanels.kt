package app.opencut.android.panels

import androidx.annotation.DrawableRes
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.Spacer
import androidx.compose.material3.Icon
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.ui.unit.dp
import app.opencut.android.CaptionStyle
import app.opencut.android.Choice
import app.opencut.android.Editor
import app.opencut.android.Item
import app.opencut.android.ItemKind
import app.opencut.android.Panel
import app.opencut.android.R
import app.opencut.android.StyleChoice
import app.opencut.android.isShortScreen
import app.opencut.android.patch
import app.opencut.android.ui.ChipRow
import app.opencut.android.ui.Hint
import app.opencut.android.ui.IconAction
import app.opencut.android.ui.Palette
import app.opencut.android.ui.PanelFrame
import app.opencut.android.ui.PickGrid
import app.opencut.android.ui.Space
import app.opencut.android.ui.SwitchRow
import app.opencut.android.ui.ValueSlider
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlin.math.roundToInt

/** The panels here that work. Until one is listed, the toolbar has no button for it. */
val textPanelsReady: Set<Panel> = setOf(
    Panel.TextEdit, Panel.TextStyle, Panel.TextAnimation, Panel.TextTemplates,
    Panel.Shapes, Panel.CaptionsList, Panel.AutoCaptions,
)

/**
 * The words of the selected text, shape or caption, on the preview as they
 * are typed; with none selected, a new text at the playhead.
 */
@Composable
fun TextEditPanel(editor: Editor, onClose: () -> Unit) {
    val timeline = editor.timeline
    val item = timeline.selectedText ?: timeline.selectedCaption
    val words = remember { LiveWords(editor).also { if (item != null) it.follow(item) } }
    val fresh = remember { item == null }
    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) {
        editor.pause()
        focus.requestFocus()
    }
    LaunchedEffect(item?.id, item?.text) {
        if (item != null) words.follow(item)
        // Deselected, or undone.
        else if (words.item != null) onClose()
    }
    KeepInSight(editor, item)
    DisposableEffect(Unit) {
        onDispose {
            editor.endLive()
            removeIfBlank(editor, words)
        }
    }
    val shape = item?.shape != null
    val title = stringResource(if (fresh) R.string.text_new else R.string.text_edit)
    val field: @Composable (Modifier) -> Unit = { modifier ->
        OutlinedTextField(
            words.value,
            words::type,
            modifier.focusRequester(focus),
            placeholder = { Text(stringResource(if (shape) R.string.text_shape_words else R.string.text_placeholder)) },
            keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Sentences),
        )
    }
    if (isShortScreen()) {
        // The picture needs the title's line more.
        Row(
            Modifier.fillMaxSize().background(Palette.Card).padding(start = Space.lg, end = Space.xs, bottom = Space.xs)
                .semantics { paneTitle = title },
        ) {
            field(Modifier.weight(1f).fillMaxHeight())
            IconAction(R.drawable.ic_check, stringResource(R.string.shell_done), onClose, tint = Palette.Primary)
        }
        return
    }
    PanelFrame(title, onClose, scroll = false) {
        // As tall as there is room for: with the keyboard up that is about two lines.
        field(Modifier.fillMaxWidth().weight(1f))
    }
}

/** A text without words can't be seen or touched. Shapes do without, and captions keep their time. */
private fun removeIfBlank(editor: Editor, words: LiveWords) {
    val (kind, id) = words.item ?: return
    val timeline = editor.timeline
    val item = timeline.texts.firstOrNull { it.id == id } ?: return
    if (kind != ItemKind.Text || item.shape != null || item.text.isNotBlank()) return
    if (item.selected && timeline.selectionSize == 1) editor.delete()
}

// --- Style ----------------------------------------------------------------

private enum class StyleTab(val label: Int) {
    Text(R.string.text_tab_text),
    Font(R.string.text_tab_font),
    Voice(R.string.text_tab_voice),
    Outline(R.string.text_tab_outline),
    Shadow(R.string.text_tab_shadow),
    Box(R.string.text_tab_box),
    Spacing(R.string.text_tab_spacing),
    Place(R.string.text_tab_place),
}

/** Everything about how the selected texts and captions look, one or many at once. */
@Composable
fun TextStylePanel(editor: Editor, onClose: () -> Unit) {
    val items = editor.timeline.selectedItems.ifEmpty { return }
    val styling = Styling(editor, items)
    KeepInSight(editor, items.first())
    val tabs = StyleTab.entries.filter {
        when (it) {
            StyleTab.Voice -> styling.captions
            // A shape is a background of its own.
            StyleTab.Box -> items.any { item -> item.shape == null }
            else -> true
        }
    }
    var tab by remember { mutableStateOf(StyleTab.Text) }
    if (tab !in tabs) tab = StyleTab.Text
    val plain = remember { CaptionStyle() }
    val reset: (() -> Unit)? = when (tab) {
        StyleTab.Outline -> ({ styling.set("stroke_width" to plain.strokeWidth) })
        StyleTab.Spacing -> ({
            styling.set(
                "letter_spacing" to plain.letterSpacing, "line_spacing" to plain.lineSpacing, "wrap_width" to plain.wrapWidth,
            )
        })
        StyleTab.Place -> styling::resetPlace
        else -> null
    }
    val title = stringResource(R.string.text_style)
    PanelFrame(
        if (items.size == 1) title else stringResource(R.string.text_style_many, items.size),
        onClose,
        tabs = tabs.map { stringResource(it.label) },
        tab = tabs.indexOf(tab),
        onTab = { tab = tabs[it] },
        onReset = reset,
        scroll = tab != StyleTab.Font,
    ) {
        when (tab) {
            StyleTab.Text -> styling.LettersTab()
            StyleTab.Font -> styling.FontTab(Modifier.weight(1f))
            StyleTab.Voice -> styling.VoiceTab()
            StyleTab.Outline -> styling.OutlineTab()
            StyleTab.Shadow -> styling.ShadowTab()
            StyleTab.Box -> styling.BoxTab()
            StyleTab.Spacing -> styling.SpacingTab()
            StyleTab.Place -> styling.PlaceTab()
        }
    }
}

@Composable
private fun Styling.LettersTab() {
    StyleSlider(
        stringResource(R.string.text_size), "font_size", editor.catalog.limits.fontSize, CaptionStyle().fontSize,
        { "${it.roundToInt()}" },
    ) { it.fontSize }
    Row(horizontalArrangement = Arrangement.spacedBy(2.dp)) {
        IconToggle(R.drawable.ic_bold, stringResource(R.string.text_bold), shared { it.bold } == true) { set("bold" to it) }
        IconToggle(R.drawable.ic_italic, stringResource(R.string.text_italic), shared { it.italic } == true) { set("italic" to it) }
        IconToggle(R.drawable.ic_case_upper, stringResource(R.string.text_uppercase), shared { it.uppercase } == true) {
            set("uppercase" to it)
        }
        Spacer(Modifier.width(Space.md))
        val align = shared { it.align }
        listOf(
            Triple("Left", R.drawable.ic_align_left, R.string.text_align_left),
            Triple("Center", R.drawable.ic_align_center, R.string.text_align_center),
            Triple("Right", R.drawable.ic_align_right, R.string.text_align_right),
        ).forEach { (side, icon, name) ->
            IconToggle(icon, stringResource(name), align == side) { set("align" to side) }
        }
    }
    StyleColor(stringResource(R.string.text_color), "color") { it.color }
}

/** Every font of the phone, written in itself. */
@Composable
private fun Styling.FontTab(modifier: Modifier) {
    val fonts = editor.catalog.fonts
    val family = shared { it.fontFamily }
    PickGrid(
        fonts,
        fonts.firstOrNull { it.value == family },
        { set("font_family" to it.value) },
        { it.label },
        modifier,
        cellWidth = 96.dp,
        pictureRatio = 2f,
    ) { font ->
        TextCard(editor, remember(font) { patch("text" to "Aa", "style" to patch("font_family" to font.value, "background" to false)) })
    }
}

/** What happens to the word being said. */
@Composable
private fun Styling.VoiceTab() {
    val kinds = editor.catalog.highlights
    val now = shared { it.highlight }
    val color = shared { it.highlightColor } ?: CaptionStyle().highlightColor
    // The cards wait until the finger rests on a colour.
    var drawn by remember { mutableIntStateOf(color) }
    LaunchedEffect(color) {
        delay(250)
        drawn = color
    }
    val sample = stringResource(R.string.text_sample_two)
    CardRow(kinds, kinds.firstOrNull { it.value == now }, { set("highlight" to it.value) }, Choice::label) { kind ->
        val request = remember(kind, drawn, sample) {
            val style = patch("highlight" to kind.value, "highlight_color" to drawn, "background" to false, "bold" to true)
            patch("text" to sample, "style" to style)
        }
        TextCard(editor, request)
    }
    // The others show words without colouring them.
    if (now !in setOf("None", "Reveal", "OneWord")) {
        StyleColor(stringResource(R.string.text_voice_color), "highlight_color") { it.highlightColor }
    }
}

@Composable
private fun Styling.OutlineTab() {
    StyleSlider(
        stringResource(R.string.text_thickness), "stroke_width", editor.catalog.limits.strokeWidth, 0.0, ::hundredths,
    ) { it.strokeWidth }
    if (shared { it.strokeWidth } != 0.0) StyleColor(stringResource(R.string.text_color), "stroke_color") { it.strokeColor }
}

@Composable
internal fun Styling.ShadowTab() {
    val on = shared { it.shadow }
    SwitchRow(stringResource(R.string.text_tab_shadow), on == true, { set("shadow" to it) })
    if (on == false) return
    val plain = remember { CaptionStyle() }
    StyleColor(stringResource(R.string.text_color), "shadow_color") { it.shadowColor }
    StyleSlider(stringResource(R.string.text_opacity), "shadow_opacity", 0.0..1.0, plain.shadowOpacity) { it.shadowOpacity }
    StyleSlider(stringResource(R.string.text_distance), "shadow_distance", 0.0..1.0, plain.shadowDistance, ::hundredths) {
        it.shadowDistance
    }
    StyleSlider(
        stringResource(R.string.text_direction), "shadow_angle", -180.0..180.0, plain.shadowAngle, ::degrees, highest = 179.9,
    ) { it.shadowAngle }
    StyleSlider(stringResource(R.string.text_softness), "shadow_blur", 0.0..1.0, plain.shadowBlur, ::hundredths) { it.shadowBlur }
}

@Composable
private fun Styling.BoxTab() {
    val on = shared { it.background }
    SwitchRow(stringResource(R.string.text_box), on == true, { set("background" to it) })
    if (on == false) return
    val plain = remember { CaptionStyle() }
    StyleColor(stringResource(R.string.text_color), "background_color") { it.backgroundColor }
    StyleSlider(stringResource(R.string.text_opacity), "background_opacity", 0.0..1.0, plain.backgroundOpacity) {
        it.backgroundOpacity
    }
    StyleSlider(stringResource(R.string.text_rounding), "background_rounding", 0.0..1.0, 0.0) { it.backgroundRounding }
    StyleSlider(
        stringResource(R.string.text_padding), "background_padding", editor.catalog.limits.backgroundPadding, 0.0, ::hundredths,
    ) { it.backgroundPadding }
}

@Composable
private fun Styling.SpacingTab() {
    val limits = editor.catalog.limits
    StyleSlider(stringResource(R.string.text_letters), "letter_spacing", limits.letterSpacing, 0.0, ::hundredths) { it.letterSpacing }
    StyleSlider(stringResource(R.string.text_lines), "line_spacing", limits.lineSpacing, 1.0, { "%.2f".format(it) }) { it.lineSpacing }
    StyleSlider(stringResource(R.string.text_line_width), "wrap_width", limits.wrapWidth, 1.0) { it.wrapWidth }
}

internal fun Styling.resetPlace() = set("scale" to 1.0, "rotation" to 0.0, "opacity" to 1.0)

/** Where it sits; what has a place of its own is also dragged on the preview. */
@Composable
internal fun Styling.PlaceTab() {
    if (captions) {
        ChipRow(
            editor.catalog.positions.map { it.label to it.value },
            shared { it.position },
            { set("position" to it) },
        )
    }
    items.singleOrNull()?.let { item ->
        val (x, y) = item.anchor ?: return@let
        AnchorSlider(stringResource(R.string.text_across), x) { editor.placeItem(item.kind, item.id, it, y, live = true) }
        AnchorSlider(stringResource(R.string.text_down), y) { editor.placeItem(item.kind, item.id, x, it, live = true) }
    }
    val limits = editor.catalog.limits.textScale
    StyleSlider(stringResource(R.string.text_scale), "scale", limits.start..minOf(3.0, limits.endInclusive), 1.0) { it.scale }
    StyleSlider(stringResource(R.string.text_rotation), "rotation", -180.0..180.0, 0.0, ::degrees, highest = 179.9) { it.rotation }
    StyleSlider(stringResource(R.string.text_opacity), "opacity", 0.0..1.0, 1.0) { it.opacity }
}

/** From the center, which it catches on. */
@Composable
private fun Styling.AnchorSlider(label: String, at: Double, onChange: (Double) -> Unit) = ValueSlider(
    label,
    (at - 0.5).toFloat(),
    { onChange(it + 0.5) },
    range = -0.5f..0.5f,
    default = 0f,
    onFinished = editor::endLive,
)

// --- Templates --------------------------------------------------------------

/**
 * Ready-made looks, drawn as they come out. They style what is selected;
 * with nothing selected, a look makes a new text and a template goes to
 * every caption.
 */
@Composable
fun TextTemplatesPanel(editor: Editor, onClose: () -> Unit) {
    val timeline = editor.timeline
    val chosen = timeline.selectedItems
    val captions = timeline.captions.filter { it.selected }
    val voice = captions.isNotEmpty() || (chosen.isEmpty() && timeline.captions.isNotEmpty())
    KeepInSight(editor, chosen.firstOrNull())
    var tab by remember { mutableIntStateOf(if (captions.isNotEmpty()) 1 else 0) }
    val shown = if (voice) tab else 0
    PanelFrame(
        stringResource(R.string.text_templates),
        onClose,
        tabs = if (voice) listOf(stringResource(R.string.text_looks), stringResource(R.string.text_follows_voice)) else emptyList(),
        tab = shown,
        onTab = { tab = it },
        scroll = false,
    ) {
        if (shown == 0) {
            val fresh = stringResource(R.string.text_new_words)
            if (chosen.isEmpty()) Hint(stringResource(R.string.text_looks_hint))
            LookGrid(editor, editor.catalog.textLooks, "look", stringResource(R.string.text_sample), chosen, Modifier.weight(1f)) {
                if (editor.timeline.selectedItems.isEmpty()) editor.addText(fresh, it) else editor.applyTextLook(it)
            }
        } else {
            if (captions.isEmpty()) Hint(stringResource(R.string.text_follows_hint))
            val changed = captions.ifEmpty { timeline.captions }
            LookGrid(
                editor, editor.catalog.captionTemplates, "template", stringResource(R.string.text_sample_two), changed,
                Modifier.weight(1f), editor::applyTemplate,
            )
        }
    }
}

@Composable
private fun LookGrid(
    editor: Editor,
    looks: List<StyleChoice>,
    kind: String,
    sample: String,
    items: List<Item>,
    modifier: Modifier,
    onPick: (String) -> Unit,
) {
    val now = looks.firstOrNull { look -> items.isNotEmpty() && items.all { it.style.looksLike(look.style) } }
    PickGrid(looks, now, { onPick(it.value) }, { it.label }, modifier, cellWidth = 96.dp, pictureRatio = 2f) { look ->
        TextCard(editor, remember(look, sample) { patch("text" to sample, kind to look.value) })
    }
}

/** Looks leave size, place and movement as they are, so those don't count. */
private fun CaptionStyle.looksLike(ready: CaptionStyle) = this == ready.copy(
    fontSize = fontSize, position = position, wrapWidth = wrapWidth,
    opacity = opacity, rotation = rotation, scale = scale, animation = animation,
)

// --- Animation ----------------------------------------------------------------

@DrawableRes
private fun motionIcon(kind: String): Int = when (kind) {
    "None" -> R.drawable.ic_x
    "Fade" -> R.drawable.ic_blend
    "Typewriter" -> R.drawable.ic_keyboard
    "SlideUp" -> R.drawable.ic_arrow_up
    "SlideDown" -> R.drawable.ic_arrow_down
    "SlideLeft" -> R.drawable.ic_arrow_left
    "SlideRight" -> R.drawable.ic_arrow_right
    "Zoom" -> R.drawable.ic_zoom_in
    "Blur" -> R.drawable.ic_droplet
    "WordByWord" -> R.drawable.ic_type
    "Pulse" -> R.drawable.ic_circle_dot
    "Wave" -> R.drawable.ic_audio_waveform
    "Shake" -> R.drawable.ic_vibrate
    else -> R.drawable.ic_sparkles
}

/** How the selected texts, shapes and captions come in, go out and move meanwhile. A pick plays it. */
@Composable
fun TextAnimationPanel(editor: Editor, onClose: () -> Unit) {
    val items = editor.timeline.selectedItems.ifEmpty { return }
    val styling = Styling(editor, items)
    KeepInSight(editor, items.first())
    var tab by remember { mutableIntStateOf(0) }
    var plays by remember { mutableIntStateOf(0) }
    PlayAnimation(editor, tab, plays)

    // A shape without words has no letters to bring in one by one.
    val wordless = items.all { it.shape != null && it.text.isBlank() }
    val catalog = editor.catalog
    val kinds = (if (tab == 2) catalog.textLoops else catalog.textMotions)
        .filter { !wordless || it.value !in setOf("Typewriter", "WordByWord", "Wave") }
    val part = listOf("enter", "exit", "repeat")[tab]
    val now = styling.shared { style -> style.animation.run { listOf(enter, exit, repeat)[tab] } }
    val length = { style: CaptionStyle -> style.animation.run { listOf(enterLength, exitLength, repeatLength)[tab] } }
    PanelFrame(
        stringResource(R.string.text_animation),
        onClose,
        tabs = listOf(R.string.text_in, R.string.text_out, R.string.text_loop).map { stringResource(it) },
        tab = tab,
        onTab = { tab = it },
        scroll = false,
    ) {
        if (now != "None") {
            val shared = styling.shared(length)
            ValueSlider(
                stringResource(if (tab == 2) R.string.text_round else R.string.text_duration),
                (shared ?: length(items.first().style)).toFloat(),
                { styling.set("animation" to patch("${part}_length" to it), live = true) },
                range = catalog.limits.textMotion.run { start.toFloat()..endInclusive.toFloat() },
                default = length(CaptionStyle()).toFloat(),
                format = ::seconds,
                onFinished = {
                    editor.endLive()
                    plays++
                },
            )
        }
        PickGrid(
            kinds,
            kinds.firstOrNull { it.value == now },
            {
                styling.set("animation" to patch(part to it.value))
                if (it.value != "None") plays++
            },
            { it.label },
            Modifier.weight(1f),
            pictureRatio = 1.4f,
        ) { Icon(painterResource(motionIcon(it.value)), null, Modifier.size(24.dp), tint = Palette.Foreground) }
    }
}

/** Plays the stretch where the animation of [part] (0 in, 1 out, 2 loop) happens, each time [plays] goes up. */
@Composable
private fun PlayAnimation(editor: Editor, part: Int, plays: Int) {
    LaunchedEffect(plays) {
        if (plays == 0) return@LaunchedEffect
        val item = editor.timeline.selectedItems.firstOrNull() ?: return@LaunchedEffect
        val motion = item.style.animation
        val (from, to) = when (part) {
            0 -> item.start to item.start + motion.enterLength + 0.3
            1 -> item.end - motion.exitLength - 0.3 to item.end - 0.05
            else -> item.start + motion.enterLength to item.start + motion.enterLength + motion.repeatLength * 2
        }
        // An item may be shorter than its own animations.
        val end = minOf(to, item.end - 0.05)
        val start = from.coerceAtMost(end - 0.05).coerceAtLeast(item.start)
        editor.pause()
        editor.seek(start)
        editor.play()
        try {
            snapshotFlow { !editor.playing || editor.playhead >= end }.first { it }
            if (!editor.playing) return@LaunchedEffect
            editor.pause()
            // Gone by now: back to where it can be seen.
            if (part == 1) editor.seek(start)
        } finally {
            // Another pick, or the panel closed.
            editor.pause()
        }
    }
}
