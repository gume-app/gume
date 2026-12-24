package app.opencut.android.timeline

import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import app.opencut.android.Catalog
import app.opencut.android.Clip
import app.opencut.android.Item
import app.opencut.android.ItemKind
import app.opencut.android.Lane
import app.opencut.android.MAIN_TRACK
import app.opencut.android.Timeline
import java.util.Locale
import kotlin.math.abs

// What is on the timeline and where: rows and blocks, made once for each
// new state, and `Sight`, the part of them on screen now.

/** Lengths in pixels. [compact] is for the little room above an open panel. */
internal class Metrics(density: Density, val compact: Boolean) {
    val dp = density.density
    val ruler = (if (compact) CompactRuler else Ruler).value * dp
    val main = 64 * dp
    val lane = 44 * dp
    /** One line of texts or captions. */
    val line = 40 * dp
    val gap = 4 * dp
    val head = 48 * dp
    /** The visible part of a trim handle. */
    val handle = 14 * dp
    /** How far outside a clip a handle still takes the finger; with [grabInside], 48dp. */
    val grabOutside = 34 * dp
    val grabInside = 14 * dp
    val add = 48 * dp
    /** From the last main clip, clear of its trim handle. */
    val addGap = 20 * dp

    companion object {
        val Ruler = 40.dp
        val CompactRuler = 24.dp
        /** The main track and the gaps around it. */
        val LeastRows = 72.dp

        /** What the rows of a timeline take. */
        fun rowsHeight(timeline: Timeline, catalog: Catalog): Dp = Rows(timeline, Metrics(Density(1f), false), catalog).height.dp
    }
}

/** The kinds of rows, from the top down. */
internal enum class Band { Captions, Texts, Overlay, Main, Audio }

/** A clip, text or caption. */
internal class Block(
    val id: Long,
    val start: Double,
    val end: Double,
    val label: String,
    val selected: Boolean,
    val clip: Clip? = null,
    val kind: ItemKind? = null,
    /** Which line of its row, for texts that overlap. */
    val line: Int = 0,
) {
    val duration get() = end - start

    fun moved(start: Double) = Block(id, start, start + duration, label, selected, clip, kind)
}

internal class Row(
    val band: Band,
    /** Null for texts, captions and the main track. */
    val lane: Lane?,
    /** From the top of the first row's margin. */
    val top: Float,
    val height: Float,
    val blocks: List<Block>,
    val hidden: Boolean = false,
    val muted: Boolean = false,
    val locked: Boolean = false,
) {
    val bottom get() = top + height
    val lineHeight = if (blocks.isEmpty()) height else height / (blocks.maxOf { it.line } + 1)

    /** Its number in commands; null for texts and captions, that have no settings. */
    val track: Long? get() = if (band == Band.Main) MAIN_TRACK else lane?.id
    val key: String get() = lane?.id?.toString() ?: band.name
}

internal class Rows(val timeline: Timeline, val metrics: Metrics, val catalog: Catalog) {
    val list: List<Row>
    val main: Row
    val height: Float

    init {
        val rows = mutableListOf<Row>()
        var y = metrics.gap
        fun add(height: Float, make: (Float) -> Row) {
            rows += make(y)
            y += height + metrics.gap
        }
        for ((band, kind, items) in listOf(
            Triple(Band.Captions, ItemKind.Caption, timeline.captions),
            Triple(Band.Texts, ItemKind.Text, timeline.texts),
        )) {
            if (items.isEmpty()) continue
            val blocks = stacked(items, kind)
            val height = metrics.line * (blocks.maxOf { it.line } + 1)
            add(height) { Row(band, null, it, height, blocks) }
        }
        val lanes = timeline.lanes.groupBy { it.kind == "audio" }
        fun lane(band: Band, lane: Lane) = add(metrics.lane) {
            Row(band, lane, it, metrics.lane, lane.clips.map(::block), lane.hidden, lane.muted, lane.locked)
        }
        lanes[false].orEmpty().asReversed().forEach { lane(Band.Overlay, it) }
        val track = timeline.mainTrack
        add(metrics.main) {
            Row(Band.Main, null, it, metrics.main, timeline.main.map(::block), track.hidden, track.muted, track.locked)
        }
        main = rows.last()
        lanes[true].orEmpty().forEach { lane(Band.Audio, it) }
        list = rows
        height = y
    }

    private fun block(clip: Clip) =
        Block(clip.id, clip.start, clip.end, label(clip), clip.id in timeline.selection, clip)

    /** Texts shown at the same time go one under the other. */
    private fun stacked(items: List<Item>, kind: ItemKind): List<Block> {
        val ends = mutableListOf<Double>()
        return items.sortedBy { it.start }.map { item ->
            var line = ends.indexOfFirst { it <= item.start + 1e-6 }
            if (line < 0) {
                line = ends.size
                ends += 0.0
            }
            ends[line] = item.end
            Block(item.id, item.start, item.end, catalog.title(item).replace('\n', ' '), item.selected, kind = kind, line = line)
        }
    }

