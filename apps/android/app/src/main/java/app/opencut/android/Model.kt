package app.opencut.android

import android.net.Uri
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import org.json.JSONArray
import org.json.JSONObject

// The engine's state and catalog as Kotlin data. What the engine leaves out
// of its JSON is at the defaults written here, which are the engine's own
// (a Rust test in session/tests.rs keeps the two alike). See PROTOCOL.md.

/** The timeline as the engine reports it after every command. */
data class Timeline(
    val revision: Long = 0,
    /** Changes with the edit itself, not with the selection. */
    val edits: Long = 0,
    val duration: Double = 0.0,
    val width: Int = 1920,
    val height: Int = 1080,
    val frameRate: Double = 30.0,
    val aspect: String = "Original",
    val masterVolume: Double = 1.0,
    /** The clip that controls act on: the last of [selection]. */
    val selected: Long? = null,
    val selection: List<Long> = emptyList(),
    val canUndo: Boolean = false,
    val canRedo: Boolean = false,
    val canPaste: Boolean = false,
    val dirty: Boolean = false,
    val mainTrack: Track = Track(),
    val main: List<Clip> = emptyList(),
    /** Bottom first: draw overlays in reverse. */
    val lanes: List<Lane> = emptyList(),
    val captions: List<Item> = emptyList(),
    val texts: List<Item> = emptyList(),
    val media: List<Media> = emptyList(),
    /** What TikTok, Reels and Shorts lay over the picture; null unless the frame is tall. */
    val covered: Covered? = null,
    val error: String? = null,
) {
    /** Width over height, of the frame. */
    val ratio: Float get() = width.toFloat() / height.coerceAtLeast(1)

    /** The same of a clip's picture, as cropped. Null for a sound. */
    fun ratioOf(clip: Clip): Float? {
        val media = mediaOf(clip)?.takeIf { it.width > 0 && it.height > 0 } ?: return null
        val crop = clip.look.crop
        return (media.width * (1 - crop.left - crop.right) / (media.height * (1 - crop.top - crop.bottom))).toFloat()
    }

    /** Main-track clips of another shape than the frame: they leave bars, or lose their sides. */
    val misfits: List<Clip>
        get() = main.filter { clip -> ratioOf(clip)?.let { it / ratio !in 0.97f..1.03f } ?: false }

    val allClips: List<Clip> get() = main + lanes.flatMap { it.clips }
    val selectedClip: Clip? get() = clip(selected)
    val selectedClips: List<Clip> get() = allClips.filter { it.id in selection }
    val selectedCaption: Item? get() = captions.firstOrNull { it.selected }
    val selectedText: Item? get() = texts.firstOrNull { it.selected }
    /** Every selected caption, text and shape. */
    val selectedItems: List<Item> get() = (captions + texts).filter { it.selected }
    /** Whether something selected has its row above or below the main track. */
    val hasSelectionOffMain: Boolean get() = selectedItems.isNotEmpty() || selection.any { id -> main.none { it.id == id } }
    /** Whether there is nothing on it yet. */
    val isEmpty: Boolean get() = main.isEmpty() && lanes.isEmpty() && texts.isEmpty() && captions.isEmpty()
    /** How many things are selected, of any kind. */
    val selectionSize: Int get() = selection.size + selectedItems.size

    fun clip(id: Long?): Clip? = if (id == null) null else allClips.firstOrNull { it.id == id }
    fun mediaOf(clip: Clip): Media? = media.firstOrNull { it.id == clip.media }
    fun laneOf(clip: Clip): Lane? = lanes.firstOrNull { lane -> lane.clips.any { it.id == clip.id } }
    fun isOnMain(clip: Clip): Boolean = main.any { it.id == clip.id }
    /** Whether edits to this clip do nothing because its track is locked. */
    fun isLocked(clip: Clip): Boolean = laneOf(clip)?.locked ?: mainTrack.locked
    /** The main clip before the cut nearest to [time]; null when there is no cut. */
    fun clipBeforeCut(time: Double): Clip? = main.dropLast(1).minByOrNull { kotlin.math.abs(it.end - time) }
    fun clipAt(time: Double): Clip? = main.firstOrNull { time >= it.start && time < it.end }

    /** A style field shared by every selected text and caption, or null when they differ. */
    fun <T> sharedStyle(field: (CaptionStyle) -> T): T? = selectedItems.map { field(it.style) }.distinct().singleOrNull()

    /** Every beat shown, in timeline seconds: places to snap to. */
    val beatTimes: List<Double> get() = allClips.flatMap { clip -> clip.beats.map { clip.start + it } }.sorted()
}

/** Parts of the frame, in fractions of it: at the top, at the bottom, and a column on the right. */
data class Covered(
    val top: Float,
    val bottom: Float,
    /** Where the column starts across, and its top and bottom. */
    val side: Triple<Float, Float, Float>,
) {
    /** The three of them in a frame of this [size]. */
    fun areas(size: Size): List<Rect> {
        val (from, high, low) = side
        return listOf(
            Rect(0f, 0f, size.width, top * size.height),
            Rect(0f, (1 - bottom) * size.height, size.width, size.height),
            Rect(from * size.width, high * size.height, size.width, low * size.height),
        )
    }
}

/** What the main track has besides its clips. Its id in commands is 0. */
data class Track(
    val id: Long = MAIN_TRACK,
    /** Empty until the user names it. */
    val name: String = "",
    val hidden: Boolean = false,
    val muted: Boolean = false,
    val locked: Boolean = false,
    val volume: Double = 1.0,
)

const val MAIN_TRACK = 0L

