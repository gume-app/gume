package app.opencut.android.timeline

import android.content.Context
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Path
import android.graphics.RectF
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.sp
import app.opencut.android.Clip
import app.opencut.android.Editor
import app.opencut.android.R
import app.opencut.android.ui.Palette
import kotlin.math.abs
import kotlin.math.ceil
import kotlin.math.floor

/** Peaks the engine gives for each second of sound. */
private const val PEAKS = 50
/** Seconds between two marks of the ruler: the first with room is taken. */
private val STEPS = doubleArrayOf(0.1, 0.5, 1.0, 2.0, 5.0, 10.0, 30.0, 60.0, 120.0, 300.0, 600.0, 1800.0)

internal fun color(band: Band): Color = when (band) {
    Band.Captions -> Palette.TrackCaption
    Band.Texts -> Palette.TrackText
    Band.Overlay -> Palette.TrackOverlay
    Band.Main -> Palette.TrackVideo
    Band.Audio -> Palette.TrackAudio
}

/**
 * Draws the timeline on one canvas, only what is in sight. It runs for
 * every frame of a scrub: brushes, paths and lists are made once and used
 * again.
 */
internal class TimelinePainter(context: Context, density: Density, private val editor: Editor) {
    private val dp = density.density
    private val background = Palette.Background.toArgb()
    private val foreground = Palette.Foreground.toArgb()
    private val quiet = Palette.MutedForeground.toArgb()
    private val primary = Palette.Primary.toArgb()
    private val onPrimary = Palette.OnPrimary.toArgb()
    private val popover = Palette.Popover.toArgb()
    private val rowColor = Palette.Muted.copy(alpha = 0.35f).toArgb()
    private val shade = Color.Black.copy(alpha = 0.4f).toArgb()

