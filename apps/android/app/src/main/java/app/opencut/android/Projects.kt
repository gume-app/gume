package app.opencut.android

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import org.json.JSONObject
import java.io.File

/** What the home screen shows of a saved project besides its name. */
class ProjectPeek(val picture: Bitmap?, val duration: Double)

/** The saved projects, newest first. */
fun savedProjects(context: Context): List<File> =
    projectsDir(context).listFiles { file -> file.extension == EXTENSION }?.sortedByDescending { it.lastModified() }.orEmpty()

/** The name the person gave it, or null for the one it was first saved under. */
fun givenName(project: File): String? =
    project.nameWithoutExtension.takeUnless { it.matches(Regex("Project \\d{13}")) }

enum class Renamed { Done, NameTaken, Failed }

fun renameProject(project: File, name: String): Renamed {
    val target = project.resolveSibling("${fileName(name)}.$EXTENSION")
    return when {
        target == project -> Renamed.Done
        target.exists() -> Renamed.NameTaken
        project.renameTo(target) -> Renamed.Done
        else -> Renamed.Failed
    }
}

/** Copies the project under [name], or [name] with a number when there is one already. */
fun duplicateProject(project: File, name: String): Boolean {
    val base = fileName(name)
    val target = generateSequence(1) { it + 1 }
        .map { project.resolveSibling(if (it == 1) "$base.$EXTENSION" else "$base $it.$EXTENSION") }
        .first { !it.exists() }
    return runCatching { project.copyTo(target) }.onFailure { target.delete() }.isSuccess
}

private const val EXTENSION = "gume"

/** What the person typed, as something the file system takes. */
private fun fileName(name: String): String =
    name.map { if (it == '/' || it.isISOControl()) '-' else it }.joinToString("").trim().trimStart('.').take(60).ifBlank { "Project" }

private val cleaning = Mutex()

/**
 * Deletes what no saved project uses any more: files that were copied in,
 * voice-overs, and exports that never got to the gallery. Projects share
 * files with their duplicates, so all of them are asked.
 */
suspend fun forgetUnusedFiles(context: Context) = withContext(Dispatchers.IO) {
    // An edit that is open, or still closing, may use files its project doesn't tell of yet.
    Editor.open.first { it == 0 }
    cleaning.withLock {
        // Listed first: what comes in from here on belongs to a newer edit.
        val media = File(context.filesDir, "media").listFiles().orEmpty().associateBy { "/media/${it.name}/" }
        val voices = File(context.filesDir, "recordings").listFiles().orEmpty().associateBy { "/recordings/${it.name}\"" }
        val left = context.cacheDir.listFiles { file -> file.name.startsWith("export-") }.orEmpty()
        val unused = (media + voices).toMutableMap()
        val projects = projectsDir(context).listFiles() ?: return@withLock
        for (project in projects) {
            if (unused.isEmpty()) break
            // One that can't be read may need any of them.
            val text = runCatching { project.readText() }.getOrNull() ?: return@withLock
            unused.keys.removeAll { it in text }
        }
        (unused.values + left).forEach { it.deleteRecursively() }
    }
}

// Each look opens the project in the engine: one at a time.
private val peeking = Mutex()

/** Opens the project for its length and a frame, and keeps both until the file changes. */
suspend fun peek(context: Context, project: File): ProjectPeek = withContext(Dispatchers.IO) {
    peeking.withLock {
        val key = peekKey(project)
        val folder = peekFolder(context)
        val picture = File(folder, "$key.jpg")
        val length = File(folder, "$key.txt")
        length.takeIf { it.exists() }?.readText()?.toDoubleOrNull()?.let {
            return@withLock ProjectPeek(BitmapFactory.decodeFile(picture.path), it)
        }
        (openForPeek(project) ?: return@withLock ProjectPeek(null, 0.0)).also { fresh ->
            // Not kept, it is only read again next time.
            runCatching {
                fresh.picture?.let { bitmap -> picture.outputStream().use { bitmap.compress(Bitmap.CompressFormat.JPEG, 85, it) } }
                length.writeText(fresh.duration.toString())
            }
        }
    }
}

/** Forgets the pictures of projects that changed or are gone. */
suspend fun forgetOldPeeks(context: Context, projects: List<File>) = withContext(Dispatchers.IO) {
    val current = projects.mapTo(HashSet(), ::peekKey)
    peekFolder(context).listFiles()?.forEach { if (it.nameWithoutExtension !in current) it.delete() }
}

/** Null when the engine cannot open it. */
private fun openForPeek(project: File): ProjectPeek? {
    val handle = Engine.create()
    try {
        val state = JSONObject(Engine.command(handle, JSONObject().put("op", "open").put("path", project.absolutePath).toString()))
        if (state.has("error")) return null
        val duration = state.optDouble("duration", 0.0)
        // A little in: the first frame is often black.
        val picture = if (duration > 0) Engine.toBitmap(Engine.renderFrame(handle, minOf(1.0, duration / 3), 480, 480, false, false)) else null
        return ProjectPeek(picture, duration)
    } finally {
        Engine.destroy(handle)
    }
}

private fun peekFolder(context: Context) = File(context.cacheDir, "projects").apply { mkdirs() }

private fun peekKey(project: File) = "${project.nameWithoutExtension}-${project.lastModified()}"
