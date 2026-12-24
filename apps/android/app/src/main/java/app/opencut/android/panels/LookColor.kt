package app.opencut.android.panels

import androidx.annotation.StringRes
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import app.opencut.android.Background
import app.opencut.android.ColorAdjust
import app.opencut.android.Editor
import app.opencut.android.Effect
import app.opencut.android.R
import app.opencut.android.patch
import app.opencut.android.ui.ChipRow
import app.opencut.android.ui.ColorPicker
import app.opencut.android.ui.EmptyState
import app.opencut.android.ui.Hint
import app.opencut.android.ui.IconAction
import app.opencut.android.ui.Palette
import app.opencut.android.ui.PickGrid
import app.opencut.android.ui.Radius
import app.opencut.android.ui.SecondaryButton
import app.opencut.android.ui.SectionLabel
import app.opencut.android.ui.SegmentedTabs
import app.opencut.android.ui.Space
import app.opencut.android.ui.ValueSlider

/** Stands for no choice in a list of them. */
internal const val NONE = ""

/** Every clip gets what this one has, and hears that it worked: nothing else shows it. */
@Composable
internal fun ApplyToAll(editor: Editor, @StringRes done: Int, modifier: Modifier = Modifier, apply: () -> Unit) {
    val message = stringResource(done)
    SecondaryButton(
        stringResource(R.string.look_apply_all),
        {
            apply()
            // Not over what went wrong.
            if (editor.message == null) editor.message = message
        },
        modifier,
        icon = R.drawable.ic_layers,
    )
}

// --- Filters ---------------------------------------------------------------

@Composable
fun FiltersPanel(editor: Editor, onClose: () -> Unit) = LookPanel(editor, R.string.look_filters, onClose, scroll = false) { chosen ->
    val filters = editor.catalog.filters
    val samples = rememberSamples(editor, "filters", remember(filters) { filters.map { it.value } }, chosen.clip.media)
    val filter = chosen.clip.look.filter
    SliderRow {
        ValueSlider(
            stringResource(R.string.look_strength),
            filter?.strength?.toFloat() ?: 1f,
            { value ->
                // Clips without a filter don't get one from this.
                chosen.look(live = true) { _, look -> look.filter?.let { patch("filter" to patch("strength" to value)) } }
            },
            Modifier.weight(1f),
            default = 1f,
            enabled = filter != null,
            onFinished = editor::endLive,
        )
        ApplyToAll(editor, R.string.look_colors_applied) { editor.colorsToAll(chosen.clip.id) }
    }
    PickGrid(
        listOf(NONE) + filters.map { it.value },
        chosen.shared { it.look.filter?.kind ?: NONE },
        { kind -> chosen.look { _, _ -> patch("filter" to if (kind == NONE) null else patch("kind" to kind)) } },
        { kind -> filters.firstOrNull { it.value == kind }?.label ?: stringResource(R.string.look_none) },
        Modifier.weight(1f),
    ) { kind -> Sample(samples[kind], if (kind == NONE) R.drawable.ic_x else R.drawable.ic_aperture) }
}

// --- Colours -----------------------------------------------------------------

private class ColorSetting(
    /** The engine's name for it. */
    val name: String,
    @StringRes val label: Int,
    /** -1, or 0 for what only adds. */
    val least: Float,
    val track: Brush? = null,
    val read: (ColorAdjust) -> Double,
)

private fun gradient(vararg colors: Long) = Brush.horizontalGradient(colors.map { Color(it) })

private val lightSettings = listOf(
    ColorSetting("brightness", R.string.look_brightness, -1f) { it.brightness },
    ColorSetting("contrast", R.string.look_contrast, -1f) { it.contrast },
    ColorSetting("highlights", R.string.look_highlights, -1f) { it.highlights },
    ColorSetting("shadows", R.string.look_shadows, -1f) { it.shadows },
    ColorSetting("fade", R.string.look_fade, 0f) { it.fade },
)

private val colorSettings = listOf(
    ColorSetting("saturation", R.string.look_saturation, -1f, gradient(0xFF808080, 0xFFB8705A, 0xFFFF5A1F)) { it.saturation },
    ColorSetting("temperature", R.string.look_temperature, -1f, gradient(0xFF3D8BFF, 0xFFB9B4B8, 0xFFFFA62B)) { it.temperature },
    ColorSetting("tint", R.string.look_tint, -1f, gradient(0xFF3FBF5F, 0xFFB9B4B8, 0xFFD84BC8)) { it.tint },
    ColorSetting("hue", R.string.look_hue, -1f) { it.hue },
)

private val edgeSettings = listOf(ColorSetting("vignette", R.string.look_vignette, 0f) { it.vignette })