data class Lane(
    val id: Long,
    /** "overlay" or "audio". */
    val kind: String,
    val muted: Boolean,
    val duck: Boolean,
    val clips: List<Clip>,
    val name: String = "",
    val hidden: Boolean = false,
    val locked: Boolean = false,
    val volume: Double = 1.0,
)

/** The sound of a clip whose speed is only the picture's: it plays forwards at normal pace. */
data class OwnSound(
    /** Seconds into the clip when it starts. */
    val offset: Double,
    val duration: Double,
    /** Where in the file it starts. */
    val sourceStart: Double,
)

data class Clip(
    val id: Long,
    val media: Long,
    val name: String,
    val start: Double,
    val duration: Double,
    val sourceStart: Double,
    val speed: Double,
    /** Its own; [volumeAt] says what is heard with keyframes. */
    val volume: Double,
    val fadeIn: Double,
    val fadeOut: Double,
    val fill: Boolean = false,
    val hasVideo: Boolean = true,
    val hasAudio: Boolean = true,
    /** Kind of the transition into the next clip. */
    val transition: String? = null,
    val transitionDuration: Double = 0.0,
    /** A photo or freeze frame: speed and reverse mean nothing to it. */
    val held: Boolean = false,
    val frozen: Boolean = false,
    val reversed: Boolean = false,
    val canDetachAudio: Boolean = false,
    /** It has a moving picture and a sound, so its speed can be the picture's alone. */
    val canSpeedPictureOnly: Boolean = false,
    val pictureSpeedOnly: Boolean = false,
    /** Only then, and null when all of the clip is silent. */
    val ownSound: OwnSound? = null,
    /** What is heard goes with what is seen. */
    val soundInStep: Boolean = true,
    /** Its own; [lookAt] says what is shown with keyframes. */
    val look: Look = Look(),
    val effects: List<Effect> = emptyList(),
    val animations: Animations = Animations(),
    /** By property, in seconds from the clip's start. Some may be outside the clip after a trim. */
    val keyframes: Map<String, List<Keyframe>> = emptyMap(),
    /** Those of any property inside the clip. */
    val keyframeTimes: List<Double> = emptyList(),
    /** Main track only. */
    val background: Background = Background.Black,
    val sound: Sound = Sound(),
    /** Its loudness is being measured. */
    val measuring: Boolean = false,
    /** Seconds from the clip's start; empty unless shown. */
    val beats: List<Double> = emptyList(),
    val findingBeats: Boolean = false,
    /** They are shown for its file, or looked for, even if none falls in the clip. */
    val beatsShown: Boolean = false,
    /** Overlays only: size in the frame, and center. */
    val scale: Double = 1.0,
    val position: Pair<Double, Double> = 0.5 to 0.5,
) {
    val end get() = start + duration

    /** Timeline [time] as seconds into the clip, held at its ends. */
    fun into(time: Double): Double = (time - start).coerceIn(0.0, duration)

    /** Seconds into the media file shown at timeline [time]. */
    fun sourceTime(time: Double): Double = when {
        frozen -> sourceStart
        reversed -> sourceStart + (duration - into(time)) * speed
        else -> sourceStart + into(time) * speed
    }

    /** Only the picture is left: the sound, at its own pace, is over before the clip or starts after it. */
    val soundIsOver: Boolean get() = pictureSpeedOnly && ownSound == null

    /** Seconds into the clip when its sound starts and is over. */
    val soundStart: Double get() = ownSound?.offset ?: 0.0
    val soundEnd: Double get() = ownSound?.let { it.offset + it.duration } ?: duration

    /** Media seconds the sound goes through in one second of the timeline. */
    val soundSpeed: Double get() = if (pictureSpeedOnly) 1.0 else speed

    /** Seconds into the media file heard [into] seconds after the clip starts, between [soundStart] and [soundEnd]. */
    fun soundSource(into: Double): Double = ownSound?.let { it.sourceStart + into - it.offset } ?: sourceTime(start + into)

    /** The look shown at timeline [time], keyframes included. */
    fun lookAt(time: Double): Look = look.copy(
        zoom = value("Zoom", time)?.first ?: look.zoom,
        offset = value("Offset", time) ?: look.offset,
        rotation = value("Rotation", time)?.first ?: look.rotation,
        opacity = value("Opacity", time)?.first ?: look.opacity,
    )

    /** The volume at timeline [time], keyframes included. */
    fun volumeAt(time: Double): Double = value("Volume", time)?.first ?: volume

    fun isKeyframed(property: String): Boolean = !keyframes[property].isNullOrEmpty()

    /** Whether there is a keyframe at timeline [time]: a filled diamond. Null is any property. */
    fun hasKeyframe(property: String?, time: Double): Boolean = keyframeAt(property, time) != null

    fun keyframeAt(property: String?, time: Double): Keyframe? {
        val at = into(time)
        val keys = if (property == null) keyframes.values.flatten() else keyframes[property].orEmpty()
        return keys.firstOrNull { kotlin.math.abs(it.time - at) < SAME_TIME }
    }

    /** As `Curve::value_at` in the engine: held outside, eased in between. */
    private fun value(property: String, time: Double): Pair<Double, Double>? {
        val keys = keyframes[property].orEmpty()
        if (keys.isEmpty()) return null
        val at = into(time)
        val next = keys.indexOfFirst { it.time > at }
        if (next == 0) return keys.first().value
        if (next < 0) return keys.last().value
        val (before, after) = keys[next - 1] to keys[next]
        val t = ease(before.easing, (at - before.time) / (after.time - before.time))
        return Pair(
            before.value.first + (after.value.first - before.value.first) * t,
            before.value.second + (after.value.second - before.value.second) * t,
        )
    }
}

/** Keyframes closer than this are the same one. */
private const val SAME_TIME = 0.01

