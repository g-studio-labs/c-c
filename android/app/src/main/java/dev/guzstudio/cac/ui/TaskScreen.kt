package dev.guzstudio.cac.ui

import android.content.ClipData
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.TextButton
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Text
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.ClipEntry
import androidx.compose.ui.platform.LocalClipboard
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import dev.guzstudio.cac.R
import dev.guzstudio.cac.core.errorPhrase
import dev.guzstudio.cac.core.CacCore
import dev.guzstudio.cac.core.CacException
import dev.guzstudio.cac.repository
import dev.guzstudio.cac.core.TaskView
import dev.guzstudio.cac.data.CoreRepository
import dev.guzstudio.cac.data.Stage
import kotlinx.coroutines.launch
import uniffi.cac_core.AppLink
import uniffi.cac_core.BoardStatus
import uniffi.cac_core.DueState
import uniffi.cac_core.Locale
import uniffi.cac_core.SheetComment
import uniffi.cac_core.SheetFile
import uniffi.cac_core.TaskSheet

/** What a text or a row of the task can ask the screen to do. */
internal class TaskDoors(
    val pictures: Pictures,
    val link: (String) -> Unit,
    val picture: (String) -> Unit,
    val file: (SheetFile) -> Unit,
    val task: (String) -> Unit,
    val edit: (Editing) -> Unit,
    val subtask: (String, Boolean) -> Unit,
    /** Of one of the person's own comments. */
    val rewrite: (String) -> Unit,
    val remove: (String) -> Unit,
)

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun TaskScreen(repository: CoreRepository, stage: Stage.Ready, written: String) {
    val texts = LocalTexts.current
    val context = LocalContext.current
    val navigator = LocalNavigator.current
    val scope = rememberCoroutineScope()
    val clipboard = LocalClipboard.current
    val snackbar = remember { SnackbarHostState() }
    val pictures = remember { Pictures(repository) }
    var viewing by rememberSaveable { mutableStateOf<String?>(null) }
    var editing by rememberSaveable { mutableStateOf<Editing?>(null) }
    var rewriting by rememberSaveable { mutableStateOf<String?>(null) }
    var removing by rememberSaveable { mutableStateOf<String?>(null) }
    // The id the core answered: a route may name the task by its ref.
    var taskId by rememberSaveable { mutableStateOf<String?>(null) }
    var unknown by remember { mutableStateOf(false) }
    // The ref could not be asked about: not the same as «there is no such task».
    var unasked by remember { mutableStateOf<String?>(null) }
    var attempt by remember { mutableIntStateOf(0) }
    var refreshing by remember { mutableStateOf(false) }
    val view by produceState<TaskView?>(null, texts.locale) { repository.task(texts.locale).collect { value = it } }
    val top = navigator.stack.lastOrNull() == Route.Task(written)

    // The core holds one open task: whoever is on top asks for theirs.
    LaunchedEffect(top, attempt) {
        if (!top) return@LaunchedEffect
        val core = repository.core()
        val known = taskId
        val now = core.taskView(texts.locale)
        if (known != null && now.taskId == known && now.sheet != null) {
            core.refreshTask()
        } else {
            unasked = null
            try {
                val opened = core.openTask(known ?: written)
                if (opened == null) unknown = true else taskId = opened
            } catch (error: CacException) {
                unasked = errorPhrase(texts.locale, error, "common:last.requestsFailing")
            }
        }
    }

    val mine = view?.takeIf { it.visit == stage.visit && it.taskId == (taskId ?: written) }
    // Kept so the screen being covered or left does not blink to empty on its way.
    var sheet by remember { mutableStateOf<TaskSheet?>(null) }
    mine?.sheet?.let { sheet = it }

    // Deleted by someone while being read.
    LaunchedEffect(view, taskId) {
        if (top && taskId != null && view != null && view?.taskId == null && repository.core().taskView(texts.locale).taskId == null) {
            navigator.close(Route.Task(written))
        }
    }

    fun tell(phrase: String) {
        scope.launch { snackbar.showSnackbar(phrase) }
    }

    fun change(refusal: ((Locale, CacException) -> String)?, what: suspend CacCore.() -> Unit) {
        scope.launch { repository.core().attempt(texts.locale, refusal, what)?.let(::tell) }
    }

    val doors = TaskDoors(
        pictures = pictures,
        link = { href ->
            scope.launch {
                val core = repository.core()
                val attached = core.linkedTaskFile(href)
                val opened = if (attached != null) {
                    val file = sheet?.attachments?.firstOrNull { it.id == attached }
                    if (file?.image == true) true.also { viewing = attached } else openTaskFile(context, repository, attached, file?.name ?: href.substringAfterLast('/'))
                } else {
                    when (val target = core.linkTarget(href)) {
                        is AppLink.Task -> true.also { navigator.open(Route.Task(target.id)) }
                        is AppLink.Browser -> openInBrowser(context, target.url)
                        is AppLink.Unopenable -> core.webAddress(href)?.let { openInBrowser(context, it) } ?: false
                        // A screen this app does not have yet: the web has it.
                        else -> core.webAddress(href)?.let { openInBrowser(context, it) } ?: openInBrowser(context, href)
                    }
                }
                if (!opened) tell(texts["common:last.openLinkFailed"])
            }
        },
        picture = { viewing = it },
        file = { file -> scope.launch { if (!openTaskFile(context, repository, file.id, file.name)) tell(texts["work:task.errOpenFile"]) } },
        task = { navigator.open(Route.Task(it)) },
        edit = { editing = it },
        subtask = { id, done -> change(null) { setSubtaskDone(id, done) } },
        rewrite = { rewriting = it },
        remove = { removing = it },
    )

    Column(Modifier.fillMaxSize()) {
        TaskTopBar(sheet, onBack = navigator::back) { reference ->
            scope.launch { clipboard.setClipEntry(ClipEntry(ClipData.newPlainText(reference, reference))) }
        }
        HorizontalDivider()
        Box(Modifier.weight(1f)) {
            PullToRefreshBox(
                isRefreshing = refreshing,
                onRefresh = {
                    refreshing = true
                    scope.launch {
                        try {
                            repository.core().refreshTask()
                        } finally {
                            refreshing = false
                        }
                    }
                },
                modifier = Modifier.fillMaxSize(),
            ) {
                val list = rememberLazyListState()
                var tab by rememberSaveable { mutableIntStateOf(0) }
                val shown = sheet
                // A short list while it loads would clamp the saved position: the wait
                // gets a state of its own.
                val state = if (shown == null) rememberLazyListState() else list
                LazyColumn(Modifier.fillMaxSize().testTag("task"), state, contentPadding = PaddingValues(horizontal = 16.dp, vertical = 12.dp)) {
                    when {
                        shown != null -> task(shown, doors, tab, { tab = it })
                        unknown -> message(texts.resource(R.string.task_gone))
                        unasked != null -> message(unasked!!, texts["nav:updater.retry"]) { attempt++ }
                        mine != null && !mine.loading && mine.waiting != null -> message(texts[mine.waiting!!], texts["nav:updater.retry"]) { attempt++ }
                        else -> skeleton(texts)
                    }
                }
            }
            SnackbarHost(snackbar, Modifier.align(Alignment.BottomCenter))
        }
        mine?.sheet?.let { TaskComposer(repository, stage.session.id, it.id, it, ::tell) }
    }

    viewing?.let { PictureViewer(pictures, it) { viewing = null } }
    val open = mine?.sheet
    if (open != null) when (editing) {
        null -> {}
        Editing.TITLE -> TextEditor(texts["work:task.title"], open.title, lines = false, save = { base, text -> repository.core().saveTaskTitle(base, text) }) { editing = null }
        Editing.DESCRIPTION -> TextEditor(texts["work:task.description"], open.description, lines = true, save = { base, text -> repository.core().saveTaskDescription(base, text) }) { editing = null }
        else -> TaskEditor(editing!!, open, mine.assignees, ::change) { editing = null }
    }
    (open?.talk.orEmpty() + open?.notes.orEmpty()).firstOrNull { it.id == rewriting }?.let { comment ->
        // Only its author edits a comment: there is no one else's text to step on.
        TextEditor(texts["work:task.editComment"], comment.body, lines = true, save = { _, text -> repository.core().editTaskComment(comment.id, text); null }) { rewriting = null }
    }
    removing?.let { id ->
        AlertDialog(
            onDismissRequest = { removing = null },
            title = { Text(texts["work:task.deleteCommentTitle"]) },
            text = { Text(texts["work:task.deleteCommentBody"]) },
            confirmButton = {
                TextButton({
                    removing = null
                    change(null) { deleteTaskComment(id) }
                }) { Text(texts["work:task.delete"]) }
            },
            dismissButton = { TextButton({ removing = null }) { Text(texts["work:task.cancel"]) } },
        )
    }
}

