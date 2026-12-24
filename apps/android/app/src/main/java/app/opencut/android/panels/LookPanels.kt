package app.opencut.android.panels

import android.graphics.Bitmap
import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import app.opencut.android.Clip
import app.opencut.android.Editor
import app.opencut.android.Look
import app.opencut.android.MAIN_TRACK
import app.opencut.android.Panel
import app.opencut.android.R
import app.opencut.android.Timeline
import app.opencut.android.ui.EmptyState
import app.opencut.android.ui.Palette
import app.opencut.android.ui.PanelFrame
import app.opencut.android.ui.PrimaryButton
import app.opencut.android.ui.Radius
import app.opencut.android.ui.Space
import kotlinx.coroutines.flow.first
import org.json.JSONObject

// How clips look and move. The panels are in LookColor.kt (filters, colours,
// effects, green screen, blend, background), CutoutPanel.kt (what is behind
// people), LookPlace.kt (transform, crop,
// mask) and LookMotion.kt (animations, keyframes, transitions, speed); here
// is what they share.

/** The panels here that work. Until one is listed, the toolbar has no button for it. */
val lookPanelsReady: Set<Panel> = setOf(
    Panel.Cutout, Panel.Filters, Panel.Adjust, Panel.Effects, Panel.Transform, Panel.Mask, Panel.ChromaKey,
    Panel.Blend, Panel.Background, Panel.Animations, Panel.Keyframes, Panel.Speed, Panel.Transitions,
)

/** The selected clips a panel changes, and the one whose settings it shows. */
internal class Chosen(val editor: Editor, val clip: Clip, val all: List<Clip>) {
    /** What all of them have, or null when they differ. */
    fun <T> shared(of: (Clip) -> T): T? = all.map(of).distinct().singleOrNull()

    /** As they show now, keyframes included. Null when they differ. */
    fun <T> sharedLook(of: (Look) -> T): T? = shared { of(it.lookAt(editor.playhead)) }

    /**
     * Changes each clip, all as one undo step: [change] calls the editor
     * with `live = true`. While [live], the step goes on until `endLive`.
     */
    fun each(live: Boolean = false, change: (Clip) -> Unit) {
        all.forEach(change)
        if (!live) editor.endLive()
    }

    /** Changes the looks as shown at the playhead. No patch leaves a clip alone. */
    fun look(live: Boolean = false, patch: (Clip, Look) -> JSONObject?) {
        val changes = all.mapNotNull { clip -> patch(clip, clip.lookAt(editor.playhead))?.let { clip.id to it } }
        val same = changes.size > 1 && changes.size == all.size && changes.distinctBy { it.second.toString() }.size == 1
        if (same) {
            // One command instead of many: a slider stays smooth with everything selected.
            editor.setLook(clip.id, changes[0].second, together = true, live = true)
        } else {
            changes.forEach { (id, change) -> editor.setLook(id, change, live = true) }
        }
        if (!live) editor.endLive()
    }

    /** Whether the playhead is on the clip. */
    fun isHere(): Boolean = editor.playhead in clip.start..clip.end
}

internal fun isPicture(timeline: Timeline, clip: Clip): Boolean = clip.hasVideo && timeline.laneOf(clip)?.kind != "audio"

/** The clip's look at the playhead; reads anew only when it changes, not on every frame played. */
@Composable
internal fun Chosen.lookNow(): Look {
    val look by remember(clip) { derivedStateOf { clip.lookAt(editor.playhead) } }
    return look
}

/** A panel for the selected clips [picks] lets in. Says so when there is none, or when their track is locked. */
@Composable
internal fun LookPanel(
    editor: Editor,
    @StringRes title: Int,
    onClose: () -> Unit,
    picks: (Timeline, Clip) -> Boolean = ::isPicture,
    @StringRes nothing: Int = R.string.look_no_picture,
    tabs: List<String> = emptyList(),
    tab: Int = 0,
    onTab: (Int) -> Unit = {},
    onReset: ((Chosen) -> Unit)? = null,
    scroll: Boolean = true,
    content: @Composable ColumnScope.(Chosen) -> Unit,
) {
    val timeline = editor.timeline
    val fitting = timeline.selectedClips.filter { picks(timeline, it) }
    val free = fitting.filterNot(timeline::isLocked)
    val name = stringResource(title)
    if (free.isEmpty()) {
        PanelFrame(name, onClose) {
            val locked = fitting.firstOrNull()
            if (locked == null) {
                EmptyState(R.drawable.ic_info, stringResource(nothing))
            } else {
                LockedTrack(editor, timeline.laneOf(locked)?.id ?: MAIN_TRACK)
            }
        }
        return
    }
    val clip = free.firstOrNull { it.id == timeline.selected } ?: free.last()
    val chosen = Chosen(editor, clip, free)
    ShowClip(editor, clip)
    PanelFrame(
        if (free.size == 1) name else pluralStringResource(R.plurals.look_title_clips, free.size, name, free.size),
        onClose,
        tabs = tabs,
        tab = tab,
        onTab = onTab,
        onReset = onReset?.let { { it(chosen) } },
        scroll = scroll,
    ) {
        // Sliders of another clip start afresh.
        key(clip.id) { content(chosen) }
    }
}