private fun ease(easing: String, t: Double): Double = when (easing) {
    "EaseIn" -> t * t
    "EaseOut" -> t * (2 - t)
    "EaseBoth" -> t * t * (3 - 2 * t)
    else -> t
}

/** [value] is a pair for "Offset"; the others use only its first part. */
data class Keyframe(val time: Double, val value: Pair<Double, Double>, val easing: String)

data class Look(
    val zoom: Double = 1.0,
    /** How far the center moved, in frame widths and heights. */
    val offset: Pair<Double, Double> = 0.0 to 0.0,
    /** Degrees clockwise. */
    val rotation: Double = 0.0,
    val flipH: Boolean = false,
    val flipV: Boolean = false,
    val opacity: Double = 1.0,
    val color: ColorAdjust = ColorAdjust(),
    val key: ChromaKey? = null,
    val filter: Filter? = null,
    val crop: Crop = Crop(),
    val mask: Mask? = null,
    val blend: String = "Normal",
    /** Only the people stay, when there is one. */
    val cutout: Cutout? = null,
)

/** How the background is removed. */
data class Cutout(
    val quality: String = FAST,
    /** -1 (tighter) to 1 (looser). */
    val edge: Double = 0.0,
    val softness: Double = 0.3,
) {
    companion object {
        /** Part of the app, and what the preview always uses. */
        const val FAST = "Fast"
        /** Downloaded once, for exports. */
        const val FINE = "Fine"
    }
}

/** Each -1 to 1, but for fade and vignette, 0 to 1. */
data class ColorAdjust(
    val brightness: Double = 0.0,
    val contrast: Double = 0.0,
    val saturation: Double = 0.0,
    val temperature: Double = 0.0,
    val fade: Double = 0.0,
    val vignette: Double = 0.0,
    val hue: Double = 0.0,
    val highlights: Double = 0.0,
    val shadows: Double = 0.0,
    val tint: Double = 0.0,
)

/** Fractions cut off each side; at least 5 % stays. */
data class Crop(val left: Double = 0.0, val right: Double = 0.0, val top: Double = 0.0, val bottom: Double = 0.0)

data class Mask(
    val shape: String = "Circle",
    /** In picture widths and heights. */
    val center: Pair<Double, Double> = 0.5 to 0.5,
    /** In the picture's shorter side. */
    val size: Pair<Double, Double> = 0.6 to 0.6,
    val rotation: Double = 0.0,
    val feather: Double = 0.0,
    val invert: Boolean = false,
    /** Rectangle only. */
    val corner: Double = 0.0,
)

/** [color] is "Green" or "Blue". */
data class ChromaKey(val color: String, val strength: Double)

data class Filter(val kind: String, val strength: Double)

data class Effect(val kind: String, val intensity: Double = 0.5)

data class Animation(val kind: String, val duration: Double)

data class Animations(val enter: Animation? = null, val exit: Animation? = null, val repeat: Animation? = null)

/** What is behind a main-track picture that doesn't fill the frame. */
sealed interface Background {
    data object Black : Background
    data class Color(val rgb: Int) : Background
    /** 0 to 1. */
    data class Blur(val amount: Double) : Background
}

data class Sound(
    /** -1 (left) to 1 (right). */
    val pan: Double = 0.0,
    /** Noise reduction, 0 to 1. */
    val denoise: Double = 0.0,
    /** Even loudness; set it with `Editor.setNormalized`. */
    val normalize: Boolean = false,
    val normalizeGain: Double = 1.0,
    val equalizer: String = "Flat",
    val voice: String = "None",
)

/** A caption, a text or a shape. */
data class Item(
    val kind: ItemKind,
    val id: Long,
    val start: Double,
    val end: Double,
    val text: String,
    val selected: Boolean,
    val color: Long,
    val bold: Boolean,
    /** What to call it on the timeline: its text, or a shape's name. */
    val title: String = text,
    val style: CaptionStyle = CaptionStyle(),
    /** Center in the frame. Null for captions that sit at `style.position`: those not made in a tall frame. */
    val anchor: Pair<Double, Double>? = null,
    val shape: Shape? = null,
)

/** Colors are 0xRRGGBB. Lengths of the text itself are in text sizes. */
data class CaptionStyle(
    val fontSize: Double = 32.0,
    val color: Int = 0xFFFFFF,
    val bold: Boolean = false,
    val italic: Boolean = false,
    val background: Boolean = true,
    val position: String = "Bottom",
    /** Empty for the app's own. */
    val fontFamily: String = "",
    val uppercase: Boolean = false,
    val letterSpacing: Double = 0.0,
    val lineSpacing: Double = 1.0,
    val align: String = "Center",
    val wrapWidth: Double = 1.0,
    val strokeWidth: Double = 0.0,
    val strokeColor: Int = 0x000000,
    val shadow: Boolean = false,
    val shadowColor: Int = 0x000000,
    val shadowDistance: Double = 0.08,
    val shadowAngle: Double = 45.0,
    val shadowBlur: Double = 0.1,
    val shadowOpacity: Double = 0.7,
    val backgroundColor: Int = 0x000000,
    val backgroundOpacity: Double = 0.7,
    val backgroundRounding: Double = 0.0,
    val backgroundPadding: Double = 0.0,
    val opacity: Double = 1.0,
    val rotation: Double = 0.0,
    val scale: Double = 1.0,
    val highlight: String = "None",
    val highlightColor: Int = 0xFFD60A,
    val animation: TextAnimation = TextAnimation(),
)

data class TextAnimation(
    val enter: String = "None",
    val enterLength: Double = 0.5,
    val exit: String = "None",
    val exitLength: Double = 0.5,
    val repeat: String = "None",
    val repeatLength: Double = 1.0,
)

