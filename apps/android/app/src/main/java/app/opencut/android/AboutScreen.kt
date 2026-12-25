package app.opencut.android

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import app.opencut.android.ui.Hint
import app.opencut.android.ui.IconAction
import app.opencut.android.ui.MessageBar
import app.opencut.android.ui.Palette
import app.opencut.android.ui.Space
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** Something the app is made of: its text in assets/licenses, or a page about it. */
private class Licence(val name: String, val licence: String, val file: String)

private const val APACHE = "Selfie-segmentation-LICENSE.txt"

/** What Google Play asks an app to have inside it, the privacy policy, and what the licences do. */
@Composable
fun AboutScreen(onClose: () -> Unit) {
    // The name and the file of the licence being read.
    var reading by rememberSaveable { mutableStateOf<Pair<String, String>?>(null) }
    val now = reading
    if (now != null) {
        LicenceText(now.first, now.second, onClose = { reading = null })
        return
    }
    BackHandler(onBack = onClose)
    val context = LocalContext.current
    val links = LocalUriHandler.current
    var message by remember { mutableStateOf<String?>(null) }
    // The phone may have no browser.
    fun browse(address: String) {
        if (runCatching { links.openUri(address) }.isFailure) message = context.getString(R.string.about_open_failed, address)
    }
    val licences = listOf(
        // The project this app comes from: it stays under any other name.
        Licence("OpenCut", "MIT", "OpenCut-LICENSE.txt"),
        Licence("FFmpeg", "LGPL 2.1+", "FFmpeg-LICENSE.txt"),
        Licence(stringResource(R.string.about_rust), stringResource(R.string.about_others), "Rust-libraries.txt"),
        Licence("AndroidX, Jetpack Compose, Kotlin", "Apache 2.0", APACHE),
        Licence("LLVM libc++", "Apache 2.0, LLVM exception", "libcxx-LICENSE.txt"),
        Licence("MediaPipe selfie segmentation", "Apache 2.0", APACHE),
        Licence("MODNet", "Apache 2.0", APACHE),
        Licence("Whisper, OpenAI", "MIT", "https://github.com/openai/whisper/blob/main/LICENSE"),
        Licence("Inter", "SIL OFL 1.1", "Inter-LICENSE.txt"),
        Licence("Lucide", "ISC", "Lucide-LICENSE.txt"),
    )
    Page(stringResource(R.string.about_title), onClose, message, { message = null }) {
        item {
            Column(Modifier.padding(horizontal = Space.lg)) {
                Text(stringResource(R.string.app_name), color = Palette.Foreground, style = MaterialTheme.typography.titleMedium)
                Hint(stringResource(R.string.about_version, BuildConfig.VERSION_NAME))
            }
        }
        item { Heading(stringResource(R.string.about_privacy), stringResource(R.string.about_privacy_text)) }
        item { Entry(stringResource(R.string.about_policy), BuildConfig.PRIVACY_URL) { browse(BuildConfig.PRIVACY_URL) } }
        item { Heading(stringResource(R.string.about_ffmpeg), stringResource(R.string.about_ffmpeg_text)) }
        item { Entry(stringResource(R.string.about_ffmpeg_code), BuildConfig.FFMPEG_SOURCE) { browse(BuildConfig.FFMPEG_SOURCE) } }
        item { Heading(stringResource(R.string.about_licences)) }
        item { Entry(stringResource(R.string.about_code), BuildConfig.SOURCE_URL) { browse(BuildConfig.SOURCE_URL) } }
        items(licences) { each ->
            Entry(each.name, each.licence) {
                if (each.file.startsWith("https:")) browse(each.file) else reading = each.name to each.file
            }
        }
    }
}

@Composable
private fun LicenceText(name: String, file: String, onClose: () -> Unit) {
    BackHandler(onBack = onClose)
    val context = LocalContext.current
    // By paragraph: one text of 130 KB would take the phone a while to lay out.
    val paragraphs by produceState(emptyList<String>(), file) {
        value = withContext(Dispatchers.IO) {
            context.assets.open("licenses/$file").bufferedReader().use { it.readText() }.split("\n\n").filter { it.isNotBlank() }
        }
    }
    Page(name, onClose) {
        items(paragraphs) {
            Text(
                it.trim('\n'),
                Modifier.padding(horizontal = Space.lg, vertical = Space.xs),
                color = Palette.MutedForeground,
                style = MaterialTheme.typography.bodySmall,
            )
        }
    }
}

/** A title with a way back, over a list. */
@Composable
private fun Page(
    title: String,
    onClose: () -> Unit,
    message: String? = null,
    onMessageGone: () -> Unit = {},
    content: LazyListScope.() -> Unit,
) {
    Box(Modifier.fillMaxSize().background(Palette.Background)) {
        Column(Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.safeDrawing)) {
            Row(Modifier.fillMaxWidth().padding(Space.xs), verticalAlignment = Alignment.CenterVertically) {
                IconAction(R.drawable.ic_arrow_left, stringResource(R.string.shell_back), onClose)
                Text(
                    title,
                    Modifier.weight(1f).semantics { heading() },
                    color = Palette.Foreground,
                    style = MaterialTheme.typography.titleMedium,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
            LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(vertical = Space.md), content = content)
        }
        MessageBar(message, onMessageGone, Modifier.align(Alignment.BottomCenter).navigationBarsPadding())
    }
}

@Composable
private fun Heading(title: String, text: String? = null) {
    Column(
        Modifier.padding(start = Space.lg, end = Space.lg, top = Space.xl, bottom = Space.xs),
        verticalArrangement = Arrangement.spacedBy(Space.xs),
    ) {
        Text(title, Modifier.semantics { heading() }, color = Palette.Foreground, style = MaterialTheme.typography.titleSmall)
        if (text != null) Hint(text)
    }
}

@Composable
private fun Entry(title: String, about: String, onClick: () -> Unit) {
    Row(
        Modifier
            .fillMaxWidth()
            .clickable(role = Role.Button, onClick = onClick)
            .heightIn(min = Space.touch)
            .padding(horizontal = Space.lg, vertical = Space.sm),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Text(title, color = Palette.Foreground, style = MaterialTheme.typography.bodyMedium)
            Hint(about)
        }
        Icon(painterResource(R.drawable.ic_chevron_right), null, Modifier.size(20.dp), tint = Palette.MutedForeground)
    }
}