    /** What is selected and where, when it is a single thing. */
    val single: Pair<Row, Block>? =
        if (timeline.selectionSize != 1) {
            null
        } else {
            list.firstNotNullOfOrNull { row -> row.blocks.firstOrNull { it.selected }?.let { row to it } }
        }

    /** Pixels the rows can be scrolled in a view this high. */
    fun mostScroll(view: Float): Float = (height - (view - metrics.ruler)).coerceAtLeast(0f)

    /**
     * Where a row is in a view this high. Few rows sit in the middle, and
     * the main track never leaves: it stops at the edges, over the others.
     */
    fun top(row: Row, view: Float, scroll: Float): Float {
        val spare = ((view - metrics.ruler - height) / 2).coerceAtLeast(0f)
        val top = metrics.ruler + spare + row.top - scroll.coerceIn(0f, mostScroll(view))
        if (row !== main) return top
        val first = metrics.ruler + metrics.gap
        return top.coerceIn(first, (view - metrics.gap - main.height).coerceAtLeast(first))
    }

    /** The scroll nearest to [scroll] with which [block], or its line of texts, isn't under the main track or outside. */
    fun scrollTo(row: Row, block: Block, view: Float, scroll: Float): Float {
        if (row === main) return scroll
        val top = row.top + block.line * row.lineHeight
        val bottom = top + row.lineHeight
        val kept = main.height + 2 * metrics.gap
        val room = view - metrics.ruler
        val (least, greatest) = if (row.top < main.top) {
            // The main track sticks to the bottom while it would be below.
            bottom + metrics.gap - (room - kept) to top - metrics.gap
        } else {
            bottom + metrics.gap - room to top - metrics.gap - kept
        }
        val most = mostScroll(view)
        val from = least.coerceIn(0f, most)
        return scroll.coerceIn(from, greatest.coerceIn(from, most))
    }
}

private fun label(clip: Clip): String {
    // The sound goes its own way.
    val name = if (clip.soundInStep) clip.name else "♪1× ${clip.name}"
    if (abs(clip.speed - 1.0) < 1e-6 || clip.held) return name
    val speed = "%.2f".format(Locale.getDefault(), clip.speed).trimEnd('0').trimEnd('.', ',')
    return "$speed× $name"
}

/** What is under a finger. */
internal sealed interface Hit {
    data class OnBlock(val row: Row, val block: Block) : Hit
    data class OnHandle(val row: Row, val block: Block, val start: Boolean) : Hit
    /** [time] is on the timeline. */
    data class OnKey(val block: Block, val time: Double) : Hit
    /** The cut after this clip. */
    data class OnCut(val clip: Clip) : Hit
    data class OnHead(val row: Row) : Hit
    data object Add : Hit
    data object Nothing : Hit
}