/** Sizes are in frame heights. */
data class Shape(
    val kind: String,
    val width: Double,
    val height: Double,
    /** Null leaves only the outline. */
    val fill: Int?,
    val strokeColor: Int,
    val strokeWidth: Double,
)

data class Media(
    val id: Long,
    val name: String,
    val duration: Double,
    val hasVideo: Boolean,
    val hasAudio: Boolean,
    val path: String = "",
    val width: Int = 0,
    val height: Int = 0,
    /** A photo. */
    val still: Boolean = false,
    /** Its file is gone: offer `Editor.relink`. */
    val missing: Boolean = false,
    /** Some clip is cut from it. */
    val used: Boolean = false,
)

/** Something to drag on the preview: center and size in fractions of the frame, turned clockwise. */
data class FrameBox(val id: Long, val x: Double, val y: Double, val width: Double, val height: Double, val rotation: Double)

/** What the preview shows, lowest first. */
data class FrameBoxes(
    val clips: List<FrameBox> = emptyList(),
    val captions: List<FrameBox> = emptyList(),
    val texts: List<FrameBox> = emptyList(),
)

// --- Catalog -------------------------------------------------------------

/** One choice: the engine's name for it, and what to show. */
data class Choice(val value: String, val label: String)

/** A ready-made look, with the style it gives. */
data class StyleChoice(val value: String, val label: String, val style: CaptionStyle)

data class AspectChoice(val value: String, val label: String, val hint: String) {
    /** "16:9" as a number; null for "Original". */
    val ratio: Float?
        get() = value.split(':').mapNotNull(String::toFloatOrNull).takeIf { it.size == 2 }?.let { (width, height) -> width / height }
}

data class QualityChoice(val value: String, val label: String, val megabytes: Int, val downloaded: Boolean)

data class FormatChoice(
    val value: String,
    val label: String,
    val extension: String,
    val hasSound: Boolean,
    val hasPicture: Boolean,
)

/** Every choice the engine offers, with translated labels. */
data class Catalog(
    val transitions: List<Choice> = emptyList(),
    val blendModes: List<Choice> = emptyList(),
    val masks: List<Choice> = emptyList(),
    val filters: List<Choice> = emptyList(),
    val keyColors: List<Choice> = emptyList(),
    val effects: List<Choice> = emptyList(),
    val animations: List<Choice> = emptyList(),
    val loops: List<Choice> = emptyList(),
    val equalizers: List<Choice> = emptyList(),
    val voices: List<Choice> = emptyList(),
    val properties: List<Choice> = emptyList(),
    val easings: List<Choice> = emptyList(),
    val shapes: List<Choice> = emptyList(),
    val textLooks: List<StyleChoice> = emptyList(),
    val captionTemplates: List<StyleChoice> = emptyList(),
    val highlights: List<Choice> = emptyList(),
    val textMotions: List<Choice> = emptyList(),
    val textLoops: List<Choice> = emptyList(),
    val aligns: List<Choice> = emptyList(),
    val positions: List<Choice> = emptyList(),
    val fonts: List<Choice> = emptyList(),
    val aspects: List<AspectChoice> = emptyList(),
    val languages: List<Choice> = emptyList(),
    val captionQualities: List<QualityChoice> = emptyList(),
    val cutoutQualities: List<QualityChoice> = emptyList(),
    /** Only those this phone can write. */
    val formats: List<FormatChoice> = emptyList(),
    val resolutions: List<Choice> = emptyList(),
    val exportQualities: List<Choice> = emptyList(),
    /** Null keeps the video's own. */
    val frameRates: List<Int?> = emptyList(),
    val gifSizes: List<Choice> = emptyList(),
    val gifFrameRates: List<Int> = emptyList(),
    /** Null follows the quality. */
    val videoBitRates: List<Int?> = emptyList(),
    val audioBitRates: List<Int> = emptyList(),
    val textColors: List<Int> = emptyList(),
    val limits: Limits = Limits(),
) {
    val loaded: Boolean get() = transitions.isNotEmpty()

    /** What to call an item on the timeline: a shape without words by its kind, in the phone's language. */
    fun title(item: Item): String {
        val kind = item.shape?.kind?.takeIf { item.text.isBlank() }
        return shapes.firstOrNull { it.value == kind }?.label ?: item.title
    }
}

data class Limits(
    val speed: ClosedFloatingPointRange<Double> = 0.25..4.0,
    val volume: ClosedFloatingPointRange<Double> = 0.0..2.0,
    val fade: ClosedFloatingPointRange<Double> = 0.0..10.0,
    val transition: ClosedFloatingPointRange<Double> = 0.1..3.0,
    val zoom: ClosedFloatingPointRange<Double> = 0.1..5.0,
    val animation: ClosedFloatingPointRange<Double> = 0.1..10.0,
    val overlayScale: ClosedFloatingPointRange<Double> = 0.1..1.0,
    val fontSize: ClosedFloatingPointRange<Double> = 12.0..96.0,
    val textScale: ClosedFloatingPointRange<Double> = 0.1..5.0,
    val wrapWidth: ClosedFloatingPointRange<Double> = 0.1..1.0,
    val letterSpacing: ClosedFloatingPointRange<Double> = -0.2..2.0,
    val lineSpacing: ClosedFloatingPointRange<Double> = 0.5..3.0,
    val strokeWidth: ClosedFloatingPointRange<Double> = 0.0..0.3,
    val backgroundPadding: ClosedFloatingPointRange<Double> = 0.0..2.0,
    val textMotion: ClosedFloatingPointRange<Double> = 0.1..5.0,
    val shapeSide: ClosedFloatingPointRange<Double> = 0.005..4.0,
    val shapeStroke: ClosedFloatingPointRange<Double> = 0.0..0.1,
    val cutoutEdge: ClosedFloatingPointRange<Double> = -1.0..1.0,
    val cutoutSoftness: ClosedFloatingPointRange<Double> = 0.0..1.0,
)

