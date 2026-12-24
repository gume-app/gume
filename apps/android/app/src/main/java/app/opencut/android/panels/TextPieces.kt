package app.opencut.android.panels

import android.graphics.Bitmap
import androidx.annotation.DrawableRes
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.material3.Icon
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
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.unit.dp
import app.opencut.android.CaptionStyle
import app.opencut.android.Editor
import app.opencut.android.Item
import app.opencut.android.ItemKind
import app.opencut.android.R
import app.opencut.android.patch
import app.opencut.android.ui.ColorPicker
import app.opencut.android.ui.FitText
import app.opencut.android.ui.IconAction
import app.opencut.android.ui.Palette
import app.opencut.android.ui.Radius
import app.opencut.android.ui.SectionLabel
import app.opencut.android.ui.Space
import app.opencut.android.ui.SwatchRow
import app.opencut.android.ui.ValueSlider
import app.opencut.android.ui.percent
import org.json.JSONObject
import kotlin.math.roundToInt

// What the text, shape and caption panels share.

/** The texts, shapes and captions being styled, all at once. */
internal class Styling(val editor: Editor, val items: List<Item>) {
    val captions = items.all { it.kind == ItemKind.Caption }

    /** What they have in common, or null when they differ. */
    fun <T> shared(field: (CaptionStyle) -> T): T? = items.map { field(it.style) }.distinct().singleOrNull()

    fun set(vararg fields: Pair<String, Any?>, live: Boolean = false) = editor.setStyle(patch(*fields), live)
}

/** Goes to the item when the playhead is elsewhere: what is being changed has to be in sight. */
@Composable
internal fun KeepInSight(editor: Editor, item: Item?) {
    LaunchedEffect(item?.id) {
        if (item == null || editor.playing) return@LaunchedEffect
        if (editor.playhead < item.start || editor.playhead >= item.end) editor.seek((item.start + item.end) / 2)
    }
}

/** A slider for one number of the style. Until moved, it says so when the items differ. */
@Composable
internal fun Styling.StyleSlider(
    label: String,
    name: String,
    range: ClosedFloatingPointRange<Double>,
    default: Double?,
    format: (Float) -> String = ::percent,
    highest: Double = range.endInclusive,
    field: (CaptionStyle) -> Double,
) {
    val shared = shared(field)
    val now = (shared ?: field(items.first().style)).toFloat()
    val mixed = stringResource(R.string.text_mixed)
    ValueSlider(
        label,
        now,
        { set(name to it.toDouble().coerceAtMost(highest), live = true) },
        range = range.start.toFloat()..range.endInclusive.toFloat(),
        default = default?.toFloat(),
        format = { if (shared == null && it == now) mixed else format(it) },
        onFinished = editor::endLive,
    )
}

@Composable
internal fun Styling.StyleColor(label: String, name: String, field: (CaptionStyle) -> Int) = ColorField(
    label,
    shared(field)?.toLong(),
    { color, live -> set(name to color, live = live) },
    editor::endLive,
)

/** Swatches, and behind a button any other colour. [onChange] gets whether a finger is still choosing. */
@Composable
internal fun ColorField(label: String, color: Long?, onChange: (Long, Boolean) -> Unit, onFinished: () -> Unit) {
    var any by remember { mutableStateOf(false) }
    Column {
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            SectionLabel(label, Modifier.weight(1f).padding(bottom = Space.sm))
            IconAction(
                R.drawable.ic_palette,
                stringResource(R.string.text_any_color),
                { any = !any },
                tint = if (any) Palette.Primary else Palette.MutedForeground,
            )
        }
        if (any) {
            ColorPicker(color ?: 0xFFFFFF, { onChange(it, true) }, onFinished = onFinished)
        } else {
            SwatchRow(color, { onChange(it, false) })
        }
    }
}

