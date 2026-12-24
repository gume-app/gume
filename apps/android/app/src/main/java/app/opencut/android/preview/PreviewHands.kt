package app.opencut.android.preview

import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.calculateCentroid
import androidx.compose.foundation.gestures.calculatePan
import androidx.compose.foundation.gestures.calculateRotation
import androidx.compose.foundation.gestures.calculateZoom
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.input.pointer.AwaitPointerEventScope
import androidx.compose.ui.input.pointer.PointerInputChange
import androidx.compose.ui.input.pointer.PointerInputScope
import app.opencut.android.Editor
import app.opencut.android.EditorUi
import app.opencut.android.FrameBox
import app.opencut.android.Item
import app.opencut.android.ItemKind
import app.opencut.android.Look
import app.opencut.android.Panel
import app.opencut.android.Select
import app.opencut.android.Shape
import app.opencut.android.panels.textPanelsReady
import app.opencut.android.patch
import kotlin.math.abs
import kotlin.math.atan2
import kotlin.math.sign

/** How far from a handle still takes it, in dp. */
private const val REACH = 24
/** From the edge of a box to its turning handle, in dp. */
private const val TURN_GAP = 28
/** Something less wide or high than this has its handles outside it, by up to [OUTSIDE], in dp. */
private const val SMALL = 64
private const val OUTSIDE = 10
/** How near things settle on a line, in dp. */
private const val SETTLE = 6
/** Two fingers turn a little without meaning to: from here on it counts, in degrees. */
private const val MEANT_TURN = 7f
/** And from here on they mean to resize. */
private const val MEANT_ZOOM = 0.04f
private const val DOUBLE_TAP = 300L

/** Something in the picture. */
internal sealed interface Subject {
    data class OfClip(val id: Long) : Subject
    data class OfItem(val kind: ItemKind, val id: Long) : Subject
}

internal sealed interface Handle {
    data object Body : Handle
    /** From the top left, clockwise. */
    data class Corner(val index: Int) : Handle
    /** From the top, clockwise. Shapes only. */
    data class Side(val index: Int) : Handle
    data object Turn : Handle
}

/** What the fingers are doing to the picture. */
internal data class Grab(val subject: Subject, val area: Area, val guides: Guides = Guides(), val note: String? = null)

/**
 * The picture under the fingers: a tap selects, one finger moves, two
 * resize and turn. What is held is shown where the finger has it at once;
 * the engine's picture follows as fast as it can be drawn.
 */
internal class PreviewHands(private val editor: Editor, private val ui: EditorUi, private val tick: () -> Unit) {
    /** The frame, in the view. */
    var frame = Rect.Zero
    var view = Size.Zero
    var dp = 1f
    /** With the keyboard up the handles aren't drawn, and nothing takes them. */
    var typing = false

    /** Stays for a moment after a drag, until the engine tells the new places. */
    var grab by mutableStateOf<Grab?>(null)
    var holding by mutableStateOf(false)
        private set

    // --- What is there ------------------------------------------------------

    private fun area(box: FrameBox) = Area(
        Offset(box.x.toFloat() * frame.width, box.y.toFloat() * frame.height),
        Size(box.width.toFloat() * frame.width, box.height.toFloat() * frame.height),
        box.rotation.toFloat(),
    )

    /** Everything in the picture, lowest first. */
    fun things(): List<Pair<Subject, Area>> {
        val boxes = editor.boxes
        return boxes.clips.map { Subject.OfClip(it.id) to area(it) } +
            boxes.captions.map { Subject.OfItem(ItemKind.Caption, it.id) to area(it) } +
            boxes.texts.map { Subject.OfItem(ItemKind.Text, it.id) to area(it) }
    }

    private fun item(subject: Subject.OfItem): Item? =
        editor.timeline.let { if (subject.kind == ItemKind.Text) it.texts else it.captions }.firstOrNull { it.id == subject.id }

    fun isSelected(subject: Subject): Boolean = when (subject) {
        is Subject.OfClip -> subject.id in editor.timeline.selection
        is Subject.OfItem -> item(subject)?.selected == true
    }

    /** Whether a text or caption is on its way over what the apps cover. */
    fun overCovered(): Boolean {
        val covered = editor.timeline.covered ?: return false
        val grab = grab?.takeIf { holding && it.subject is Subject.OfItem } ?: return false
        val half = grab.area.reach()
        val box = Rect(grab.area.center - half, grab.area.center + half)
        return covered.areas(frame.size).any(box::overlaps)
    }

    private fun locked(subject: Subject): Boolean =
        subject is Subject.OfClip && editor.timeline.clip(subject.id)?.let(editor.timeline::isLocked) != false