// --- Jobs and options ----------------------------------------------------

data class ExportJob(val progress: Float, val done: Boolean, val error: String?, val path: String)

/** How an export ended. */
sealed interface Exported {
    class Saved(val uri: Uri, val format: String) : Exported
    /** It is made; only copying it to the gallery failed. */
    data object NotSaved : Exported
    class Failed(val why: String) : Exported
}

data class ModelJob(val quality: String, val progress: Float, val done: Boolean, val error: String?)

data class CaptionsStatus(
    /** starting, downloading, reading or listening. */
    val stage: String,
    val progress: Float,
    val done: Boolean,
    val error: String?,
    /** How many captions were written. */
    val count: Int = 0,
)

/** What runs in the background; null when there is none. Finished ones stay until `Editor.clear`. */
data class Jobs(
    val export: ExportJob? = null,
    val captions: CaptionsStatus? = null,
    /** For captions. */
    val model: ModelJob? = null,
    /** For the fine background removal. */
    val cutoutModel: ModelJob? = null,
    /** Something is still running. */
    val busy: Boolean = false,
)

data class ExportOptions(
    val format: String = "Mp4",
    val resolution: String = "P1080",
    val frameRate: Int? = null,
    val quality: String = "Recommended",
    val videoBitRate: Int? = null,
    val audioBitRate: Int = 192_000,
    val gifSize: String = "Medium",
    val gifFrameRate: Int = 15,
    /** Timeline seconds; null is everything. A "Png" is the frame at the start. */
    val range: ClosedFloatingPointRange<Double>? = null,
)

data class Estimate(
    val bytes: Long,
    val width: Int,
    val height: Int,
    val frameRate: Int,
    /** The export fails until the fine background removal is downloaded, or not asked for. */
    val needsFineModel: Boolean = false,
)

data class CaptionOptions(
    val quality: String = "Fast",
    /** From the catalog; "auto" listens for it. */
    val language: String = "auto",
    /** "all", "main", or the id of a clip or track. */
    val source: String = "all",
)

data class VoiceOver(val seconds: Double, val level: Float)

enum class Edge(val key: String) { Start("start"), End("end") }

enum class ItemKind(val key: String) { Caption("caption"), Text("text") }

enum class Select(val key: String) { Only("only"), Toggle("toggle"), Range("range") }

/** Where a clip goes. */
sealed interface Place {
    /** On the main track, between the clips there. */
    data object Main : Place
    /** Before this one of the other main-track clips, however long the clip is. */
    data class At(val index: Int) : Place
    /** After the last main-track clip. */
    data object End : Place
    data class Lane(val id: Long) : Place
    /** A lane of its own, at this place in `Timeline.lanes`. */
    data class NewLane(val index: Int) : Place

    fun toJson(): Any = when (this) {
        Main -> "main"
        End -> "end"
        is At -> patch("at" to index)
        is Lane -> patch("lane" to id)
        is NewLane -> patch("new_lane" to index)
    }
}

/** A partial object to send: pairs become [x, y], and null takes something away. */
fun patch(vararg fields: Pair<String, Any?>): JSONObject =
    JSONObject().apply { for ((key, value) in fields) put(key, json(value)) }

internal fun json(value: Any?): Any = when (value) {
    null -> JSONObject.NULL
    is Pair<*, *> -> JSONArray().put(json(value.first)).put(json(value.second))
    is Collection<*> -> JSONArray().apply { value.forEach { put(json(it)) } }
    is Effect -> patch("kind" to value.kind, "intensity" to value.intensity)
    is Animation -> patch("kind" to value.kind, "duration" to value.duration)
    is Background -> when (value) {
        Background.Black -> "Black"
        is Background.Color -> patch("Color" to (value.rgb and 0xFFFFFF))
        is Background.Blur -> patch("Blur" to value.amount)
    }
    // JSON has no such numbers, and org.json would throw.
    is Double -> if (value.isFinite()) value else 0.0
    is Float -> if (value.isFinite()) value.toDouble() else 0.0
    else -> value
}

// --- Reading JSON --------------------------------------------------------

private fun <T> JSONArray?.map(transform: (JSONObject) -> T): List<T> =
    if (this == null) emptyList() else (0 until length()).map { transform(getJSONObject(it)) }

private fun JSONArray?.doubles(): List<Double> =
    if (this == null) emptyList() else (0 until length()).map { getDouble(it) }

private fun JSONArray?.ints(): List<Int?> =
    if (this == null) emptyList() else (0 until length()).map { if (isNull(it)) null else getInt(it) }

private fun JSONObject.child(name: String): JSONObject = optJSONObject(name) ?: JSONObject()

private fun JSONObject.pair(name: String, default: Pair<Double, Double>): Pair<Double, Double> =
    optJSONArray(name)?.let { it.getDouble(0) to it.getDouble(1) } ?: default

private fun JSONObject.text(name: String): String? = if (isNull(name)) null else getString(name)

private fun track(o: JSONObject) = Track(
    id = o.optLong("id", MAIN_TRACK),
    name = o.optString("name"),
    hidden = o.optBoolean("hidden"),
    muted = o.optBoolean("muted"),
    locked = o.optBoolean("locked"),
    volume = o.optDouble("volume", 1.0),
)

