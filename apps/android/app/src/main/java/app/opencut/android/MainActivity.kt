package app.opencut.android

import android.content.pm.ActivityInfo
import android.graphics.Color
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.Surface
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import app.opencut.android.ui.OpenCutTheme
import app.opencut.android.ui.Palette
import java.io.File

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        // The system remembers the full screen's, also of an app it had to end meanwhile.
        requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_PORTRAIT
        // Always dark, so the system bars get light icons.
        enableEdgeToEdge(SystemBarStyle.dark(Color.TRANSPARENT), SystemBarStyle.dark(Color.TRANSPARENT))
        Engine.init(filesDir.absolutePath, BuildConfig.VERSION_NAME)
        setContent {
            OpenCutTheme {
                Surface(Modifier.fillMaxSize(), color = Palette.Background) { App() }
            }
        }
    }
}

private const val NEW = ""

/** Home, or the editor with a project. */
@Composable
fun App() {
    // The path of the open project, NEW until it is first saved, or null at
    // home. Saved, so a restart by the system comes back to the same edit.
    var open by rememberSaveable { mutableStateOf<String?>(null) }
    var about by rememberSaveable { mutableStateOf(false) }
    val path = open
    if (path == null && about) {
        AboutScreen(onClose = { about = false })
    } else if (path == null) {
        HomeScreen(onNew = { open = NEW }, onOpen = { open = it.path }, onAbout = { about = true })
    } else {
        EditorScreen(
            project = path.takeIf { it != NEW }?.let(::File),
            onSaved = { open = it.path },
            onClose = { open = null },
        )
    }
}
