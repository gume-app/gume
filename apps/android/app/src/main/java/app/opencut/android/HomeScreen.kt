package app.opencut.android

import android.content.Context
import android.text.format.DateUtils
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.wrapContentSize
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import app.opencut.android.ui.ConfirmDialog
import app.opencut.android.ui.EmptyState
import app.opencut.android.ui.FitText
import app.opencut.android.ui.Hint
import app.opencut.android.ui.IconAction
import app.opencut.android.ui.MessageBar
import app.opencut.android.ui.Palette
import app.opencut.android.ui.Radius
import app.opencut.android.ui.Space
import app.opencut.android.ui.TextDialog
import java.io.File

/** The start screen: a new project, and the saved ones. */
@Composable
fun HomeScreen(onNew: () -> Unit, onOpen: (File) -> Unit, onAbout: () -> Unit) {
    val context = LocalContext.current
    var changes by remember { mutableIntStateOf(0) }
    val projects = remember(changes) { savedProjects(context) }
    LaunchedEffect(projects) {
        forgetOldPeeks(context, projects)
        forgetUnusedFiles(context)
    }
    var renaming by remember { mutableStateOf<File?>(null) }
    var deleting by remember { mutableStateOf<File?>(null) }
    var message by remember { mutableStateOf<String?>(null) }

    Box(Modifier.fillMaxSize().background(Palette.Background)) {
        val bars = WindowInsets.safeDrawing.asPaddingValues()
        LazyVerticalGrid(
            GridCells.Adaptive(150.dp),
            Modifier.fillMaxSize(),
            contentPadding = PaddingValues(
                start = Space.lg,
                end = Space.lg,
                top = bars.calculateTopPadding() + Space.lg,
                bottom = bars.calculateBottomPadding() + Space.xl,
            ),
            horizontalArrangement = Arrangement.spacedBy(Space.md),
            verticalArrangement = Arrangement.spacedBy(Space.lg),
        ) {
            item(span = { GridItemSpan(maxLineSpan) }) { Header(onNew, onAbout) }
            if (projects.isEmpty()) {
                item(span = { GridItemSpan(maxLineSpan) }) {
                    EmptyState(
                        R.drawable.ic_clapperboard,
                        stringResource(R.string.home_empty),
                        Modifier.padding(top = Space.xl),
                        stringResource(R.string.home_empty_hint),
                    )
                }
            }
            items(projects, key = { it.name }) { project ->
                ProjectCard(
                    project,
                    onOpen = { onOpen(project) },
                    onRename = { renaming = project },
                    onDuplicate = {
                        val name = context.getString(R.string.home_copy_name, projectName(context, project))
                        if (!duplicateProject(project, name)) message = context.getString(R.string.home_failed)
                        changes++
                    },
                    onDelete = { deleting = project },
                )
            }
        }
        MessageBar(message, { message = null }, Modifier.align(Alignment.BottomCenter).navigationBarsPadding())
    }

    renaming?.let { project ->
        TextDialog(
            stringResource(R.string.home_rename_title),
            projectName(context, project),
            stringResource(R.string.home_save),
            onConfirm = { name ->
                when (renameProject(project, name)) {
                    Renamed.Done -> changes++
                    Renamed.NameTaken -> message = context.getString(R.string.home_name_taken)
                    Renamed.Failed -> message = context.getString(R.string.home_failed)
                }
            },
            onDismiss = { renaming = null },
        )
    }
    deleting?.let { project ->
        ConfirmDialog(
            stringResource(R.string.home_delete_title),
            stringResource(R.string.home_delete_text, projectName(context, project)),
            stringResource(R.string.home_delete),
            onConfirm = {
                if (!project.delete()) message = context.getString(R.string.home_failed)
                changes++
            },
            onDismiss = { deleting = null },
            destructive = true,
        )
    }
}

private fun projectName(context: Context, project: File): String =
    givenName(project) ?: context.getString(R.string.home_untitled)