private fun look(o: JSONObject): Look {
    val d = Look()
    return Look(
        zoom = o.optDouble("zoom", d.zoom),
        offset = o.pair("offset", d.offset),
        rotation = o.optDouble("rotation", d.rotation),
        flipH = o.optBoolean("flip_h", d.flipH),
        flipV = o.optBoolean("flip_v", d.flipV),
        opacity = o.optDouble("opacity", d.opacity),
        color = o.child("color").let { c ->
            ColorAdjust(
                brightness = c.optDouble("brightness", 0.0),
                contrast = c.optDouble("contrast", 0.0),
                saturation = c.optDouble("saturation", 0.0),
                temperature = c.optDouble("temperature", 0.0),
                fade = c.optDouble("fade", 0.0),
                vignette = c.optDouble("vignette", 0.0),
                hue = c.optDouble("hue", 0.0),
                highlights = c.optDouble("highlights", 0.0),
                shadows = c.optDouble("shadows", 0.0),
                tint = c.optDouble("tint", 0.0),
            )
        },
        key = o.optJSONObject("key")?.let { ChromaKey(it.getString("color"), it.getDouble("strength")) },
        filter = o.optJSONObject("filter")?.let { Filter(it.getString("kind"), it.getDouble("strength")) },
        crop = o.child("crop").let {
            Crop(it.optDouble("left", 0.0), it.optDouble("right", 0.0), it.optDouble("top", 0.0), it.optDouble("bottom", 0.0))
        },
        mask = o.optJSONObject("mask")?.let { m ->
            val whole = Mask()
            Mask(
                shape = m.optString("shape", whole.shape),
                center = m.pair("center", whole.center),
                size = m.pair("size", whole.size),
                rotation = m.optDouble("rotation", whole.rotation),
                feather = m.optDouble("feather", whole.feather),
                invert = m.optBoolean("invert", whole.invert),
                corner = m.optDouble("corner", whole.corner),
            )
        },
        blend = o.optString("blend", d.blend),
        cutout = o.optJSONObject("cutout")?.let {
            val whole = Cutout()
            Cutout(it.optString("quality", whole.quality), it.optDouble("edge", whole.edge), it.optDouble("softness", whole.softness))
        },
    )
}

private fun animation(o: JSONObject?): Animation? = o?.let { Animation(it.getString("kind"), it.getDouble("duration")) }

private fun background(value: Any?): Background = when {
    value !is JSONObject -> Background.Black
    value.has("Color") -> Background.Color(value.getInt("Color"))
    value.has("Blur") -> Background.Blur(value.getDouble("Blur"))
    else -> Background.Black
}

/** The engine writes a property's curve under its name in lower case. */
private fun keyframes(o: JSONObject): Map<String, List<Keyframe>> = o.keys().asSequence().associate { name ->
    name.replaceFirstChar(Char::uppercase) to o.optJSONArray(name).map { key ->
        val pair = key.optJSONArray("value")
        Keyframe(
            time = key.getDouble("time"),
            value = if (pair != null) pair.getDouble(0) to pair.getDouble(1) else key.getDouble("value") to 0.0,
            easing = key.optString("easing", "Linear"),
        )
    }
}

private fun clip(o: JSONObject): Clip {
    val pictureSpeed = o.optJSONObject("picture_speed")
    val sound = o.child("sound")
    val transition = o.optJSONObject("transition")
    return Clip(
        id = o.getLong("id"),
        media = o.getLong("media"),
        name = o.optString("name"),
        start = o.getDouble("start"),
        duration = o.getDouble("duration"),
        sourceStart = o.optDouble("source_start", 0.0),
        speed = o.optDouble("speed", 1.0),
        volume = o.optDouble("volume", 1.0),
        fadeIn = o.optDouble("fade_in", 0.0),
        fadeOut = o.optDouble("fade_out", 0.0),
        fill = o.optBoolean("fill", false),
        hasVideo = o.optBoolean("has_video", true),
        hasAudio = o.optBoolean("has_audio", true),
        transition = transition?.optString("kind"),
        transitionDuration = transition?.optDouble("duration", 0.0) ?: 0.0,
        held = o.optBoolean("held"),
        frozen = o.optBoolean("frozen"),
        reversed = o.optBoolean("reversed"),
        canDetachAudio = o.optBoolean("can_detach_audio"),
        canSpeedPictureOnly = o.optBoolean("can_speed_picture_only"),
        pictureSpeedOnly = pictureSpeed != null,
        soundInStep = pictureSpeed?.optBoolean("in_step", true) ?: true,
        ownSound = pictureSpeed?.optJSONObject("heard")?.let {
            OwnSound(it.getDouble("offset"), it.getDouble("duration"), it.getDouble("source_start"))
        },
        look = look(o.child("look")),
        effects = o.optJSONArray("effects").map { Effect(it.getString("kind"), it.getDouble("intensity")) },
        animations = o.child("animations").let {
            Animations(animation(it.optJSONObject("enter")), animation(it.optJSONObject("exit")), animation(it.optJSONObject("repeat")))
        },
        keyframes = keyframes(o.child("keyframes")),
        keyframeTimes = o.optJSONArray("keyframe_times").doubles(),
        background = background(o.opt("background")),
        sound = Sound(
            pan = sound.optDouble("pan", 0.0),
            denoise = sound.optDouble("denoise", 0.0),
            normalize = sound.optBoolean("normalize"),
            normalizeGain = sound.optDouble("normalize_gain", 1.0),
            equalizer = sound.optString("equalizer", "Flat"),
            voice = sound.optString("voice", "None"),
        ),
        measuring = o.optBoolean("measuring"),
        beats = o.optJSONArray("beats").doubles(),
        findingBeats = o.optBoolean("finding_beats"),
        beatsShown = o.optBoolean("beats_shown"),
        scale = o.optDouble("scale", 1.0),
        position = o.pair("position", 0.5 to 0.5),
    )
}