/** An icon that stays lit while on. */
@Composable
internal fun IconToggle(@DrawableRes icon: Int, description: String, on: Boolean, onChange: (Boolean) -> Unit) {
    Box(
        Modifier
            .size(Space.touch)
            .clip(Radius.md)
            .toggleable(on, role = Role.Switch, onValueChange = onChange)
            .padding(Space.xs)
            .clip(Radius.md)
            .background(if (on) Palette.Primary else Palette.Secondary),
        contentAlignment = Alignment.Center,
    ) {
        Icon(
            painterResource(icon),
            description,
            Modifier.size(20.dp),
            tint = if (on) Palette.OnPrimary else Palette.Foreground,
        )
    }
}

/** Text drawn by the engine, as on the video. See `Editor.textPicture` for [request]. */
@Composable
internal fun TextCard(editor: Editor, request: JSONObject) {
    val asked = remember(request) { request.toString() }
    // The last one stays until the next is drawn.
    var picture by remember { mutableStateOf<Bitmap?>(null) }
    LaunchedEffect(asked) { picture = editor.textPicture(asked) }
    // The card has its name under it.
    Image((picture ?: return).asImageBitmap(), null, Modifier.fillMaxSize(), contentScale = ContentScale.Fit)
}

/** Picture cards in a row that scrolls sideways, for panels with more below them. */
@Composable
internal fun <T> CardRow(
    choices: List<T>,
    selected: T?,
    onPick: (T) -> Unit,
    label: (T) -> String,
    picture: @Composable (T) -> Unit,
) {
    LazyRow(Modifier.fillMaxWidth().selectableGroup(), horizontalArrangement = Arrangement.spacedBy(Space.sm)) {
        items(choices) { choice ->
            val on = choice == selected
            Column(
                Modifier
                    .width(104.dp)
                    .clip(Radius.md)
                    .selectable(on, role = Role.RadioButton) { onPick(choice) },
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                Box(
                    Modifier
                        .fillMaxWidth()
                        .aspectRatio(2f)
                        .clip(Radius.md)
                        .background(Palette.Secondary)
                        .border(2.dp, if (on) Palette.Primary else Color.Transparent, Radius.md),
                    contentAlignment = Alignment.Center,
                ) { picture(choice) }
                FitText(
                    label(choice),
                    if (on) Palette.Primary else Palette.MutedForeground,
                    MaterialTheme.typography.labelSmall,
                    Modifier.heightIn(min = 20.dp).padding(horizontal = 2.dp, vertical = 2.dp),
                )
            }
        }
    }
}

/**
 * The words of one item while they are typed. The engine follows along and
 * its answers come a little late, so what is in the field only gives way to
 * a text that wasn't typed here: after an undo, or of another item.
 */
internal class LiveWords(private val editor: Editor) {
    /** The item being written; null while there is none yet. */
    var item by mutableStateOf<Pair<ItemKind, Long>?>(null)
        private set
    var value by mutableStateOf(TextFieldValue())
        private set
    private val sent = mutableSetOf<String>()

    fun follow(now: Item) {
        val which = now.kind to now.id
        if (which != item) {
            item = which
            show(now.text)
        } else if (now.text == value.text) {
            sent.clear()
        } else if (now.text !in sent) {
            show(now.text)
        }
    }

    private fun show(text: String) {
        sent.clear()
        value = TextFieldValue(text, TextRange(text.length))
    }

    fun type(next: TextFieldValue) {
        val changed = next.text != value.text
        value = next
        if (!changed) return
        val (kind, id) = item ?: return begin(next.text)
        sent += next.text
        editor.setText(kind, id, next.text, live = true)
    }

    /** The first letter makes the text, so that it is on the preview from then on. */
    private fun begin(text: String) {
        if (text.isBlank()) return
        sent += text
        editor.addText(text, live = true)
        item = editor.timeline.selectedText?.let { ItemKind.Text to it.id }
    }
}

internal fun seconds(value: Float) = "%.1f s".format(value)

internal fun degrees(value: Float) = "${value.roundToInt()}°"

/** Text sizes as hundredths: 0.08 as "8". */
internal fun hundredths(value: Float) = "${(value * 100).roundToInt()}"