@Composable
internal fun LockedTrack(editor: Editor, track: Long) = EmptyState(R.drawable.ic_lock, stringResource(R.string.look_locked)) {
    PrimaryButton(stringResource(R.string.look_unlock), { editor.setTrackLocked(track, false) }, icon = R.drawable.ic_lock_open)
}

/** Goes to the clip being changed when the playhead is elsewhere, to see what changes. */
@Composable
internal fun ShowClip(editor: Editor, clip: Clip) {
    LaunchedEffect(clip.id) {
        val last = maxOf(clip.start, clip.end - 1 / editor.timeline.frameRate.coerceAtLeast(1.0))
        if (!editor.playing && editor.playhead !in clip.start..last) editor.seek(editor.playhead.coerceIn(clip.start, last))
    }
}

/** Not a data class: asking for the same again plays it again. */
private class Demo(val from: Double, val to: Double, val rest: Double)

/** Plays a stretch of the timeline once and stops where the change shows, or doesn't disturb. */
@Composable
internal fun rememberDemo(editor: Editor): (from: Double, to: Double, rest: Double) -> Unit {
    var demo by remember { mutableStateOf<Demo?>(null) }
    LaunchedEffect(demo) {
        val now = demo ?: return@LaunchedEffect
        editor.pause()
        editor.seek(now.from)
        editor.play()
        try {
            snapshotFlow { !editor.playing || editor.playhead >= now.to }.first { it }
            val whole = editor.playhead >= now.to
            editor.pause()
            // Stopped before the end, it was by hand: stay there.
            if (whole) editor.seek(now.rest)
        } finally {
            editor.pause()
        }
    }
    return { from, to, rest -> demo = Demo(from.coerceAtLeast(0.0), to, rest) }
}

/** Pictures of the catalog's [values] on the user's own, by value, as they get done. */
@Composable
internal fun rememberSamples(editor: Editor, list: String, values: List<String>, from: Long, to: Long? = null): Map<String, Bitmap> {
    val found = remember(list, from, to) { mutableStateMapOf<String, Bitmap>() }
    LaunchedEffect(found, values) { editor.samples(list, values, from, to) { value, picture -> found[value] = picture } }
    return found
}

/** What a card shows: the sample, and until it is there an icon. */
@Composable
internal fun Sample(picture: Bitmap?, @DrawableRes icon: Int) {
    if (picture == null) {
        Icon(painterResource(icon), null, Modifier.size(22.dp), tint = Palette.MutedForeground)
    } else {
        Image(
            remember(picture) { picture.asImageBitmap() },
            null,
            Modifier.fillMaxSize(),
            contentScale = ContentScale.Crop,
        )
    }
}

internal class IconChoice<T>(val value: T, val label: String, @DrawableRes val icon: Int)

/** One choice out of some, each an icon in a box over its name, in a row that scrolls sideways. */
@Composable
internal fun <T> IconChoices(options: List<IconChoice<T>>, selected: T?, onSelect: (T) -> Unit) {
    val at = options.indexOfFirst { it.value == selected }
    LazyRow(
        Modifier.fillMaxWidth().selectableGroup(),
        // The chosen one in sight, and that there are more before it.
        rememberLazyListState((at - 1).coerceAtLeast(0)),
        horizontalArrangement = Arrangement.spacedBy(Space.xs),
    ) {
        items(options) { option ->
            val on = option.value == selected
            Column(
                Modifier
                    .width(80.dp)
                    .clip(Radius.md)
                    .selectable(on, role = Role.RadioButton) { onSelect(option.value) }
                    .padding(vertical = Space.xs),
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.spacedBy(Space.xs),
            ) {
                Box(
                    Modifier
                        .size(56.dp, 44.dp)
                        .clip(Radius.md)
                        .background(if (on) Palette.Primary else Palette.Secondary),
                    contentAlignment = Alignment.Center,
                ) {
                    Icon(painterResource(option.icon), null, Modifier.size(22.dp), tint = if (on) Palette.OnPrimary else Palette.Foreground)
                }
                Text(
                    option.label,
                    color = if (on) Palette.Primary else Palette.MutedForeground,
                    style = MaterialTheme.typography.labelSmall,
                    textAlign = TextAlign.Center,
                    // "Deslizar para a esquerda" needs both.
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
    }
}

/** A slider and what goes beside it. */
@Composable
internal fun SliderRow(content: @Composable RowScope.() -> Unit) = Row(
    Modifier.fillMaxWidth(),
    verticalAlignment = Alignment.CenterVertically,
    horizontalArrangement = Arrangement.spacedBy(Space.xs),
    content = content,
)

/** 0.25 as "+25", for settings that go both ways. */
internal fun signed(value: Float): String {
    val whole = Math.round(value * 100)
    return if (whole > 0) "+$whole" else "$whole"
}
