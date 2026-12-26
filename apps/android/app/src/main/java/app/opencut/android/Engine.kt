package app.opencut.android

import android.graphics.Bitmap
import java.nio.ByteBuffer
import java.nio.ByteOrder

/**
 * The Rust editing engine (apps/android/rust), shared with the desktop app.
 * Any thread may call it. What reads files (commands with a path, frames,
 * pictures, waveforms) takes a while: keep that off the main thread.
 */
object Engine {
    init {
        System.loadLibrary("c++_shared")
        System.loadLibrary("avutil")
        System.loadLibrary("swresample")
        System.loadLibrary("swscale")
        System.loadLibrary("avcodec")
        System.loadLibrary("avformat")
        System.loadLibrary("gume")
    }

    @JvmStatic external fun init(dataDir: String, version: String)
    @JvmStatic external fun create(): Long
    @JvmStatic external fun destroy(handle: Long)
    /** Everything but media goes through here: see PROTOCOL.md. */
    @JvmStatic external fun command(handle: Long, json: String): String
    /**
     * While [playing], the next pictures may be begun before they are asked for: call it once
     * more without it when playing ends. With [soon] a finger that goes back doesn't wait for the
     * very picture, but gets the nearest there is: [settleFrame] tells when to ask again.
     */
    @JvmStatic external fun renderFrame(
        handle: Long, time: Double, maxWidth: Int, maxHeight: Int, playing: Boolean, soon: Boolean,
    ): ByteArray?
    /**
     * A few milliseconds of work on what may be asked for next, while nobody waits for a picture:
     * 0 when there is none left, 1 when there is, 2 when the last picture is to be drawn again.
     */
    @JvmStatic external fun settleFrame(handle: Long): Int
    @JvmStatic external fun thumbnail(handle: Long, media: Long, width: Int, height: Int): ByteArray?
    /**
     * What a choice of the catalog's filters, effects or transitions looks like on a picture from
     * [thumbnail], the same way back. [to] is the next clip's for a transition; it may be empty.
     */
    @JvmStatic external fun sample(list: String, value: String, from: ByteArray, to: ByteArray): ByteArray?
    @JvmStatic external fun waveform(handle: Long, media: Long): FloatArray

    /** How a text looks: [request] as the `Editor.textPicture` one. Null when it can't be drawn. */
    @JvmStatic external fun textPicture(request: String, width: Int, height: Int): ByteArray?

    /** Starts reading pictures along a video; 0 when it has none. */
    @JvmStatic external fun filmstripStart(handle: Long, media: Long, height: Int): Long
    /** Seconds between two pictures. */
    @JvmStatic external fun filmstripStep(strip: Long): Double
    /** Waits for the next picture: its place in the strip (little-endian), then as [toBitmap]. Null at the end. */
    @JvmStatic external fun filmstripNext(strip: Long): ByteArray?
    /** From the thread that calls [filmstripNext]. */
    @JvmStatic external fun filmstripStop(strip: Long)

    @JvmStatic external fun audioStart(handle: Long, time: Double, rate: Int): Long
    @JvmStatic external fun audioNext(audio: Long): FloatArray
    @JvmStatic external fun audioStop(audio: Long)

    /** Opens a new WAV for a voice-over in the app's recordings folder; 0 if it can't. */
    @JvmStatic external fun recordStart(rate: Int, channels: Int): Long
    /** False when the disk is full. */
    @JvmStatic external fun recordWrite(recording: Long, samples: FloatArray, count: Int): Boolean
    /** Closes the file and frees the recording. Its path, or "" when nothing could be kept. */
    @JvmStatic external fun recordStop(recording: Long, keep: Boolean): String

    @JvmStatic external fun modelDownloaded(quality: String): Boolean

    /** Pictures come back as width, height (little-endian) and RGBA, after [offset] bytes. */
    fun toBitmap(bytes: ByteArray?, offset: Int = 0): Bitmap? {
        if (bytes == null || bytes.size < offset + 8) return null
        val header = ByteBuffer.wrap(bytes, offset, 8).order(ByteOrder.LITTLE_ENDIAN)
        val width = header.int
        val height = header.int
        if (width <= 0 || height <= 0) return null
        val bitmap = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888)
        bitmap.copyPixelsFromBuffer(ByteBuffer.wrap(bytes, offset + 8, width * height * 4))
        return bitmap
    }
}