@Composable
fun AdjustPanel(editor: Editor, onClose: () -> Unit) {
    val groups = listOf(
        R.string.look_light to lightSettings,
        R.string.look_color to colorSettings,
        R.string.look_edges to edgeSettings,
    )
    var tab by rememberSaveable { mutableIntStateOf(0) }
    val settings = groups[tab].second
    LookPanel(
        editor, R.string.look_adjust, onClose,
        tabs = groups.map { stringResource(it.first) },
        tab = tab,
        onTab = { tab = it },
        onReset = { chosen ->
            val zeros = settings.map { it.name to 0.0 }.toTypedArray()
            chosen.look { _, _ -> patch("color" to patch(*zeros)) }
        },
    ) { chosen ->
        settings.forEach { setting ->
            ValueSlider(
                stringResource(setting.label),
                setting.read(chosen.clip.look.color).toFloat(),
                { value -> chosen.look(live = true) { _, _ -> patch("color" to patch(setting.name to value)) } },
                range = setting.least..1f,
                default = 0f,
                format = ::signed,
                track = setting.track,
                onFinished = editor::endLive,
            )
        }
        ApplyToAll(editor, R.string.look_colors_applied, Modifier.fillMaxWidth()) { editor.colorsToAll(chosen.clip.id) }
        Hint(stringResource(R.string.look_apply_all_hint))
    }
}

// --- Effects -------------------------------------------------------------------

/** Changes the effects of every chosen clip: by kind, as each may have others. */
private fun Chosen.effects(live: Boolean = false, change: (List<Effect>) -> List<Effect>) = each(live) { clip ->
    val changed = change(clip.effects)
    if (changed != clip.effects) editor.setEffects(clip.id, changed, live = true)
}

@Composable
fun EffectsPanel(editor: Editor, onClose: () -> Unit) {
    var tab by rememberSaveable { mutableIntStateOf(0) }
    // The one the slider over the cards is for.
    var latest by rememberSaveable { mutableStateOf<String?>(null) }
    val count = editor.timeline.selectedClip?.effects?.size ?: 0
    LookPanel(
        editor, R.string.look_effects, onClose,
        tabs = listOf(stringResource(R.string.look_effects_all), stringResource(R.string.look_effects_on_clip, count)),
        tab = tab,
        onTab = { tab = it },
        scroll = tab == 1,
    ) { chosen ->
        if (tab == 1) {
            EffectList(chosen)
            return@LookPanel
        }
        val effects = editor.catalog.effects
        val samples = rememberSamples(editor, "effects", remember(effects) { effects.map { it.value } }, chosen.clip.media)
        val on = chosen.clip.effects
        val adjusted = on.firstOrNull { it.kind == latest } ?: on.lastOrNull()
        if (adjusted == null) {
            Hint(stringResource(R.string.look_effects_hint))
        } else {
            EffectStrength(chosen, adjusted, stringResource(R.string.look_effect_strength, labelOf(editor, adjusted)))
        }
        PickGrid(
            effects,
            null,
            { effect ->
                val adding = on.none { it.kind == effect.value }
                chosen.effects { now ->
                    when {
                        !adding -> now.filterNot { it.kind == effect.value }
                        now.any { it.kind == effect.value } -> now
                        else -> now + Effect(effect.value)
                    }
                }
                latest = effect.value.takeIf { adding }
            },
            { it.label },
            Modifier.weight(1f),
            isOn = { effect -> on.any { it.kind == effect.value } },
        ) { Sample(samples[it.value], R.drawable.ic_wand_sparkles) }
    }
}

private fun labelOf(editor: Editor, effect: Effect) =
    editor.catalog.effects.firstOrNull { it.value == effect.kind }?.label ?: effect.kind

@Composable
private fun EffectStrength(chosen: Chosen, effect: Effect, label: String) = ValueSlider(
    label,
    effect.intensity.toFloat(),
    { value ->
        chosen.effects(live = true) { now -> now.map { if (it.kind == effect.kind) it.copy(intensity = value.toDouble()) else it } }
    },
    default = 0.5f,
    onFinished = chosen.editor::endLive,
)

/** Those on the clip, in the order they are laid on. */
@Composable
private fun EffectList(chosen: Chosen) {
    val effects = chosen.clip.effects
    if (effects.isEmpty()) {
        EmptyState(R.drawable.ic_wand_sparkles, stringResource(R.string.look_effects_none), hint = stringResource(R.string.look_effects_hint))
        return
    }
    fun move(kind: String, by: Int) = chosen.effects { now ->
        val at = now.indexOfFirst { it.kind == kind }
        if (at < 0 || at + by !in now.indices) now else now.toMutableList().apply { add(at + by, removeAt(at)) }
    }
    effects.forEachIndexed { index, effect ->
        val name = labelOf(chosen.editor, effect)
        Column(Modifier.fillMaxWidth().clip(Radius.md).background(Palette.Secondary).padding(start = Space.md, end = Space.md, bottom = Space.xs)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(
                    "${index + 1}. $name",
                    Modifier.weight(1f),
                    color = Palette.Foreground,
                    style = MaterialTheme.typography.titleSmall,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                IconAction(R.drawable.ic_arrow_up, stringResource(R.string.look_effect_earlier, name), { move(effect.kind, -1) }, enabled = index > 0)
                IconAction(
                    R.drawable.ic_arrow_down, stringResource(R.string.look_effect_later, name), { move(effect.kind, 1) },
                    enabled = index < effects.lastIndex,
                )
                IconAction(R.drawable.ic_trash_2, stringResource(R.string.look_effect_remove, name), {
                    chosen.effects { now -> now.filterNot { it.kind == effect.kind } }
                })
            }
            EffectStrength(chosen, effect, stringResource(R.string.look_strength))
        }
    }
    if (effects.size > 1) Hint(stringResource(R.string.look_effects_order))
}