    private fun background(subject: Subject): Boolean = subject is Subject.OfClip && editor.timeline.main.any { it.id == subject.id }

    /** The one thing selected, if it is in the picture and can be changed. */
    fun held(): Pair<Subject, Area>? {
        if (editor.playing || editor.timeline.selectionSize != 1) return null
        return things().firstOrNull { isSelected(it.first) }?.takeIf { !locked(it.first) }
    }

    fun hasSides(subject: Subject): Boolean = subject is Subject.OfItem && item(subject)?.shape != null

    /** Where the turning handle is: below, or above where that is out of sight, or else inside. */
    fun turnHandle(area: Area): Offset {
        val (half, gap) = area.size.height / 2 to TURN_GAP * dp
        val places = listOf(half + gap, -half - gap, half - gap).map { area.spot(Offset(0f, it)) }
        val seen = Rect(Offset.Zero, view).deflate(10 * dp)
        return places.firstOrNull { seen.contains(it + frame.topLeft) } ?: places.last()
    }

    /**
     * Where each handle is, those drawn on top last. Those of something small
     * are a little outside it: on its corners they would hide a short word.
     */
    fun handles(subject: Subject, area: Area): List<Pair<Handle, Offset>> {
        val out = ((SMALL * dp - minOf(area.size.width, area.size.height)) / 2).coerceIn(0f, OUTSIDE * dp)
        val around = area.copy(size = Size(area.size.width + 2 * out, area.size.height + 2 * out))
        return buildList {
            add(Handle.Turn to turnHandle(area))
            if (hasSides(subject)) around.sides().forEachIndexed { index, at -> add(Handle.Side(index) to at) }
            around.corners().forEachIndexed { index, at -> add(Handle.Corner(index) to at) }
        }
    }

    /** The handle a finger at [spot] takes. Inside something small the middle stays free, to move it. */
    private fun handleAt(subject: Subject, area: Area, spot: Offset): Handle? {
        if (typing) return null
        val handles = handles(subject, area)
        val reach = if (area.contains(spot)) minOf(REACH * dp, minOf(area.size.width, area.size.height) / 4) else REACH * dp
        return handles.minByOrNull { (it.second - spot).getDistance() }?.takeIf { (it.second - spot).getDistance() <= reach }?.first
    }

    private fun thingAt(spot: Offset): Pair<Subject, Area>? = things().lastOrNull { (subject, area) ->
        area.contains(spot, if (subject is Subject.OfItem) 8 * dp else 0f)
    }

    // --- Taps -----------------------------------------------------------------

    private var tapped: Pair<Subject?, Long> = null to 0L

    private fun tap(spot: Offset, time: Long) {
        if (editor.playing) return editor.pause()
        val subject = thingAt(spot)?.first
        val again = subject != null && tapped.first == subject && time - tapped.second < DOUBLE_TAP
        tapped = subject to time
        when {
            again && subject is Subject.OfItem -> {
                val panel = if (item(subject)?.shape == null) Panel.TextEdit else Panel.Shapes
                if (panel in textPanelsReady) ui.open(panel)
            }
            subject != null -> select(subject)
            !ui.timeline.selecting && editor.timeline.selectionSize > 0 -> editor.selectNone()
        }
    }

    fun select(subject: Subject) {
        val mode = if (ui.timeline.selecting) Select.Toggle else Select.Only
        when (subject) {
            is Subject.OfClip -> editor.selectClip(subject.id, mode)
            is Subject.OfItem -> editor.selectItem(subject.kind, subject.id, mode)
        }
    }

    // --- Drags -----------------------------------------------------------------

    suspend fun follow(scope: PointerInputScope) = scope.awaitEachGesture {
        val down = awaitFirstDown()
        val began = down.position - frame.topLeft
        // A drag of nothing, that a second finger may still turn into something.
        var idle = false
        while (true) {
            val event = awaitPointerEvent()
            val pressed = event.changes.count { it.pressed }
            val change = event.changes.firstOrNull { it.id == down.id } ?: return@awaitEachGesture
            if (pressed == 0) {
                change.consume()
                if (!idle) tap(began, change.uptimeMillis)
                return@awaitEachGesture
            }
            val far = (change.position - down.position).getDistance() > viewConfiguration.touchSlop
            if (pressed == 1 && (idle || !far)) continue
            if (editor.playing || frame.isEmpty) return@awaitEachGesture
            val centroid = event.calculateCentroid(useCurrent = false).takeIf { it != Offset.Unspecified } ?: down.position
            val motion = begin(began, if (pressed > 1) centroid - frame.topLeft else null)
            if (motion == null) {
                if (pressed > 1) return@awaitEachGesture
                idle = true
                continue
            }
            event.changes.forEach { it.consume() }
            carry(motion, down)
            return@awaitEachGesture
        }
    }