/** The web's header: where the task lives and what it is called in a commit. */
@Composable
private fun TaskTopBar(sheet: TaskSheet?, onBack: () -> Unit, onCopy: (String) -> Unit) {
    val texts = LocalTexts.current
    val quiet = MaterialTheme.colorScheme.onSurfaceVariant
    Row(Modifier.fillMaxWidth().heightIn(min = 52.dp).padding(start = 4.dp, end = 8.dp), verticalAlignment = Alignment.CenterVertically) {
        IconButton(onBack) { Icon(painterResource(R.drawable.ic_back), texts.resource(R.string.back), Modifier.size(22.dp)) }
        Text(sheet?.place.orEmpty(), Modifier.weight(1f).padding(start = 4.dp, end = 8.dp), quiet, style = MaterialTheme.typography.bodyMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
        sheet?.reference?.let { reference ->
            Row(
                Modifier.clip(ControlShape).clickable(onClickLabel = texts["common:admin.copy"], role = Role.Button) { onCopy(reference) }.heightIn(min = 48.dp).padding(horizontal = 8.dp),
                Arrangement.spacedBy(6.dp),
                Alignment.CenterVertically,
            ) {
                Icon(painterResource(R.drawable.ic_copy), null, Modifier.size(14.dp), quiet)
                Text(reference, style = MaterialTheme.typography.bodySmall, fontFamily = Mono, color = quiet, maxLines = 1)
            }
        }
    }
}

private fun LazyListScope.task(sheet: TaskSheet, doors: TaskDoors, tab: Int, onTab: (Int) -> Unit) {
    item(key = "title") { Title(sheet, doors) }
    item(key = "properties") { Properties(sheet, doors) }
    if (sheet.handoff != null) {
        item(key = "handoff") {
            val texts = LocalTexts.current
            Column {
                SectionTitle(texts["work:task.handoff"], sheet.handoffSignature)
                Body(sheet.handoff!!, doors)
            }
        }
    }
    item(key = "description") {
        val texts = LocalTexts.current
        Column {
            SectionTitle(texts["work:task.description"]) { Pencil(texts["work:task.edit"]) { doors.edit(Editing.DESCRIPTION) } }
            if (sheet.description.isEmpty()) Text(texts["work:task.noDescription"], style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
            else Body(sheet.description, doors)
        }
    }
    if (sheet.attachments.isNotEmpty()) item(key = "attachments") { Attachments(sheet.attachments, doors) }
    if (sheet.subtasks.isNotEmpty()) subtasks(sheet, doors)
    thread(sheet, doors, tab, onTab)
    item(key = "updated") {
        Text(sheet.updated, Modifier.fillMaxWidth().padding(top = 20.dp), MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.bodySmall)
    }
}

@Composable
internal fun Body(source: String, doors: TaskDoors, modifier: Modifier = Modifier) {
    Prose(source, doors.link, modifier) { url, alt -> CitedPicture(url, alt, doors) }
}

/** A picture written inside a text: ours is downloaded with the session; another one is a link. */
@Composable
private fun CitedPicture(url: String, alt: String, doors: TaskDoors) {
    val texts = LocalTexts.current
    val repository = LocalContext.current.repository
    val found by produceState<Pair<Boolean, String?>>(false to null, url) { value = true to repository.core().linkedTaskFile(url) }
    val (asked, id) = found
    val quiet = MaterialTheme.colorScheme.onSurfaceVariant
    when {
        id != null -> TaskPicture(doors.pictures, id, alt, { doors.picture(id) })
        url.startsWith("http://") || url.startsWith("https://") -> FileCard(alt.ifEmpty { url }, url, { doors.link(url) })
        asked -> Text(
            if (alt.isEmpty()) texts["common:last.imageGone"] else texts["common:last.imageGoneNamed"].replace("{{name}}", alt),
            Modifier.border(1.dp, MaterialTheme.colorScheme.outlineVariant, ControlShape).padding(horizontal = 12.dp, vertical = 8.dp),
            quiet,
            style = MaterialTheme.typography.bodySmall,
        )
    }
}

@Composable
private fun Title(sheet: TaskSheet, doors: TaskDoors) {
    val texts = LocalTexts.current
    Column(Modifier.padding(bottom = 12.dp)) {
        sheet.parent?.let { parent ->
            Text(
                parent,
                Modifier.fillMaxWidth().clip(ControlShape).clickable(onClickLabel = texts["work:task.openParent"]) { doors.task(sheet.parentId!!) }.heightIn(min = 40.dp).padding(vertical = 10.dp),
                MaterialTheme.colorScheme.primary,
                style = MaterialTheme.typography.bodySmall,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
        Row(verticalAlignment = Alignment.Top) {
            Text(sheet.title, Modifier.weight(1f).padding(top = 10.dp).semantics { heading() }, style = MaterialTheme.typography.titleLarge)
            Pencil(texts["work:task.edit"]) { doors.edit(Editing.TITLE) }
        }
    }
}

@Composable
private fun Pencil(label: String, onClick: () -> Unit) {
    IconButton(onClick) { Icon(painterResource(R.drawable.ic_pencil), label, Modifier.size(18.dp), MaterialTheme.colorScheme.onSurfaceVariant) }
}

/** What the web keeps in its rail, which on a phone falls to the bottom of the page: here it comes first. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Properties(sheet: TaskSheet, doors: TaskDoors) {
    val texts = LocalTexts.current
    val quiet = MaterialTheme.colorScheme.onSurfaceVariant
    Column(Modifier.fillMaxWidth().clip(CardShape).background(LocalPalette.current.card).border(1.dp, MaterialTheme.colorScheme.outlineVariant, CardShape)) {
        Property(R.drawable.ic_status, texts["work:task.status"], { doors.edit(Editing.STATUS) }) { StatusChip(sheet.statusName, sheet.status) }
        Property(R.drawable.ic_flag, texts["work:board.priority"], { doors.edit(Editing.PRIORITY) }) { if (sheet.priority == "none") Unset() else PriorityPill(sheet.priority) }
        Property(R.drawable.ic_calendar, texts["work:task.due"], { doors.edit(Editing.DUE) }) {
            val due = sheet.due
            if (due == null) Unset()
            else Text(due.text, color = if (sheet.status == BoardStatus.DONE || sheet.status == BoardStatus.CLOSED) quiet else dueColour(due.state), style = MaterialTheme.typography.bodyMedium)
        }
        Property(R.drawable.ic_users, texts["work:task.assignees"], { doors.edit(Editing.ASSIGNEES) }) {
            if (sheet.assignees.isEmpty()) Unset()
            else FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) { sheet.assignees.forEach { Chip(it) } }
        }
        if (sheet.tags.isNotEmpty()) {
            Property(R.drawable.ic_tag, texts["work:task.tags"]) {
                FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    sheet.tags.forEach { Chip(it.name, tagColour(it.color)) }
                }
            }
        }
        if (sheet.blockers.isNotEmpty()) {
            Property(R.drawable.ic_link, texts["work:task.blockedBy"]) {
                Column {
                    sheet.blockers.forEach { blocker ->
                        Text(
                            "${blocker.label}  ${blocker.title}",
                            Modifier.fillMaxWidth().clip(ControlShape).clickable { doors.task(blocker.id) }.heightIn(min = 40.dp).padding(vertical = 10.dp),
                            if (blocker.done) quiet else Color.Unspecified,
                            style = MaterialTheme.typography.bodyMedium,
                            textDecoration = if (blocker.done) TextDecoration.LineThrough else null,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                }
            }
        }
    }
}

/** A row of the properties card; with [onClick] it can be changed. */
@Composable
internal fun Property(icon: Int, name: String, onClick: (() -> Unit)? = null, value: @Composable () -> Unit) {
    val quiet = MaterialTheme.colorScheme.onSurfaceVariant
    val action = if (onClick == null) Modifier else Modifier.clickable(onClickLabel = name, role = Role.Button, onClick = onClick)
    Row(Modifier.fillMaxWidth().then(action).heightIn(min = 48.dp).padding(horizontal = 12.dp, vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
        Row(Modifier.width(128.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
            Icon(painterResource(icon), null, Modifier.size(16.dp), quiet)
            Text(name, style = MaterialTheme.typography.bodySmall, color = quiet, maxLines = 2)
        }
        Box(Modifier.weight(1f)) { value() }
        if (onClick != null) Icon(painterResource(R.drawable.ic_right), null, Modifier.size(16.dp), quiet)
    }
}

@Composable
private fun Unset() = Text("—", style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)

/** The colour of each state is the theme's, not the hex of the column, which does not change with the theme. */
@Composable
internal fun statusColour(status: BoardStatus?): Color {
    val palette = LocalPalette.current
    return when (status) {
        BoardStatus.OPEN -> palette.statusOpen
        BoardStatus.IN_PROGRESS -> palette.statusProgress
        BoardStatus.DONE -> palette.statusDone
        BoardStatus.CLOSED -> palette.statusClosed
        null -> palette.mutedForeground
    }
}

@Composable
private fun StatusChip(name: String, status: BoardStatus?) {
    val tone = statusColour(status)
    Text(name, Modifier.background(tone.copy(alpha = 0.15f), ControlShape).padding(horizontal = 10.dp, vertical = 3.dp), tone, style = MaterialTheme.typography.labelMedium)
}

@Composable
internal fun Chip(name: String, dot: Color? = null) {
    Row(Modifier.background(MaterialTheme.colorScheme.surfaceVariant, CircleShape).padding(horizontal = 10.dp, vertical = 3.dp), Arrangement.spacedBy(6.dp), Alignment.CenterVertically) {
        dot?.let { Box(Modifier.size(8.dp).background(it, CircleShape)) }
        Text(name, style = MaterialTheme.typography.labelMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

/** `#RRGGBB` as the server keeps it; anything else takes the colour the web takes. */
internal fun tagColour(hex: String): Color {
    val value = hex.removePrefix("#").takeIf { it.length == 6 }?.toLongOrNull(16) ?: 0x8B5CF6
    return Color(0xFF000000 or value)
}

@Composable
internal fun SectionTitle(title: String, note: String? = null, action: (@Composable () -> Unit)? = null) {
    val quiet = MaterialTheme.colorScheme.onSurfaceVariant
    Row(Modifier.fillMaxWidth().padding(top = 20.dp, bottom = 6.dp), Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
        Text(title.uppercase(), Modifier.semantics { heading() }, quiet, style = MaterialTheme.typography.labelMedium.copy(letterSpacing = 0.025.em))
        Text(note.orEmpty(), Modifier.weight(1f), quiet, style = MaterialTheme.typography.bodySmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
        action?.invoke()
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Attachments(files: List<SheetFile>, doors: TaskDoors) {
    val texts = LocalTexts.current
    Column {
        SectionTitle(texts["work:task.attachments"])
        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
            val (images, others) = files.partition { it.image }
            if (images.isNotEmpty()) {
                FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    images.forEach { TaskPicture(doors.pictures, it.id, it.name, { doors.picture(it.id) }, full = false) }
                }
            }
            others.forEach { file ->
                FileCard(file.name, listOfNotNull(file.size, texts["work:task.citedHere"].takeIf { file.cited }).joinToString(" · ").ifEmpty { null }, { doors.file(file) })
            }
        }
    }
}

private fun LazyListScope.subtasks(sheet: TaskSheet, doors: TaskDoors) {
    item(key = "subtasks") {
        val texts = LocalTexts.current
        SectionTitle("${texts["work:task.subtasks"]} (${sheet.subtasks.count { it.done }}/${sheet.subtasks.size})")
    }
    items(sheet.subtasks, key = { "subtask-${it.id}" }) { subtask ->
        val quiet = MaterialTheme.colorScheme.onSurfaceVariant
        Row(
            Modifier.fillMaxWidth().clip(ControlShape).clickable { doors.task(subtask.id) }.heightIn(min = 48.dp),
            Arrangement.spacedBy(4.dp),
            Alignment.CenterVertically,
        ) {
            // The box ticks; the rest of the line opens the subtask.
            Box(
                Modifier.size(48.dp).clip(CircleShape).toggleable(subtask.done, role = Role.Checkbox) { doors.subtask(subtask.id, it) }
                    .semantics { contentDescription = subtask.title },
                Alignment.Center,
            ) {
                Icon(
                    painterResource(if (subtask.done) R.drawable.ic_square_check else R.drawable.ic_square),
                    null,
                    Modifier.size(20.dp),
                    if (subtask.done) LocalPalette.current.success else quiet,
                )
            }
            Text(
                subtask.title,
                Modifier.weight(1f),
                if (subtask.done) quiet else Color.Unspecified,
                style = MaterialTheme.typography.bodyMedium,
                textDecoration = if (subtask.done) TextDecoration.LineThrough else null,
            )
            Text("#${subtask.seq}", style = MaterialTheme.typography.bodySmall, fontFamily = Mono, color = quiet)
        }
    }
}

/** The conversation, what agents noted and what the server logged, apart. */
private fun LazyListScope.thread(sheet: TaskSheet, doors: TaskDoors, tab: Int, onTab: (Int) -> Unit) {
    val tabs = buildList {
        add(0)
        if (sheet.notes.isNotEmpty()) add(1)
        if (sheet.activity.isNotEmpty()) add(2)
    }
    val shown = tab.takeIf { it in tabs } ?: 0
    item(key = "tabs") {
        val texts = LocalTexts.current
        Column(Modifier.padding(top = 20.dp, bottom = 10.dp)) {
            Row(horizontalArrangement = Arrangement.spacedBy(16.dp)) {
                for (of in tabs) {
                    val name = when (of) {
                        0 -> "${texts["work:task.thread.talk"]} (${sheet.talk.size})"
                        1 -> "${texts["work:task.thread.agentNotes"]} (${sheet.notes.size})"
                        else -> texts["work:task.activity"]
                    }
                    ThreadTab(name, of == shown) { onTab(of) }
                }
            }
            HorizontalDivider()
        }
    }
    when (shown) {
        2 -> items(sheet.activity, key = { "activity-${it.id}" }) { line ->
            Column(Modifier.padding(bottom = 10.dp)) {
                Text(listOfNotNull(line.author, line.`when`).joinToString(" · "), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                Text(line.body, style = MaterialTheme.typography.bodyMedium)
            }
        }
        else -> {
            if (shown == 1) {
                item(key = "notes-hint") {
                    Text(LocalTexts.current["work:task.thread.agentNotesHint"], Modifier.padding(bottom = 8.dp), MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.bodySmall)
                }
            }
            items(if (shown == 1) sheet.notes else sheet.talk, key = { "comment-${it.id}" }) { comment ->
                CommentCard(comment, doors, actions = if (comment.mine) ({ CommentMenu(comment.id, doors) }) else null)
            }
        }
    }
}

@Composable
private fun CommentMenu(id: String, doors: TaskDoors) {
    val texts = LocalTexts.current
    var open by remember { mutableStateOf(false) }
    Box {
        IconButton({ open = true }) { Icon(painterResource(R.drawable.ic_dots), texts["chat:moreActions"], Modifier.size(18.dp), MaterialTheme.colorScheme.onSurfaceVariant) }
        DropdownMenu(open, onDismissRequest = { open = false }, shape = CardShape) {
            DropdownMenuItem(text = { Text(texts["work:task.editComment"]) }, onClick = { open = false; doors.rewrite(id) })
            DropdownMenuItem(text = { Text(texts["work:task.deleteComment"]) }, onClick = { open = false; doors.remove(id) })
        }
    }
}

@Composable
private fun ThreadTab(name: String, chosen: Boolean, onClick: () -> Unit) {
    val primary = MaterialTheme.colorScheme.primary
    val tone = if (chosen) MaterialTheme.colorScheme.onSurface else MaterialTheme.colorScheme.onSurfaceVariant
    Box(
        Modifier.clickable(role = Role.Tab, onClick = onClick).heightIn(min = 48.dp).drawBehind {
            drawRect(if (chosen) primary else Color.Transparent, Offset(0f, size.height - 2.dp.toPx()), Size(size.width, 2.dp.toPx()))
        },
        Alignment.Center,
    ) {
        Text(name.uppercase(), style = MaterialTheme.typography.labelMedium, color = tone)
    }
}

@Composable
internal fun CommentCard(comment: SheetComment, doors: TaskDoors, actions: (@Composable () -> Unit)? = null) {
    val texts = LocalTexts.current
    val quiet = MaterialTheme.colorScheme.onSurfaceVariant
    Column(
        Modifier.fillMaxWidth().padding(bottom = 8.dp).clip(ControlShape).background(LocalPalette.current.card)
            .border(1.dp, MaterialTheme.colorScheme.outlineVariant, ControlShape).padding(start = 12.dp, end = if (actions == null) 12.dp else 0.dp, top = 4.dp, bottom = 10.dp),
    ) {
        Row(Modifier.heightIn(min = if (actions == null) 32.dp else 44.dp), Arrangement.spacedBy(6.dp), Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Row(Modifier, Arrangement.spacedBy(6.dp), Alignment.CenterVertically) {
                    if (comment.agent) Icon(painterResource(R.drawable.ic_bot), comment.agentOf, Modifier.size(14.dp), quiet)
                    Text(comment.author, style = MaterialTheme.typography.labelMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
                Text(
                    listOfNotNull(comment.`when`, texts["work:task.edited"].takeIf { comment.edited }, comment.audience?.let { texts[it] }).joinToString(" · "),
                    style = MaterialTheme.typography.bodySmall,
                    color = quiet,
                )
            }
            actions?.invoke()
        }
        Body(comment.body, doors, Modifier.padding(top = 4.dp, end = if (actions == null) 0.dp else 12.dp))
    }
}