@Composable
private fun Header(onNew: () -> Unit, onAbout: () -> Unit) {
    Column(verticalArrangement = Arrangement.spacedBy(Space.lg)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(
                stringResource(R.string.app_name),
                Modifier.weight(1f),
                color = Palette.MutedForeground,
                style = MaterialTheme.typography.titleSmall,
            )
            IconAction(R.drawable.ic_info, stringResource(R.string.about_title), onAbout, tint = Palette.MutedForeground)
        }
        Text(
            stringResource(R.string.home_title),
            Modifier.semantics { heading() },
            color = Palette.Foreground,
            style = MaterialTheme.typography.headlineMedium,
        )
        Row(
            Modifier
                .fillMaxWidth()
                .heightIn(min = 88.dp)
                .clip(Radius.lg)
                .background(Palette.Card)
                .border(1.dp, Palette.Primary.copy(alpha = 0.5f), Radius.lg)
                .clickable(role = Role.Button, onClick = onNew)
                .padding(Space.lg),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(Space.lg),
        ) {
            Box(Modifier.size(52.dp).clip(Radius.md).background(Palette.Primary), contentAlignment = Alignment.Center) {
                Icon(painterResource(R.drawable.ic_plus), null, Modifier.size(28.dp), tint = Palette.OnPrimary)
            }
            Column(Modifier.weight(1f)) {
                Text(stringResource(R.string.home_new), color = Palette.Foreground, style = MaterialTheme.typography.titleMedium)
                Hint(stringResource(R.string.home_new_hint))
            }
        }
        Text(
            stringResource(R.string.home_projects),
            Modifier.padding(top = Space.sm).semantics { heading() },
            color = Palette.Foreground,
            style = MaterialTheme.typography.titleSmall,
        )
    }
}

@Composable
private fun ProjectCard(
    project: File,
    onOpen: () -> Unit,
    onRename: () -> Unit,
    onDuplicate: () -> Unit,
    onDelete: () -> Unit,
) {
    val context = LocalContext.current
    val name = projectName(context, project)
    val modified = remember(project) { project.lastModified() }
    val peek by produceState<ProjectPeek?>(null, project, modified) { value = peek(context, project) }
    Column(Modifier.clip(Radius.md).background(Palette.Card).clickable(role = Role.Button, onClick = onOpen)) {
        // Square, so that a tall video and a wide one are as large.
        Box(Modifier.fillMaxWidth().aspectRatio(1f).background(Palette.Gutter), contentAlignment = Alignment.Center) {
            val picture = peek?.picture
            if (picture != null) {
                Image(
                    remember(picture) { picture.asImageBitmap() }, null,
                    Modifier.fillMaxSize().padding(Space.sm).wrapContentSize().aspectRatio(picture.width.toFloat() / picture.height).clip(Radius.sm),
                )
            } else {
                Icon(painterResource(R.drawable.ic_film), null, tint = Palette.MutedForeground)
            }
            peek?.takeIf { it.duration > 0 }?.let {
                Text(
                    formatTime(it.duration).substringBefore('.'),
                    Modifier
                        .align(Alignment.BottomEnd)
                        .padding(6.dp)
                        .clip(Radius.sm)
                        .background(Color.Black.copy(alpha = 0.65f))
                        .padding(horizontal = 6.dp, vertical = 2.dp),
                    color = Color.White,
                    style = MaterialTheme.typography.labelSmall,
                )
            }
        }
        Row(Modifier.fillMaxWidth().padding(start = Space.md), verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f).padding(vertical = Space.sm)) {
                Text(name, color = Palette.Foreground, style = MaterialTheme.typography.labelLarge, maxLines = 1, overflow = TextOverflow.Ellipsis)
                FitText(
                    DateUtils.formatDateTime(context, modified, DateUtils.FORMAT_SHOW_DATE or DateUtils.FORMAT_SHOW_TIME or DateUtils.FORMAT_ABBREV_ALL),
                    Palette.MutedForeground,
                    MaterialTheme.typography.labelSmall,
                )
            }
            CardMenu(name, onRename, onDuplicate, onDelete)
        }
    }
}

@Composable
private fun CardMenu(name: String, onRename: () -> Unit, onDuplicate: () -> Unit, onDelete: () -> Unit) {
    var open by remember { mutableStateOf(false) }
    @Composable
    fun entry(icon: Int, label: Int, color: Color = Palette.Foreground, action: () -> Unit) = DropdownMenuItem(
        text = { Text(stringResource(label), color = color) },
        leadingIcon = { Icon(painterResource(icon), null, Modifier.size(20.dp), tint = color) },
        onClick = { open = false; action() },
    )
    Box {
        IconAction(R.drawable.ic_ellipsis_vertical, stringResource(R.string.home_more, name), { open = true }, tint = Palette.MutedForeground)
        DropdownMenu(open, { open = false }, containerColor = Palette.Popover) {
            entry(R.drawable.ic_pencil, R.string.home_rename, action = onRename)
            entry(R.drawable.ic_square_stack, R.string.home_duplicate, action = onDuplicate)
            entry(R.drawable.ic_trash_2, R.string.home_delete, Palette.Destructive, onDelete)
        }
    }
}