    /** What to do with fingers put down at [spot], or around [centroid] when they are two. */
    private fun begin(spot: Offset, centroid: Offset?): Motion? {
        val held = held()
        if (centroid != null) {
            val (subject, area) = held ?: thingAt(centroid) ?: return null
            return start(subject, area, Handle.Body, centroid)
        }
        if (held != null) handleAt(held.first, held.second, spot)?.let { return start(held.first, held.second, it, spot) }
        val top = thingAt(spot)
        // Something selected can be dragged from under others, unless it is
        // what is behind them.
        val selected = things().lastOrNull { (subject, area) ->
            isSelected(subject) && area.contains(spot) && (top == null || area.surface <= top.second.surface)
        }
        val (subject, area) = selected ?: top ?: return null
        // The picture itself moves only once it is selected: it is under every touch.
        if (background(subject) && !isSelected(subject)) return null
        return start(subject, area, Handle.Body, spot)
    }

    private fun start(subject: Subject, area: Area, handle: Handle, spot: Offset): Motion? {
        if (locked(subject)) return null
        if (!isSelected(subject)) select(subject)
        return Motion(subject, area, handle, spot)
    }

    private suspend fun AwaitPointerEventScope.carry(motion: Motion, down: PointerInputChange) {
        holding = true
        try {
            while (true) {
                val event = awaitPointerEvent()
                if (event.changes.none { it.pressed }) break
                motion.pan += event.calculatePan()
                motion.zoom *= event.calculateZoom()
                motion.turn += event.calculateRotation()
                event.changes.firstOrNull { it.id == down.id }?.let { motion.spot = it.position - frame.topLeft }
                event.changes.forEach { it.consume() }
                motion.apply()
            }
        } finally {
            editor.endLive()
            holding = false
        }
    }