/** The rows as seen now, in a view [width] by [height], with [time] in the middle. */
internal class Sight(
    val rows: Rows,
    val width: Float,
    val height: Float,
    val time: Double,
    val scale: Float,
    val scroll: Float,
) {
    private val metrics = rows.metrics

    fun x(at: Double): Float = width / 2 + ((at - time) * scale).toFloat()
    fun timeAt(x: Float): Double = time + (x - width / 2) / scale
    fun top(row: Row): Float = rows.top(row, height, scroll)
    fun wide(block: Block): Float = (block.duration * scale).toFloat()

    /** The main track lies over the others. */
    fun rowAt(y: Float): Row? {
        if (y < metrics.ruler) return null
        val inside = { row: Row -> y >= top(row) - metrics.gap / 2 && y < top(row) + row.height + metrics.gap / 2 }
        return rows.main.takeIf(inside) ?: rows.list.firstOrNull(inside)
    }

    private fun blockAt(row: Row, x: Float, y: Float): Block? {
        val line = ((y - top(row)) / row.lineHeight).toInt().coerceIn(0, (row.height / row.lineHeight + 0.5f).toInt() - 1)
        val near = 12 * metrics.dp
        // Something too short to hit is taken from beside it.
        return row.blocks.filter { it.line == line }
            .minByOrNull { away(it, x) }
            ?.takeIf { away(it, x) <= if (wide(it) < 2 * near) near else 0f }
    }

    private fun away(block: Block, x: Float): Float = maxOf(x(block.start) - x, x - x(block.end), 0f)

    /** Whether the button on the cut between two main clips has room, and isn't in the way of a trim handle. */
    fun showsCut(before: Block, after: Block): Boolean {
        val least = 30 * metrics.dp
        val held = rows.single?.second
        return wide(before) >= least && wide(after) >= least && held !== before && held !== after
    }

    /** The trim handle there, of the one thing selected. */
    fun handleAt(x: Float, y: Float): Hit.OnHandle? {
        val (row, block) = rows.single ?: return null
        if (row.locked || rowAt(y) !== row) return null
        val top = top(row) + block.line * row.lineHeight
        if (y < top - metrics.gap || y > top + row.lineHeight + metrics.gap) return null
        val inside = minOf(metrics.grabInside, wide(block) / 3)
        val (left, right) = x(block.start) to x(block.end)
        return when {
            x in left - metrics.grabOutside..left + inside -> Hit.OnHandle(row, block, true)
            x in right - inside..right + metrics.grabOutside -> Hit.OnHandle(row, block, false)
            else -> null
        }
    }

    /** A keyframe of the selected clip. They are in the lower half. */
    fun keyAt(x: Float, y: Float): Hit.OnKey? {
        val (row, block) = rows.single ?: return null
        val clip = block.clip ?: return null
        if (rowAt(y) !== row || y < top(row) + row.height / 2) return null
        val key = clip.keyframeTimes.minByOrNull { abs(x(clip.start + it) - x) } ?: return null
        return Hit.OnKey(block, clip.start + key).takeIf { abs(x(it.time) - x) <= 20 * metrics.dp }
    }

    fun addLeft(): Float = x(rows.main.blocks.lastOrNull()?.end ?: 0.0) + metrics.addGap

    /** What can be lifted there. The button on a cut is only for tapping: beside short clips it covers most of them. */
    fun held(x: Float, y: Float): Hit = when (val hit = hit(x, y)) {
        is Hit.OnCut -> blockAt(rows.main, x, y)?.let { Hit.OnBlock(rows.main, it) } ?: hit
        else -> hit
    }

    fun hit(x: Float, y: Float): Hit {
        val row = rowAt(y) ?: return Hit.Nothing
        if (x < metrics.head) return Hit.OnHead(row)
        if (row === rows.main && !row.locked) {
            if (x - addLeft() in 0f..metrics.add) return Hit.Add
            for (index in 0 until row.blocks.size - 1) {
                val (before, after) = row.blocks[index] to row.blocks[index + 1]
                val reach = minOf(24 * metrics.dp, minOf(wide(before), wide(after)) / 2)
                if (abs(x(before.end) - x) <= reach && showsCut(before, after)) return Hit.OnCut(before.clip!!)
            }
        }
        keyAt(x, y)?.let { return it }
        return blockAt(row, x, y)?.let { Hit.OnBlock(row, it) } ?: Hit.Nothing
    }

    /** Where among the main clips that aren't [leaving] something put down at [x] goes. */
    fun indexAt(x: Float, leaving: Set<Long>): Int =
        rows.main.blocks.count { it.id !in leaving && (x(it.start) + x(it.end)) / 2 < x }

    /** The cut before that place. */
    fun cutAt(index: Int, leaving: Set<Long>): Double =
        rows.main.blocks.filter { it.id !in leaving }.getOrNull(index - 1)?.end ?: 0.0
}

/** Where a clip being carried would go. */
internal sealed interface Target {
    data object ToMain : Target
    data class ToLane(val row: Row, val lane: Lane) : Target
    /** At this place among all lanes; [line] is where it opens on screen. */
    data class ToNew(val index: Int, val line: Float) : Target
}

/** [sound] for what has no picture: it stays among the sound tracks. */
internal fun Sight.targetAt(y: Float, sound: Boolean): Target {
    val metrics = rows.metrics
    val lanes = rows.timeline.lanes
    val main = top(rows.main)
    if (!sound && y >= main) return Target.ToMain
    val own = rows.list.filter { it.band == if (sound) Band.Audio else Band.Overlay }
    val between = 8 * metrics.dp
    for (row in own) {
        val top = top(row)
        if (y < top + between) return beside(row, above = true)
        if (y < top + row.height - between) {
            // On a locked track nothing lands.
            return if (row.locked) beside(row, above = true) else Target.ToLane(row, row.lane!!)
        }
    }
    val edge = if (sound) main + rows.main.height + metrics.gap / 2 else main - metrics.gap / 2
    return own.lastOrNull()?.let { beside(it, above = false) } ?: Target.ToNew(lanes.size, edge)
}

/** A new track right above a lane's row on screen, or below it. */
internal fun Sight.beside(row: Row, above: Boolean): Target.ToNew {
    val index = rows.timeline.lanes.indexOfFirst { it.id == row.lane?.id }
    // Overlays are listed bottom first, sounds top first.
    val place = if (above == (row.band == Band.Audio)) index else index + 1
    val gap = rows.metrics.gap / 2
    return Target.ToNew(place, if (above) top(row) - gap else top(row) + row.height + gap)
}