private fun style(o: JSONObject): CaptionStyle {
    val d = CaptionStyle()
    val motion = o.child("animation")
    return CaptionStyle(
        fontSize = o.optDouble("font_size", d.fontSize),
        color = o.optInt("color", d.color),
        bold = o.optBoolean("bold", d.bold),
        italic = o.optBoolean("italic", d.italic),
        background = o.optBoolean("background", d.background),
        position = o.optString("position", d.position),
        fontFamily = o.optString("font_family", d.fontFamily),
        uppercase = o.optBoolean("uppercase", d.uppercase),
        letterSpacing = o.optDouble("letter_spacing", d.letterSpacing),
        lineSpacing = o.optDouble("line_spacing", d.lineSpacing),
        align = o.optString("align", d.align),
        wrapWidth = o.optDouble("wrap_width", d.wrapWidth),
        strokeWidth = o.optDouble("stroke_width", d.strokeWidth),
        strokeColor = o.optInt("stroke_color", d.strokeColor),
        shadow = o.optBoolean("shadow", d.shadow),
        shadowColor = o.optInt("shadow_color", d.shadowColor),
        shadowDistance = o.optDouble("shadow_distance", d.shadowDistance),
        shadowAngle = o.optDouble("shadow_angle", d.shadowAngle),
        shadowBlur = o.optDouble("shadow_blur", d.shadowBlur),
        shadowOpacity = o.optDouble("shadow_opacity", d.shadowOpacity),
        backgroundColor = o.optInt("background_color", d.backgroundColor),
        backgroundOpacity = o.optDouble("background_opacity", d.backgroundOpacity),
        backgroundRounding = o.optDouble("background_rounding", d.backgroundRounding),
        backgroundPadding = o.optDouble("background_padding", d.backgroundPadding),
        opacity = o.optDouble("opacity", d.opacity),
        rotation = o.optDouble("rotation", d.rotation),
        scale = o.optDouble("scale", d.scale),
        highlight = o.optString("highlight", d.highlight),
        highlightColor = o.optInt("highlight_color", d.highlightColor),
        animation = TextAnimation(
            enter = motion.optString("enter", "None"),
            enterLength = motion.optDouble("enter_length", d.animation.enterLength),
            exit = motion.optString("exit", "None"),
            exitLength = motion.optDouble("exit_length", d.animation.exitLength),
            repeat = motion.optString("repeat", "None"),
            repeatLength = motion.optDouble("repeat_length", d.animation.repeatLength),
        ),
    )
}

private fun item(kind: ItemKind, o: JSONObject): Item {
    val style = style(o.child("style"))
    return Item(
        kind = kind,
        id = o.getLong("id"),
        start = o.getDouble("start"),
        end = o.getDouble("end"),
        text = o.optString("text"),
        selected = o.optBoolean("selected"),
        color = style.color.toLong(),
        bold = style.bold,
        title = o.optString("title"),
        style = style,
        anchor = o.optJSONArray("anchor")?.let { it.getDouble(0) to it.getDouble(1) },
        shape = o.optJSONObject("shape")?.let {
            Shape(
                kind = it.getString("kind"),
                width = it.getDouble("width"),
                height = it.getDouble("height"),
                fill = if (it.isNull("fill")) null else it.getInt("fill"),
                strokeColor = it.getInt("stroke_color"),
                strokeWidth = it.getDouble("stroke_width"),
            )
        },
    )
}

fun parseTimeline(o: JSONObject): Timeline {
    val size = o.optJSONArray("size")
    return Timeline(
        revision = o.optLong("revision"),
        edits = o.optLong("edits"),
        duration = o.optDouble("duration", 0.0),
        width = size?.optInt(0) ?: 1920,
        height = size?.optInt(1) ?: 1080,
        frameRate = o.optDouble("frame_rate", 30.0),
        aspect = o.optString("aspect", "Original"),
        masterVolume = o.optDouble("master_volume", 1.0),
        selected = if (o.isNull("selected")) null else o.optLong("selected"),
        selection = o.optJSONArray("selection").let { ids -> if (ids == null) emptyList() else (0 until ids.length()).map(ids::getLong) },
        canUndo = o.optBoolean("can_undo"),
        canRedo = o.optBoolean("can_redo"),
        canPaste = o.optBoolean("can_paste"),
        dirty = o.optBoolean("dirty"),
        mainTrack = track(o.child("main_track")),
        main = o.optJSONArray("main").map(::clip),
        lanes = o.optJSONArray("lanes").map { lane ->
            Lane(
                id = lane.getLong("id"),
                kind = lane.optString("kind"),
                muted = lane.optBoolean("muted"),
                duck = lane.optBoolean("duck"),
                clips = lane.optJSONArray("clips").map(::clip),
                name = lane.optString("name"),
                hidden = lane.optBoolean("hidden"),
                locked = lane.optBoolean("locked"),
                volume = lane.optDouble("volume", 1.0),
            )
        },
        captions = o.optJSONArray("captions").map { item(ItemKind.Caption, it) },
        texts = o.optJSONArray("texts").map { item(ItemKind.Text, it) },
        covered = o.optJSONObject("covered")?.let {
            val side = it.optJSONArray("side").doubles().map(Double::toFloat)
            Covered(it.getDouble("top").toFloat(), it.getDouble("bottom").toFloat(), Triple(side[0], side[1], side[2]))
        },
        media = o.optJSONArray("media").map { m ->
            Media(
                id = m.getLong("id"),
                name = m.optString("name"),
                duration = m.optDouble("duration", 0.0),
                hasVideo = m.optBoolean("has_video"),
                hasAudio = m.optBoolean("has_audio"),
                path = m.optString("path"),
                width = m.optInt("width"),
                height = m.optInt("height"),
                still = m.optBoolean("still"),
                missing = m.optBoolean("missing"),
                used = m.optBoolean("used"),
            )
        },
    )
}

