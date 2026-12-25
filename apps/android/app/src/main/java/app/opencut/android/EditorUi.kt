package app.opencut.android

import androidx.compose.foundation.ScrollState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import app.opencut.android.timeline.TimelineState

/** What has to be selected for a panel to make sense. When it no longer is, the panel closes. */
enum class Need { Nothing, Clip, Item }

/** Everything that can take the place of the bottom toolbar. EditorScreen's `PanelHost` shows each. */
sealed class Panel(
    val need: Need = Need.Nothing,
    /** It is about moments: the timeline stays above it, even where that makes the picture small. */
    val timed: Boolean = false,
) {
    // panels/MediaPanel.kt
    data object Import : Panel()
    data object Library : Panel()
    data object Replace : Panel(Need.Clip)

    // panels/TextPanels.kt. TextEdit adds a text while none is selected.
    data object TextEdit : Panel()
    data object TextStyle : Panel(Need.Item)
    data object TextAnimation : Panel(Need.Item)
    data object TextTemplates : Panel()
    data object Shapes : Panel()
    data object CaptionsList : Panel()
    data object AutoCaptions : Panel()

    // panels/CutoutPanel.kt
    data object Cutout : Panel(Need.Clip)

    // panels/LookPanels.kt
    data object Filters : Panel(Need.Clip)
    data object Adjust : Panel(Need.Clip)
    data object Effects : Panel(Need.Clip)
    data object Transform : Panel(Need.Clip)
    data object Mask : Panel(Need.Clip)
    data object ChromaKey : Panel(Need.Clip)
    data object Blend : Panel(Need.Clip)
    data object Background : Panel(Need.Clip)
    data object Animations : Panel(Need.Clip)
    data object Keyframes : Panel(Need.Clip, timed = true)
    data object Speed : Panel(Need.Clip)
    data object Transitions : Panel(timed = true)

    // panels/SoundPanels.kt
    data object Volume : Panel(Need.Clip)
    data object SoundTools : Panel(Need.Clip)
    data object Beats : Panel(Need.Clip, timed = true)
    data object VoiceOver : Panel(timed = true)
    data object Music : Panel(timed = true)

    // panels/ExportPanel.kt
    data object Export : Panel()

    // panels/FormatPanels.kt. Fit is only as high as it needs to be, in place of the toolbar.
    data object Format : Panel()
    data object Fit : Panel()
}

/** The tools behind a category of the main toolbar. */
enum class ToolGroup { Audio, Text, Captions }

/** Where picked media goes. [key] is what `Editor.import` calls it. */
enum class ImportTarget(val key: String) { Main("main"), Overlay("overlay"), Audio("audio") }

/** What the editor screen is showing. Panels reach it through [LocalEditorUi]. */
class EditorUi {
    var panel by mutableStateOf<Panel?>(null)
        private set
    var group by mutableStateOf<ToolGroup?>(null)
    var fullScreen by mutableStateOf(false)

    /** Zoom, scroll and the like. Here, so that they outlast a panel hiding the timeline. */
    val timeline = TimelineState()

    private var tools: Any? = null
    private var toolScroll = ScrollState(0)

    /** Where the toolbar is scrolled to: at the first tool for a new [set] of them, where it was after a panel. */
    fun toolScroll(set: Any): ScrollState {
        if (tools != set) {
            tools = set
            toolScroll = ScrollState(0)
        }
        return toolScroll
    }

    /** Where Panel.Import puts what is picked. */
    var importTarget by mutableStateOf(ImportTarget.Main)
        private set

    /** For Panel.Transitions: the clip before the cut. */
    var cut by mutableStateOf<Long?>(null)
        private set

    /** For Panel.Fit: the clips it was opened for. */
    var fitting by mutableStateOf(emptyList<Long>())
        private set

    /** What was selected when it opened. It goes when something else is picked. */
    private var fittingFrom: Any? = null

    /** Whether a finger is down anywhere in the editor: nothing moves under it. */
    var touched by mutableStateOf(false)

    /** Whether the preview of a tall video shows what the apps it is for lay over it. */
    var showsCovered by mutableStateOf(false)

    /** Kept while the panel is closed; the top bar sums them up. */
    var export by mutableStateOf(ExportOptions())

    /** The panel that [done] goes back to. */
    private var back: Panel? = null

    /** [back] is the panel it was opened from, when that isn't finished yet. */
    fun open(panel: Panel, back: Panel? = null) {
        this.panel = panel
        this.back = back
    }

    /** The user is through with the panel. */
    fun done() {
        panel = back
        back = null
    }

    fun openImport(target: ImportTarget) {
        importTarget = target
        open(Panel.Import)
    }

    fun openTransitions(clipBefore: Long) {
        cut = clipBefore
        open(Panel.Transitions)
    }

    fun openFit(clips: List<Long>, timeline: Timeline) {
        fitting = clips
        fittingFrom = timeline.picked()
        open(Panel.Fit)
    }

    /** Whether Panel.Fit still has something to say. */
    fun stillFits(timeline: Timeline): Boolean = timeline.misfits.any { it.id in fitting } &&
        (timeline.picked() == fittingFrom || timeline.selectedItems.isEmpty() && timeline.selection.all { it in fitting })

    private fun Timeline.picked() = selection to selectedItems.map { it.id }

    fun closePanel() {
        panel = null
        back = null
    }
}

val LocalEditorUi = staticCompositionLocalOf<EditorUi> { error("only inside EditorScreen") }