// --- Green screen, blend, background -----------------------------------------------

@Composable
fun ChromaKeyPanel(editor: Editor, onClose: () -> Unit) = LookPanel(editor, R.string.look_chroma_key, onClose) { chosen ->
    val colors = listOf(NONE to stringResource(R.string.look_off)) + editor.catalog.keyColors.map { it.value to it.label }
    val color = chosen.shared { it.look.key?.color ?: NONE }
    SegmentedTabs(colors.map { it.second }, colors.indexOfFirst { it.first == color }, { index ->
        chosen.look { _, _ -> patch("key" to colors[index].first.takeIf { it != NONE }?.let { patch("color" to it) }) }
    })
    chosen.clip.look.key?.let { key ->
        ValueSlider(
            stringResource(R.string.look_strength),
            key.strength.toFloat(),
            { value -> chosen.look(live = true) { _, look -> look.key?.let { patch("key" to patch("strength" to value)) } } },
            default = 0.5f,
            onFinished = editor::endLive,
        )
    }
    Hint(stringResource(R.string.look_chroma_key_hint))
}

/** Blend mode and opacity. */
@Composable
fun BlendPanel(editor: Editor, onClose: () -> Unit) = LookPanel(
    editor, R.string.look_blend, onClose,
    onReset = { chosen -> chosen.look { _, _ -> patch("opacity" to 1.0, "blend" to "Normal") } },
) { chosen ->
    SliderRow {
        ValueSlider(
            stringResource(R.string.look_opacity),
            chosen.lookNow().opacity.toFloat(),
            { value -> chosen.look(live = true) { _, _ -> patch("opacity" to value) } },
            Modifier.weight(1f),
            default = 1f,
            onFinished = editor::endLive,
        )
        KeyButton(chosen, "Opacity")
    }
    // The main track has nothing under it to mix with.
    if (chosen.all.any { !editor.timeline.isOnMain(it) }) {
        SectionLabel(stringResource(R.string.look_blend_mode))
        ChipRow(
            editor.catalog.blendModes.map { it.label to it.value },
            chosen.shared { it.look.blend },
            { mode -> chosen.look { _, _ -> patch("blend" to mode) } },
        )
    } else {
        Hint(stringResource(R.string.look_blend_hint))
    }
}

@Composable
fun BackgroundPanel(editor: Editor, onClose: () -> Unit) = LookPanel(
    editor, R.string.look_background, onClose,
    picks = { timeline, clip -> timeline.isOnMain(clip) && clip.hasVideo },
    nothing = R.string.look_background_main_only,
) { chosen ->
    val now = chosen.clip.background
    // Going to another kind and back keeps what was set.
    var color by remember { mutableStateOf(Background.Color(0xFFFFFF)) }
    var blur by remember { mutableStateOf(Background.Blur(0.5)) }
    if (now is Background.Color) color = now
    if (now is Background.Blur) blur = now

    fun set(background: Background, live: Boolean = false) =
        chosen.each(live) { editor.setBackground(it.id, background, live = true) }

    val kind = chosen.shared {
        when (it.background) {
            Background.Black -> 0
            is Background.Color -> 1
            is Background.Blur -> 2
        }
    }
    SegmentedTabs(
        listOf(R.string.look_background_black, R.string.look_background_color, R.string.look_background_blur).map { stringResource(it) },
        kind ?: -1,
        { set(listOf(Background.Black, color, blur)[it]) },
    )
    when (now) {
        Background.Black -> {}
        is Background.Color -> ColorPicker(
            (now.rgb and 0xFFFFFF).toLong(),
            { set(Background.Color(it.toInt()), live = true) },
            onFinished = editor::endLive,
        )
        is Background.Blur -> ValueSlider(
            stringResource(R.string.look_background_blur),
            now.amount.toFloat(),
            { set(Background.Blur(it.toDouble()), live = true) },
            default = 0.5f,
            onFinished = editor::endLive,
        )
    }
    Hint(stringResource(R.string.look_background_hint))
    if (editor.timeline.main.size > 1) {
        ApplyToAll(editor, R.string.look_background_applied, Modifier.fillMaxWidth()) { editor.backgroundToAll(chosen.clip.id) }
    }
}