    private val fill = Paint(Paint.ANTI_ALIAS_FLAG)
    private val stroke = Paint(Paint.ANTI_ALIAS_FLAG).apply { style = Paint.Style.STROKE; strokeCap = Paint.Cap.ROUND }
    private val picture = Paint(Paint.FILTER_BITMAP_FLAG)
    private val waves = Paint().apply { strokeWidth = 2 * dp }
    private val text = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        typeface = context.resources.getFont(R.font.inter_medium)
        textSize = with(density) { 11.sp.toPx() }
    }
    /** Names on clips, legible on any picture. */
    private val name = Paint(text).apply {
        color = Color.White.toArgb()
        setShadowLayer(3 * dp, 0f, 0f, Color.Black.copy(alpha = 0.7f).toArgb())
    }
    private val colors = Band.entries.map { color(it).toArgb() }.toIntArray()
    private val rect = RectF()
    private val path = Path()
    private val diamond = Path().apply {
        moveTo(0f, -1f); lineTo(1f, 0f); lineTo(0f, 1f); lineTo(-1f, 0f); close()
    }
    private val shape = Path()
    private val matrix = android.graphics.Matrix()
    private var bars = FloatArray(1024)

    fun paint(canvas: Canvas, sight: Sight, shown: Shown?) {
        canvas.drawColor(background)
        val rows = sight.rows
        for (row in rows.list) {
            if (row !== rows.main && sight.top(row) < sight.height) row(canvas, sight, row, shown)
        }
        val main = sight.top(rows.main)
        if (rows.mostScroll(sight.height) > 0) {
            // The others go by underneath.
            fill.color = background
            canvas.drawRect(0f, main - rows.metrics.gap, sight.width, main + rows.main.height + rows.metrics.gap, fill)
        }
        row(canvas, sight, rows.main, shown)
        cuts(canvas, sight)
        add(canvas, sight)
        ruler(canvas, sight)
        shown?.let { drag(canvas, sight, it) }
        middle(canvas, sight)
        shown?.note?.let { note(canvas, sight, it, shown) }
    }

    private fun row(canvas: Canvas, sight: Sight, row: Row, shown: Shown?) {
        val top = sight.top(row)
        if (top + row.height < 0) return
        fill.color = rowColor
        canvas.drawRect(0f, top, sight.width, top + row.height, fill)
        val from = sight.timeAt(-20 * dp)
        val to = sight.timeAt(sight.width + 20 * dp)
        for (block in row.blocks) {
            // In order of their starts.
            if (block.start > to) break
            if (block.end < from) continue
            val faded = row.hidden || shown?.carried?.contains(block.id) == true && block.clip != null
            block(canvas, sight, block, row.band, top + block.line * row.lineHeight, row.lineHeight, if (faded) 90 else 255, row.muted)
        }
        for (block in row.blocks) {
            if (block.selected && block.end >= from && block.start <= to) {
                selected(canvas, sight, block, row, top + block.line * row.lineHeight)
            }
        }
    }

    // --- Blocks -------------------------------------------------------------

    private fun block(
        canvas: Canvas, sight: Sight, block: Block, band: Band, top: Float, height: Float, alpha: Int, muted: Boolean,
    ) {
        val left = sight.x(block.start) + 0.5f * dp
        val right = sight.x(block.end) - 0.5f * dp
        val bottom = top + height
        fill.color = colors[band.ordinal]
        fill.alpha = alpha
        if (right - left < 6 * dp) {
            canvas.drawRect(left, top, maxOf(right, left + dp), bottom, fill)
            return
        }
        // A long clip is very wide up close: only what is in sight.
        rect.set(maxOf(left, -12 * dp), top, minOf(right, sight.width + 12 * dp), bottom)
        val radius = 6 * dp
        canvas.drawRoundRect(rect, radius, radius, fill)
        val seenLeft = rect.left
        val seenRight = rect.right
        canvas.save()
        path.rewind()
        path.addRoundRect(rect, radius, radius, Path.Direction.CW)
        canvas.clipPath(path)
        val clip = block.clip
        if (clip != null) {
            if (band != Band.Audio && clip.hasVideo) pictures(canvas, sight, block, clip, left, seenLeft, seenRight, top, height, alpha)
            if (clip.hasAudio && !clip.held) {
                val tall = if (band == Band.Audio) height else 14 * dp
                if (band != Band.Audio) {
                    fill.color = shade
                    canvas.drawRect(seenLeft, bottom - tall, seenRight, bottom, fill)
                }
                wave(canvas, sight, block, clip, left, seenLeft, seenRight, bottom - tall, tall, if (muted) 50 else alpha * 6 / 10)
            }
            fades(canvas, clip, left, right, top, bottom, sight.scale)
            for (beat in clip.beats) {
                val x = left + (beat * sight.scale).toFloat()
                if (x < seenLeft || x > seenRight) continue
                fill.color = foreground
                canvas.drawCircle(x, bottom - 3 * dp, 1.5f * dp, fill)
            }
        }
        // The name stays in sight while the clip goes by, clear of the track heads.
        name.alpha = alpha
        val y = if (clip == null) top + height / 2 + text.textSize * 0.36f else top + text.textSize + 3 * dp
        val x = maxOf(left + 7 * dp, if (right - 60 * dp > sight.rows.metrics.head) sight.rows.metrics.head + 4 * dp else left)
        canvas.drawText(block.label, 0, minOf(block.label.length, 80), x, y, name)
        canvas.restore()
        clip?.keyframeTimes?.let { keys(canvas, sight, block, it, bottom) }
    }

    /** Pictures side by side. They keep to their place in the file, so a trim doesn't shift them. */
    private fun pictures(
        canvas: Canvas, sight: Sight, block: Block, clip: Clip,
        left: Float, seenLeft: Float, seenRight: Float, top: Float, height: Float, alpha: Int,
    ) {
        val first = editor.filmstrip(clip.media, clip.sourceTime(clip.start)) ?: return
        val wide = (height * first.width / first.height.coerceAtLeast(1)).coerceAtLeast(8 * dp)
        val slides = !clip.frozen && !clip.reversed && !clip.held
        val before = if (slides) (clip.sourceStart / clip.speed * sight.scale % wide).toFloat() else 0f
        var x = left - before + floor((seenLeft - left + before) / wide) * wide
        picture.alpha = alpha
        while (x < seenRight) {
            val into = ((x + wide / 2 - left) / sight.scale).toDouble().coerceIn(0.0, block.duration)
            val shown = editor.filmstrip(clip.media, clip.sourceTime(clip.start + into)) ?: first
            draw(canvas, shown, x, top, wide, height)
            x += wide
        }
    }

    private fun draw(canvas: Canvas, bitmap: Bitmap, x: Float, y: Float, width: Float, height: Float) {
        rect.set(x, y, x + width + 0.5f, y + height)
        canvas.drawBitmap(bitmap, null, rect, picture)
    }

    private fun wave(
        canvas: Canvas, sight: Sight, block: Block, clip: Clip,
        left: Float, seenLeft: Float, seenRight: Float, top: Float, height: Float, alpha: Int,
    ) {
        val peaks = editor.waveform(clip.media)
        if (peaks.isEmpty() || clip.soundIsOver) return
        val step = 3 * dp
        // Counted from the clip's start: the bars must not crawl while it scrolls.
        // Nothing where the clip is silent.
        val starts = clip.soundStart
        val ends = clip.soundEnd
        val from = maxOf(floor((seenLeft - left) / step).toInt(), ceil(starts * sight.scale / step).toInt())
        val to = minOf(((seenRight - left) / step).toInt(), (ends * sight.scale / step).toInt())
        val count = to - from + 1
        if (count <= 0) return
        if (bars.size < count * 4) bars = FloatArray(count * 4)
        val second = 1 / sight.scale.toDouble()
        val louder = clip.isKeyframed("Volume")
        val middle = top + height / 2
        var at = 0
        for (index in from..to) {
            val into = index * step * second
            val source = clip.soundSource(into)
            val first = (source * PEAKS).toInt().coerceIn(0, peaks.size - 1)
            val last = ((source + step * second * clip.soundSpeed) * PEAKS).toInt().coerceIn(first, peaks.size - 1)
            // Far out a bar stands for minutes: a sample of them will do.
            val skip = (last - first) / 32 + 1
            var peak = 0f
            for (one in first..last step skip) if (peaks[one] > peak) peak = peaks[one]
            var volume = if (louder) clip.volumeAt(clip.start + into) else clip.volume
            if (clip.fadeIn > 0) volume *= ((into - starts) / clip.fadeIn).coerceIn(0.0, 1.0)
            if (clip.fadeOut > 0) volume *= ((ends - into) / clip.fadeOut).coerceIn(0.0, 1.0)
            val half = (peak * volume.toFloat() * height * 0.45f).coerceIn(0.5f * dp, height / 2)
            val x = left + index * step
            bars[at++] = x
            bars[at++] = middle - half
            bars[at++] = x
            bars[at++] = middle + half
        }
        waves.color = foreground
        waves.alpha = alpha
        canvas.drawLines(bars, 0, at, waves)
    }

    /** At the ends of the sound, which may be inside the clip. */
    private fun fades(canvas: Canvas, clip: Clip, left: Float, right: Float, top: Float, bottom: Float, scale: Float) {
        fill.color = shade
        fun corner(from: Float, to: Float) {
            shape.rewind()
            shape.moveTo(from, bottom)
            shape.lineTo(from, top)
            shape.lineTo(to, top)
            shape.close()
            canvas.drawPath(shape, fill)
        }
        if (clip.soundIsOver) return
        val from = left + (clip.soundStart * scale).toFloat()
        val to = right - ((clip.duration - clip.soundEnd) * scale).toFloat()
        if (clip.fadeIn > 0) corner(from, from + (clip.fadeIn * scale).toFloat())
        if (clip.fadeOut > 0) corner(to, to - (clip.fadeOut * scale).toFloat())
    }

    private fun keys(canvas: Canvas, sight: Sight, block: Block, times: List<Double>, bottom: Float) {
        for (time in times) {
            val x = sight.x(block.start + time)
            if (x < -10 * dp || x > sight.width + 10 * dp) continue
            // The one under the middle line is the one that is changed.
            val here = block.selected && abs(block.start + time - sight.time) < 0.01
            val size = (if (block.selected) 6 else 4) * dp
            sized(diamond, x, bottom - 9 * dp, size)
            fill.color = if (here) primary else foreground
            canvas.drawPath(shape, fill)
            stroke.color = background
            stroke.strokeWidth = dp
            canvas.drawPath(shape, stroke)
        }
    }

    /** [from], drawn around zero with a size of one, into [shape]. */
    private fun sized(from: Path, x: Float, y: Float, size: Float) {
        matrix.setScale(size, size)
        matrix.postTranslate(x, y)
        shape.rewind()
        from.transform(matrix, shape)
    }

    /** The outline, and for a single thing the two trim handles beside it. */
    private fun selected(canvas: Canvas, sight: Sight, block: Block, row: Row, top: Float) {
        val left = sight.x(block.start)
        val right = sight.x(block.end)
        val bottom = top + row.lineHeight
        val alone = sight.rows.single?.second === block
        stroke.color = if (alone) foreground else primary
        stroke.strokeWidth = 2 * dp
        rect.set(maxOf(left, -20 * dp), top + dp, minOf(right, sight.width + 20 * dp), bottom - dp)
        val radius = if (alone) 0f else 6 * dp
        canvas.drawRoundRect(rect, radius, radius, stroke)
        if (!alone || row.locked) return
        val wide = sight.rows.metrics.handle
        val round = 5 * dp
        for (start in booleanArrayOf(true, false)) {
            val from = if (start) left - wide else right
            if (from > sight.width || from + wide < 0) continue
            fill.color = foreground
            rect.set(from, top, from + wide, bottom)
            canvas.drawRoundRect(rect, round, round, fill)
            // Square on the clip's side.
            if (start) canvas.drawRect(from + wide / 2, top, from + wide, bottom, fill)
            else canvas.drawRect(from, top, from + wide / 2, bottom, fill)
            stroke.color = background
            val x = from + wide / 2
            val y = (top + bottom) / 2
            canvas.drawLine(x, y - 6 * dp, x, y + 6 * dp, stroke)
        }
    }

    // --- The main track's buttons ------------------------------------------------

    /** On every cut: two triangles that meet, filled with colour where there is a transition. */
    private fun cuts(canvas: Canvas, sight: Sight) {
        val row = sight.rows.main
        if (row.locked) return
        val top = sight.top(row)
        val middle = top + row.height / 2
        for (index in 0 until row.blocks.size - 1) {
            val before = row.blocks[index]
            val x = sight.x(before.end)
            if (x > sight.width + 20 * dp) break
            if (x < -20 * dp) continue
            val clip = before.clip!!
            if (clip.transition != null) {
                // How long it lasts, around the cut.
                val half = (clip.transitionDuration / 2 * sight.scale).toFloat()
                fill.color = primary
                fill.alpha = 90
                canvas.drawRect(x - half, top, x + half, top + row.height, fill)
            }
            if (!sight.showsCut(before, row.blocks[index + 1])) continue
            val on = clip.transition != null
            fill.color = if (on) primary else foreground
            rect.set(x - 11 * dp, middle - 11 * dp, x + 11 * dp, middle + 11 * dp)
            canvas.drawRoundRect(rect, 7 * dp, 7 * dp, fill)
            fill.color = if (on) onPrimary else background
            shape.rewind()
            shape.moveTo(x - 6 * dp, middle - 5 * dp)
            shape.lineTo(x, middle)
            shape.lineTo(x - 6 * dp, middle + 5 * dp)
            shape.close()
            shape.moveTo(x + 6 * dp, middle - 5 * dp)
            shape.lineTo(x, middle)
            shape.lineTo(x + 6 * dp, middle + 5 * dp)
            shape.close()
            canvas.drawPath(shape, fill)
        }
    }

    /** After the last main clip: more. */
    private fun add(canvas: Canvas, sight: Sight) {
        val left = sight.addLeft()
        if (left > sight.width || sight.rows.main.locked) return
        val side = sight.rows.metrics.add
        val top = sight.top(sight.rows.main) + (sight.rows.main.height - side) / 2
        fill.color = foreground
        rect.set(left, top, left + side, top + side)
        canvas.drawRoundRect(rect, 10 * dp, 10 * dp, fill)
        stroke.color = background
        stroke.strokeWidth = 2.5f * dp
        val (x, y) = left + side / 2 to top + side / 2
        canvas.drawLine(x - 8 * dp, y, x + 8 * dp, y, stroke)
        canvas.drawLine(x, y - 8 * dp, x, y + 8 * dp, stroke)
    }

    // --- Over everything ---------------------------------------------------------

    private fun ruler(canvas: Canvas, sight: Sight) {
        val height = sight.rows.metrics.ruler
        fill.color = background
        canvas.drawRect(0f, 0f, sight.width, height, fill)
        val step = STEPS.firstOrNull { it * sight.scale >= 32 * dp } ?: 3600.0
        // A label on every other mark.
        val every = if (step * sight.scale < 40 * dp) 4 else 2
        text.color = quiet
        fill.color = quiet
        var mark = floor(sight.timeAt(-60 * dp) / step).toLong().coerceAtLeast(0)
        while (true) {
            val x = sight.x(mark * step)
            if (x > sight.width) break
            if (mark % every == 0L) {
                val label = clock(mark * step, step * every)
                canvas.drawText(label, x - text.measureText(label) / 2, height - 7 * dp, text)
            } else {
                canvas.drawCircle(x, height - 7 * dp - text.textSize * 0.35f, 1.2f * dp, fill)
            }
            mark++
        }
    }

    /** "1:05", with tenths where marks are closer than a second. */
    private fun clock(time: Double, step: Double): String {
        val tenths = Math.round(time * 10)
        val seconds = tenths / 10 % 60
        val text = "${tenths / 600}:${if (seconds < 10) "0" else ""}$seconds"
        return if (step < 1) "$text.${tenths % 10}" else text
    }

    private fun middle(canvas: Canvas, sight: Sight) {
        val x = sight.width / 2
        stroke.strokeWidth = 2 * dp
        stroke.color = foreground
        canvas.drawLine(x, 4 * dp, x, sight.height - 2 * dp, stroke)
    }

    private fun drag(canvas: Canvas, sight: Sight, shown: Shown) {
        stroke.strokeWidth = 2 * dp
        shown.line?.let {
            stroke.color = primary
            canvas.drawLine(0f, it, sight.width, it, stroke)
        }
        shown.insert?.let {
            val top = sight.top(sight.rows.main)
            fill.color = primary
            val x = sight.x(it)
            rect.set(x - 2 * dp, top - 4 * dp, x + 2 * dp, top + sight.rows.main.height + 4 * dp)
            canvas.drawRoundRect(rect, 2 * dp, 2 * dp, fill)
        }
        shown.ghost?.let { ghost(canvas, sight, it) }
        shown.guide?.let {
            stroke.color = primary
            stroke.strokeWidth = 1.5f * dp
            canvas.drawLine(sight.x(it), 0f, sight.x(it), sight.height, stroke)
        }
    }

    private fun ghost(canvas: Canvas, sight: Sight, ghost: Ghost) {
        stroke.color = primary
        stroke.strokeWidth = 2 * dp
        if (ghost.card == null) {
            block(canvas, sight, ghost.block, ghost.band, ghost.top, ghost.height, 230, false)
            rect.set(sight.x(ghost.block.start), ghost.top, sight.x(ghost.block.end), ghost.top + ghost.height)
            rect.left = maxOf(rect.left, -12 * dp)
            rect.right = minOf(rect.right, sight.width + 12 * dp)
            stroke.color = primary
            stroke.strokeWidth = 2 * dp
            canvas.drawRoundRect(rect, 6 * dp, 6 * dp, stroke)
            return
        }
        val clip = ghost.block.clip ?: return
        val picture = editor.filmstrip(clip.media, clip.sourceTime(clip.start))
        val ratio = picture?.let { it.width.toFloat() / it.height.coerceAtLeast(1) } ?: 1f
        val wide = (ghost.height * ratio).coerceIn(36 * dp, 96 * dp)
        val left = ghost.card - wide / 2
        rect.set(left, ghost.top, left + wide, ghost.top + ghost.height)
        fill.color = colors[Band.Main.ordinal]
        canvas.save()
        path.rewind()
        path.addRoundRect(rect, 8 * dp, 8 * dp, Path.Direction.CW)
        canvas.clipPath(path)
        canvas.drawRect(rect, fill)
        this.picture.alpha = 255
        if (picture != null) draw(canvas, picture, left, ghost.top, wide, ghost.height)
        canvas.restore()
        rect.set(left, ghost.top, left + wide, ghost.top + ghost.height)
        canvas.drawRoundRect(rect, 8 * dp, 8 * dp, stroke)
    }

    /** On the ruler, over the finger but never under it. */
    private fun note(canvas: Canvas, sight: Sight, note: String, shown: Shown) {
        val wide = text.measureText(note) + 16 * dp
        val left = (shown.finger - wide / 2).coerceIn(4 * dp, (sight.width - wide - 4 * dp).coerceAtLeast(4 * dp))
        val height = text.textSize + 10 * dp
        val top = 2 * dp
        fill.color = popover
        rect.set(left, top, left + wide, top + height)
        canvas.drawRoundRect(rect, height / 2, height / 2, fill)
        text.color = foreground
        canvas.drawText(note, left + 8 * dp, top + height / 2 + text.textSize * 0.36f, text)
    }
}