    /**
     * One drag of [subject]. Every step works out the whole change from how
     * things were at the start.
     */
    private inner class Motion(private val subject: Subject, private val area: Area, private val handle: Handle, private val from: Offset) {
        var pan = Offset.Zero
        var zoom = 1f
        var turn = 0f
        var spot = from

        private val look: Look = (subject as? Subject.OfClip)?.let { editor.timeline.clip(it.id)?.lookAt(editor.playhead) } ?: Look()
        private val item: Item? = (subject as? Subject.OfItem)?.let(::item)
        private val shape: Shape? = item?.shape
        /** Captions without a place of their own keep to their three. */
        private val stuck = item != null && item.anchor == null
        private val scale = item?.style?.scale ?: look.zoom
        private val rotation = item?.style?.rotation ?: look.rotation

        /** All that is selected and moves along, and where each was: for clips, their offset. */
        private val group: List<Pair<Subject, Offset>> = things().filter { isSelected(it.first) && !locked(it.first) }.mapNotNull { (one, area) ->
            when (one) {
                is Subject.OfClip -> editor.timeline.clip(one.id)?.lookAt(editor.playhead)?.offset?.let { one to Offset(it.first.toFloat(), it.second.toFloat()) }
                is Subject.OfItem -> if (item(one)?.anchor == null) null else one to Offset(area.center.x / frame.width, area.center.y / frame.height)
            }
        }
        /** Resizing and turning are for one thing at a time. */
        private val alone = editor.timeline.selectionSize == 1

        private var zooming = false
        private var turning = 0f
        private var turned = 0f
        private var pointed = direction(from)
        private var settled: Any? = null
        private var position = item?.style?.position

        private fun direction(spot: Offset) = (spot - area.center).let { Math.toDegrees(atan2(it.y, it.x).toDouble()).toFloat() }

        fun apply() = when (handle) {
            Handle.Body -> place()
            is Handle.Corner -> {
                val before = (from - area.center).getDistance().coerceAtLeast(1f)
                resize((spot - area.center).getDistance() / before)
            }
            is Handle.Side -> stretch(handle.index)
            Handle.Turn -> {
                val now = direction(spot)
                turned += turnBetween(pointed, now)
                pointed = now
                val to = settleTurn(rotation.toFloat() + turned)
                feel(to.takeIf { it % 45 == 0f })
                change(Offset.Zero, null, to)
                grab = Grab(subject, area.copy(rotation = area.rotation + to - rotation.toFloat()), note = degrees(to))
            }
        }

        /** A tick on settling on something else than before. */
        private fun feel(on: Any?) {
            if (on != null && on != settled) tick()
            settled = on
        }

        private fun limited(growth: Float): Float {
            val limits = editor.catalog.limits.let { if (item != null) it.textScale else it.zoom }
            return settleScale((scale.toFloat() * growth).coerceIn(limits.start.toFloat(), limits.endInclusive.toFloat()))
        }

        private fun grown(to: Float): Size = area.size * (to / scale.toFloat().coerceAtLeast(1e-3f))

        private fun resize(growth: Float) {
            val to = limited(growth)
            feel(to.takeIf { it == 1f })
            change(Offset.Zero, to, null)
            grab = Grab(subject, area.copy(size = grown(to)), note = percent(to))
        }

        /** One finger moves; with two it also grows and turns. */
        private fun place() {
            if (abs(zoom - 1) > MEANT_ZOOM) zooming = true
            if (turning == 0f && abs(turn) > MEANT_TURN) turning = sign(turn) * MEANT_TURN
            val to = if (alone && zooming) limited(zoom) else null
            val angle = if (alone && turning != 0f) settleTurn(rotation.toFloat() + turn - turning) else null
            val now = area.copy(size = to?.let(::grown) ?: area.size, rotation = area.rotation + (angle?.minus(rotation.toFloat()) ?: 0f))
            val note = angle?.let(::degrees) ?: to?.let(::percent)
            if (stuck) {
                third()
                change(Offset.Zero, to, angle)
                feel(position to angle?.takeIf { it % 45 == 0f })
                grab = Grab(subject, now, note = note ?: editor.catalog.positions.firstOrNull { it.value == position }?.label)
                return
            }
            // Fingers that only resize don't shift it.
            val still = pan.getDistance() < 3 * dp && (to != null || angle != null)
            val (center, guides) = if (still) area.center to Guides() else settle(area.center + pan, now.reach(), frame.size, SETTLE * dp)
            val on = listOfNotNull(guides.x, guides.y, angle?.takeIf { it % 45 == 0f }, to?.takeIf { it == 1f })
            feel(on.takeIf { it.isNotEmpty() })
            change(center - area.center, to, angle)
            grab = Grab(subject, now.copy(center = center), guides, note)
        }

        /** A caption goes to the top, the middle or the bottom. */
        private fun third() {
            val at = area.center.y + pan.y
            val to = when {
                at < frame.height / 3 -> "Top"
                at < frame.height * 2 / 3 -> "Middle"
                else -> "Bottom"
            }
            if (to == position) return
            position = to
            editor.setStyle(patch("position" to to), live = true)
        }

        /** Moves everything by [by], and resizes and turns [subject]. */
        private fun change(by: Offset, scale: Float?, rotation: Float?) {
            val shift = Offset(by.x / frame.width, by.y / frame.height)
            for ((one, was) in group) {
                val at = was + shift
                when (one) {
                    is Subject.OfClip -> {
                        val look = patch("offset" to (at.x.toDouble() to at.y.toDouble()))
                        if (one == subject) {
                            scale?.let { look.put("zoom", it.toDouble()) }
                            rotation?.let { look.put("rotation", it.toDouble()) }
                        }
                        editor.setLook(one.id, look, live = true)
                    }
                    // Its center as seen: text at rest is kept inside the
                    // frame, and must not jump when it is resized.
                    is Subject.OfItem -> editor.placeItem(one.kind, one.id, at.x.toDouble(), at.y.toDouble(), live = true)
                }
            }
            if (subject is Subject.OfItem && (scale != null || rotation != null)) {
                val style = patch()
                scale?.let { style.put("scale", it.toDouble()) }
                rotation?.let { style.put("rotation", it.toDouble()) }
                editor.setStyle(style, live = true)
            }
        }

        /** A side of a shape. The other goes along, so its middle stays. */
        private fun stretch(side: Int) {
            val shape = shape ?: return
            val (now, before) = area.local(spot) to area.local(from)
            val least = editor.catalog.limits.shapeSide
            val unit = scale * frame.height
            val across = if (side % 2 == 1) 2 * (abs(now.x) - abs(before.x)) / unit else 0.0
            val down = if (side % 2 == 0) 2 * (abs(now.y) - abs(before.y)) / unit else 0.0
            val width = (shape.width + across).coerceIn(least)
            val height = (shape.height + down).coerceIn(least)
            editor.setShape(patch("width" to width, "height" to height), live = true)
            val size = Size(
                area.size.width + ((width - shape.width) * unit).toFloat(),
                area.size.height + ((height - shape.height) * unit).toFloat(),
            )
            grab = Grab(subject, area.copy(size = size))
        }
    }

    private fun percent(value: Float) = app.opencut.android.ui.percent(value)
    private fun degrees(value: Float) = "${Math.round(value)}°"
}