fun parseBoxes(o: JSONObject): FrameBoxes {
    val of = { name: String ->
        o.optJSONArray(name).map {
            FrameBox(
                it.getLong("id"), it.getDouble("x"), it.getDouble("y"),
                it.getDouble("width"), it.getDouble("height"), it.getDouble("rotation"),
            )
        }
    }
    return FrameBoxes(clips = of("clips"), captions = of("captions"), texts = of("texts"))
}

private fun modelJob(o: JSONObject) =
    ModelJob(o.getString("quality"), o.getDouble("progress").toFloat(), o.getBoolean("done"), o.text("error"))

fun parseJobs(o: JSONObject): Jobs = Jobs(
    export = o.optJSONObject("export")?.let {
        ExportJob(it.getDouble("progress").toFloat(), it.getBoolean("done"), it.text("error"), it.getString("path"))
    },
    captions = o.optJSONObject("captions")?.let {
        CaptionsStatus(
            it.getString("stage"), it.getDouble("progress").toFloat(), it.getBoolean("done"), it.text("error"), it.optInt("count"),
        )
    },
    model = o.optJSONObject("model")?.let(::modelJob),
    cutoutModel = o.optJSONObject("cutout_model")?.let(::modelJob),
    busy = o.optBoolean("busy"),
)

/** [labels] are translations by "list.value"; what is missing keeps the engine's English. */
fun parseCatalog(o: JSONObject, labels: Map<String, String> = emptyMap()): Catalog {
    fun label(list: String, it: JSONObject) = labels["$list.${it.getString("value")}"] ?: it.getString("label")
    fun choices(list: String) = o.optJSONArray(list).map { Choice(it.getString("value"), label(list, it)) }
    fun styles(list: String) = o.optJSONArray(list).map { StyleChoice(it.getString("value"), label(list, it), style(it.child("style"))) }
    fun qualities(list: String) = o.optJSONArray(list).map {
        QualityChoice(it.getString("value"), label(list, it), it.getInt("megabytes"), it.getBoolean("downloaded"))
    }
    val limits = o.child("limits")
    fun limit(name: String, default: ClosedFloatingPointRange<Double>) =
        limits.optJSONArray(name)?.let { it.getDouble(0)..it.getDouble(1) } ?: default
    val d = Limits()
    return Catalog(
        transitions = choices("transitions"),
        blendModes = choices("blend_modes"),
        masks = choices("masks"),
        filters = choices("filters"),
        keyColors = choices("key_colors"),
        effects = choices("effects"),
        animations = choices("animations"),
        loops = choices("loops"),
        equalizers = choices("equalizers"),
        voices = choices("voices"),
        properties = choices("properties"),
        easings = choices("easings"),
        shapes = choices("shapes"),
        textLooks = styles("text_looks"),
        captionTemplates = styles("caption_templates"),
        highlights = choices("highlights"),
        textMotions = choices("text_motions"),
        textLoops = choices("text_loops"),
        aligns = choices("aligns"),
        positions = choices("positions"),
        fonts = choices("fonts"),
        aspects = o.optJSONArray("aspects").map {
            val hint = labels["aspect_hints.${it.getString("value")}"] ?: it.getString("hint")
            AspectChoice(it.getString("value"), label("aspects", it), hint)
        },
        languages = choices("languages"),
        captionQualities = qualities("caption_qualities"),
        cutoutQualities = qualities("cutout_qualities"),
        formats = o.optJSONArray("formats").map {
            FormatChoice(
                it.getString("value"), label("formats", it), it.getString("extension"),
                it.getBoolean("has_sound"), it.getBoolean("has_picture"),
            )
        },
        resolutions = choices("resolutions"),
        exportQualities = choices("export_qualities"),
        frameRates = o.optJSONArray("frame_rates").ints(),
        gifSizes = choices("gif_sizes"),
        gifFrameRates = o.optJSONArray("gif_frame_rates").ints().filterNotNull(),
        videoBitRates = o.optJSONArray("video_bit_rates").ints(),
        audioBitRates = o.optJSONArray("audio_bit_rates").ints().filterNotNull(),
        textColors = o.optJSONArray("text_colors").ints().filterNotNull(),
        limits = Limits(
            speed = limit("speed", d.speed),
            volume = limit("volume", d.volume),
            fade = limit("fade", d.fade),
            transition = limit("transition", d.transition),
            zoom = limit("zoom", d.zoom),
            animation = limit("animation", d.animation),
            overlayScale = limit("overlay_scale", d.overlayScale),
            fontSize = limit("font_size", d.fontSize),
            textScale = limit("text_scale", d.textScale),
            wrapWidth = limit("wrap_width", d.wrapWidth),
            letterSpacing = limit("letter_spacing", d.letterSpacing),
            lineSpacing = limit("line_spacing", d.lineSpacing),
            strokeWidth = limit("stroke_width", d.strokeWidth),
            backgroundPadding = limit("background_padding", d.backgroundPadding),
            textMotion = limit("text_motion", d.textMotion),
            shapeSide = limit("shape_side", d.shapeSide),
            shapeStroke = limit("shape_stroke", d.shapeStroke),
            cutoutEdge = limit("cutout_edge", d.cutoutEdge),
            cutoutSoftness = limit("cutout_softness", d.cutoutSoftness),
        ),
    )
}

fun formatTime(seconds: Double): String {
    val tenths = (seconds.coerceAtLeast(0.0) * 10).toLong()
    return "%02d:%02d.%d".format(tenths / 600, (tenths / 10) % 60, tenths % 10)
}
