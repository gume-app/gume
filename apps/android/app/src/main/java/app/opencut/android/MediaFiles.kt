package app.opencut.android

import android.content.ContentValues
import android.content.Context
import android.database.Cursor
import android.graphics.Bitmap
import android.graphics.ImageDecoder
import android.net.Uri
import android.os.Environment
import android.provider.MediaStore
import android.provider.OpenableColumns
import android.webkit.MimeTypeMap
import kotlinx.coroutines.CancellationException
import java.io.File

/** Files in and out of the app: the engine reads and writes plain paths. Call these off the main thread. */
internal object MediaFiles {
    /** The folder with the app's name that exports go to, in the gallery's one for their kind. */
    fun album(context: Context, folder: String): String = "$folder/${context.getString(R.string.app_name)}"

    /** Photos the engine reads by itself, by extension. */
    private val photos = setOf("png", "jpg", "jpeg", "webp", "bmp")
    /** Longest side of a photo: more is never seen, and takes hundreds of megabytes. */
    private const val PHOTO_SIDE = 4096

    /** Left free on the phone, for the project and the system. */
    private const val SPARE = 100L * 1024 * 1024

    /** Of a picked file, or 0 when its app won't say. */
    fun size(context: Context, uri: Uri): Long = ask(context, uri, OpenableColumns.SIZE) { it.getLong(0) } ?: 0

    fun hasRoom(folder: File, bytes: Long): Boolean = folder.usableSpace > bytes + SPARE

    /** One thing about a picked file. The app it comes from may fail in any way. */
    private fun <T> ask(context: Context, uri: Uri, column: String, read: (Cursor) -> T): T? = runCatching {
        context.contentResolver.query(uri, arrayOf(column), null, null, null)
            ?.use { cursor -> if (cursor.moveToFirst() && !cursor.isNull(0)) read(cursor) else null }
    }.getOrNull()

    /**
     * Copies a picked file into the app's storage; null when it can't be
     * read. [onCopied] hears of every block, and may throw to stop it.
     */
    fun copyIn(context: Context, uri: Uri, onCopied: (bytes: Int) -> Unit = {}): File? {
        val type = runCatching { context.contentResolver.getType(uri) }.getOrNull().orEmpty()
        val name = ask(context, uri, OpenableColumns.DISPLAY_NAME) { it.getString(0) }?.replace('/', '_')
            ?.takeIf { it.isNotBlank() && it != "." && it != ".." }
            ?: "media"
        val folder = File(context.filesDir, "media").apply { mkdirs() }
        // A folder of its own keeps the name clean: it shows in the library.
        val place = File(folder, System.nanoTime().toString()).apply { mkdirs() }
        val target = File(place, withExtension(name, type))
        val copied = runCatching {
            if (type.startsWith("image/") && type != "image/gif") {
                photo(context, uri, target, onCopied)
            } else {
                copy(context, uri, target, onCopied)
                target
            }
        }
        val failure = copied.exceptionOrNull() ?: return copied.getOrNull()
        place.deleteRecursively()
        if (failure is CancellationException) throw failure
        return null
    }

    /** Throws away a file [copyIn] made, with its folder. */
    fun discard(file: File) {
        file.parentFile?.deleteRecursively()
    }

    private fun copy(context: Context, uri: Uri, target: File, onCopied: (Int) -> Unit) {
        context.contentResolver.openInputStream(uri)!!.use { input ->
            target.outputStream().use { output ->
                val block = ByteArray(256 * 1024)
                while (true) {
                    val count = input.read(block)
                    if (count < 0) break
                    output.write(block, 0, count)
                    onCopied(count)
                }
            }
        }
    }

    /** The engine tells photos by their extension, which picked files may lack. */
    private fun withExtension(name: String, type: String): String {
        if (File(name).extension.isNotEmpty()) return name
        val extension = MimeTypeMap.getSingleton().getExtensionFromMimeType(type) ?: return name
        return "$name.$extension"
    }

    /** Copies a photo as it is, or makes one the engine can read of it: HEIC, AVIF, or a huge one. */
    private fun photo(context: Context, uri: Uri, target: File, onCopied: (Int) -> Unit): File {
        val source = ImageDecoder.createSource(context.contentResolver, uri)
        var fits = false
        val picture = ImageDecoder.decodeBitmap(source) { decoder, info, _ ->
            decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
            val side = maxOf(info.size.width, info.size.height)
            fits = side <= PHOTO_SIDE && target.extension.lowercase() in photos
            // Only its size was wanted.
            if (fits) decoder.setTargetSampleSize((side / 64).coerceAtLeast(1))
            else if (side > PHOTO_SIDE) {
                val scale = PHOTO_SIDE.toDouble() / side
                decoder.setTargetSize(
                    (info.size.width * scale).toInt().coerceAtLeast(1),
                    (info.size.height * scale).toInt().coerceAtLeast(1),
                )
            }
        }
        if (fits) {
            copy(context, uri, target, onCopied)
            return target
        }
        val clear = picture.hasAlpha()
        val made = File(target.parentFile, "${target.nameWithoutExtension}.${if (clear) "png" else "jpg"}")
        made.outputStream().use {
            check(picture.compress(if (clear) Bitmap.CompressFormat.PNG else Bitmap.CompressFormat.JPEG, 95, it))
        }
        return made
    }

    /** Puts an exported file in the gallery (or the music library), under the app's name. */
    fun publish(context: Context, file: File): Uri? {
        val extension = file.extension.lowercase()
        val (collection, folder, type) = when (extension) {
            "m4a" -> Triple(MediaStore.Audio.Media.EXTERNAL_CONTENT_URI, Environment.DIRECTORY_MUSIC, "audio/mp4")
            "wav" -> Triple(MediaStore.Audio.Media.EXTERNAL_CONTENT_URI, Environment.DIRECTORY_MUSIC, "audio/x-wav")
            "gif", "png" -> Triple(MediaStore.Images.Media.EXTERNAL_CONTENT_URI, Environment.DIRECTORY_PICTURES, "image/$extension")
            else -> Triple(MediaStore.Video.Media.EXTERNAL_CONTENT_URI, Environment.DIRECTORY_MOVIES, "video/mp4")
        }
        val resolver = context.contentResolver
        var entry: Uri? = null
        val done = runCatching {
            val values = ContentValues().apply {
                put(MediaStore.MediaColumns.DISPLAY_NAME, "${context.getString(R.string.app_name)} ${System.currentTimeMillis()}.$extension")
                put(MediaStore.MediaColumns.MIME_TYPE, type)
                put(MediaStore.MediaColumns.RELATIVE_PATH, album(context, folder))
                // Other apps don't see it until it is whole.
                put(MediaStore.MediaColumns.IS_PENDING, 1)
            }
            entry = resolver.insert(collection, values)!!
            resolver.openOutputStream(entry!!)!!.use { out -> file.inputStream().use { it.copyTo(out) } }
            resolver.update(entry!!, ContentValues().apply { put(MediaStore.MediaColumns.IS_PENDING, 0) }, null, null)
        }
        if (done.isSuccess) {
            file.delete()
            return entry
        }
        // Don't leave a half-copied file in the gallery.
        entry?.let { runCatching { resolver.delete(it, null, null) } }
        return null
    }
}

fun projectsDir(context: Context): File = File(context.filesDir, "projects").apply { mkdirs() }
