package dev.guzstudio.cac.ui

import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.material3.FilterChip
import java.time.LocalDate
import uniffi.cac_core.InboxTab
import androidx.compose.runtime.produceState
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.compose.foundation.layout.offset
import uniffi.cac_core.OrgMember
import uniffi.cac_core.FilterOptions
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Button
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.IconToggleButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import dev.guzstudio.cac.R
import dev.guzstudio.cac.core.statusLabel
import dev.guzstudio.cac.data.CoreRepository
import dev.guzstudio.cac.data.Stage
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.cac_core.DueState
import uniffi.cac_core.MyWorkState
import uniffi.cac_core.TaskFilter
import uniffi.cac_core.WorkGroup
import uniffi.cac_core.WorkLens
import uniffi.cac_core.WorkRow
import uniffi.cac_core.WorkScope

private val LENSES = listOf(
    WorkLens.ASSIGNED to "assigned",
    WorkLens.CREATED to "created",
    WorkLens.WATCHING to "watching",
    WorkLens.CLIENTS to "clients",
    WorkLens.ALL to "all",
)


/** What the list says, all of it from the core and from the same moment. */
private class WorkContent(val groups: List<WorkGroup>, val emptyReason: String, val total: Int, val options: FilterOptions)

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun MyWorkScreen(repository: CoreRepository, stage: Stage.Ready) {
    val texts = LocalTexts.current
    val navigator = LocalNavigator.current
    val scope = rememberCoroutineScope()
    var refreshing by remember { mutableStateOf(false) }
    var content by remember { mutableStateOf<WorkContent?>(null) }
    var query by rememberSaveable { mutableStateOf("") }
    var writing by rememberSaveable { mutableStateOf(false) }
    val state = stage.myWork
    // What was picked belongs to what is in view, as on the web: moving elsewhere
    // with a filter on would leave the list empty without saying why.
    var picks by rememberSaveable(state.scope?.id, stage.orgs.currentOrgId) { mutableStateOf(listOf("", "", "", "", "")) }
    var filtering by rememberSaveable { mutableStateOf(false) }
    val members by produceState(emptyList<OrgMember>(), stage.orgs.currentOrgId) { value = repository.core().workMembers() }
    val filter = workFilter(query, picks)
    var byDate by remember { mutableStateOf<Boolean?>(null) }
    LaunchedEffect(Unit) { byDate = repository.core().workByDate() }

    // The organization decides what «today» is, and the tree the order of the spaces.
    LaunchedEffect(state, stage.orgs, stage.tree.spaces, texts, filter, members, byDate) {
        val core = repository.core()
        val dated = byDate ?: return@LaunchedEffect
        // The phone's own day: what is «today» in an agenda is where its reader is.
        val today = LocalDate.now().toString()
        content = withContext(Dispatchers.Default) {
            WorkContent(
                groups = if (dated) core.myWorkAgenda(filter, texts.locale, today) else core.myWorkGroups(filter, texts.locale),
                emptyReason = core.myWorkEmptyReason(),
                total = core.myWorkGroups(workFilter("", emptyList()), texts.locale).sumOf { it.rows.size },
                options = core.myWorkFilterOptions(members, filter),
            )
        }
    }

    Column(Modifier.fillMaxSize()) {
        WorkHeader(
            { Bell(repository, stage) },
            stage,
            onNew = { writing = true },
            count = content?.groups?.sumOf { it.rows.size }.takeUnless { state.loading },
            onScope = { scope.launch { repository.core().showScope(it) } },
            onLens = { scope.launch { repository.core().showLens(it) } },
            onClosed = { scope.launch { repository.core().showClosed(it) } },
        )
        Row(Modifier.padding(horizontal = 16.dp, vertical = 10.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
            Box(Modifier.weight(1f)) {
                Field(
                    value = query,
                    onChange = { query = it },
                    placeholder = texts["work:board.filter.search"],
                    icon = R.drawable.ic_search,
                    keyboard = KeyboardOptions(imeAction = ImeAction.Search),
                    modifier = Modifier.testTag("work-search"),
                    trailing = if (query.isEmpty()) null else {
                        { IconButton(onClick = { query = "" }) { Icon(painterResource(R.drawable.ic_close), texts["work:board.filter.clear"], Modifier.size(18.dp)) } }
                    },
                )
            }
            content?.options?.takeIf { it.anything() }?.let { FilterButton(picks.count(String::isNotEmpty)) { filtering = true } }
        }
        HorizontalDivider()
        PullToRefreshBox(
            isRefreshing = refreshing,
            onRefresh = {
                refreshing = true
                scope.launch {
                    try {
                        repository.core().reloadMyWork()
                    } finally {
                        refreshing = false
                    }
                }
            },
            modifier = Modifier.fillMaxSize(),
        ) {
            val shown = content
            // Always something that scrolls: it is what lets the empty and the failed ones be pulled too.
            LazyColumn(Modifier.fillMaxSize().testTag("work-list"), contentPadding = PaddingValues(horizontal = 16.dp, vertical = 8.dp)) {
                when {
                    shown == null -> skeleton(texts)
                    shown.groups.isNotEmpty() -> {
                        item(key = "grouping") {
                            Grouping(byDate == true) { chosen ->
                                byDate = chosen
                                scope.launch { repository.core().setWorkByDate(chosen) }
                            }
                        }
                        groups(shown) { navigator.open(Route.Task(it)) }
                    }
                    filter.narrows() && state.tasks.isNotEmpty() -> message(texts["work:board.filter.noMatch"], texts["work:board.filter.clear"]) {
                        query = ""
                        picks = listOf("", "", "", "", "")
                    }
                    state.error != null -> message(texts[shown.emptyReason], texts["nav:updater.retry"]) { scope.launch { repository.core().openWorkspace() } }
                    stage.orgs.currentOrgId == null -> message(texts["common:misc.noOrgsYet"])
                    state.loading || state.loadedKey == null -> skeleton(texts)
                    else -> message(texts[shown.emptyReason])
                }
            }
        }
    }
    content?.takeIf { filtering }?.let { shown ->
        FilterSheet(shown.options, picks, shown.groups.sumOf { it.rows.size }, shown.total, onPicks = { picks = it }) { filtering = false }
    }
    if (writing) {
        NewTaskScreen(onClose = { writing = false }) { id ->
            writing = false
            navigator.open(Route.Task(id))
        }
    }
}

@Composable
private fun Grouping(byDate: Boolean, choose: (Boolean) -> Unit) {
    val texts = LocalTexts.current
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        FilterChip(!byDate, { choose(false) }, { Text(texts["work:myWork.grouping.space"], Modifier.padding(vertical = 6.dp)) })
        FilterChip(byDate, { choose(true) }, { Text(texts["work:myWork.grouping.date"], Modifier.padding(vertical = 6.dp)) })
    }
}

/** The web's header on a phone: what is in view, where it looks and which tasks, in two rows. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun WorkHeader(bell: @Composable () -> Unit, stage: Stage.Ready, count: Int?, onNew: () -> Unit, onScope: (WorkScope?) -> Unit, onLens: (WorkLens) -> Unit, onClosed: (Boolean) -> Unit) {
    val texts = LocalTexts.current
    val state = stage.myWork
    val quiet = MaterialTheme.colorScheme.onSurfaceVariant
    var choosingScope by rememberSaveable { mutableStateOf(false) }
    Column(Modifier.padding(horizontal = 16.dp)) {
        Row(Modifier.heightIn(min = 48.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
            Text(texts["work:myWork.title"], style = MaterialTheme.typography.titleLarge, modifier = Modifier.semantics { heading() })
            Text(count?.let { texts.count("work:myWork.visible", it) } ?: "…", style = MaterialTheme.typography.bodyMedium, color = quiet, modifier = Modifier.weight(1f))
            bell()
            IconToggleButton(state.includeClosed, onClosed) {
                Icon(
                    painterResource(if (state.includeClosed) R.drawable.ic_eye else R.drawable.ic_eye_off),
                    texts["work:myWork.showFinished"],
                    Modifier.size(20.dp),
                    if (state.includeClosed) MaterialTheme.colorScheme.primary else quiet,
                )
            }
            IconButton(onNew) { Icon(painterResource(R.drawable.ic_plus), texts["work:myWork.newTask"], Modifier.size(22.dp), MaterialTheme.colorScheme.primary) }
        }
        // With large text the two do not fit side by side: the second one goes under, neither is cut.
        FlowRow(Modifier.fillMaxWidth(), Arrangement.spacedBy(4.dp), itemVerticalAlignment = Alignment.CenterVertically) {
            Choice(state.scope?.name ?: texts["work:myWork.everywhere"], texts["work:myWork.scopePicker"], icon = R.drawable.ic_folder) { choosingScope = true }
            Text("·", color = quiet)
            LensPicker(state.lens, onLens)
        }
    }
    HorizontalDivider()
    if (choosingScope) ScopeSheet(stage, onDismiss = { choosingScope = false }) { choosingScope = false; onScope(it) }
}

@Composable
private fun LensPicker(lens: WorkLens, onLens: (WorkLens) -> Unit) {
    val texts = LocalTexts.current
    var open by remember { mutableStateOf(false) }
    fun name(of: WorkLens) = texts["work:myWork.lens.${LENSES.first { it.first == of }.second}"]
    Box {
        Choice(name(lens), texts["work:myWork.lensPicker"], strong = true) { open = true }
        DropdownMenu(open, onDismissRequest = { open = false }, shape = CardShape, border = BorderStroke(1.dp, MaterialTheme.colorScheme.outlineVariant)) {
            for ((option, _) in LENSES) {
                DropdownMenuItem(
                    text = { Text(name(option), fontWeight = if (option == lens) FontWeight.Medium else null) },
                    onClick = { open = false; if (option != lens) onLens(option) },
                    trailingIcon = { if (option == lens) Icon(painterResource(R.drawable.ic_check), null, Modifier.size(18.dp), MaterialTheme.colorScheme.primary) },
                    modifier = Modifier.semantics { selected = option == lens },
                )
            }
        }
    }
}

/** A choice read as a label and not as a form field, as on the web. */
@Composable
private fun Choice(value: String, hint: String, modifier: Modifier = Modifier, icon: Int? = null, strong: Boolean = false, onClick: () -> Unit) {
    val quiet = MaterialTheme.colorScheme.onSurfaceVariant
    Row(
        modifier.clip(ControlShape).clickable(onClickLabel = hint, role = Role.DropdownList, onClick = onClick).heightIn(min = 48.dp).padding(horizontal = 4.dp),
        Arrangement.spacedBy(6.dp),
        Alignment.CenterVertically,
    ) {
        icon?.let { Icon(painterResource(it), null, Modifier.size(18.dp), quiet) }
        Text(value, Modifier.weight(1f, fill = false), style = if (strong) MaterialTheme.typography.labelLarge else MaterialTheme.typography.bodyMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
        Icon(painterResource(R.drawable.ic_down), null, Modifier.size(16.dp), quiet)
    }
}

private fun LazyListScope.groups(content: WorkContent, onOpen: (String) -> Unit) {
    for (group in content.groups) {
        item(key = "space-${group.spaceId}") {
            Text(
                "${group.name.uppercase()} · ${group.rows.size}",
                style = MaterialTheme.typography.labelMedium.copy(letterSpacing = 0.025.em),
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.padding(top = 12.dp, bottom = 6.dp).semantics { heading() },
            )
        }
        itemsIndexed(group.rows, key = { _, row -> row.id }) { index, row ->
            Row(row, first = index == 0, last = index == group.rows.lastIndex) { onOpen(row.id) }
        }
    }
}

/** The web cuts the title to fit one line; here it is whole, with the rest below. */
@Composable
private fun Row(row: WorkRow, first: Boolean, last: Boolean, onOpen: () -> Unit) {
    val quiet = MaterialTheme.colorScheme.onSurfaceVariant
    val line = MaterialTheme.colorScheme.outlineVariant
    val small = MaterialTheme.typography.bodySmall
    val top = if (first) 14.dp else 0.dp
    val bottom = if (last) 14.dp else 0.dp
    val shape = RoundedCornerShape(topStart = top, topEnd = top, bottomStart = bottom, bottomEnd = bottom)
    Column(Modifier.fillMaxWidth().clip(shape).background(line).padding(start = 1.dp, end = 1.dp, top = 1.dp, bottom = if (last) 1.dp else 0.dp).clip(shape).background(LocalPalette.current.card)) {
        Column(Modifier.fillMaxWidth().clickable(role = Role.Button, onClick = onOpen).padding(horizontal = 12.dp, vertical = 11.dp), Arrangement.spacedBy(8.dp)) {
            row.parent?.let { Text(it, style = small, color = quiet, maxLines = 1, overflow = TextOverflow.Ellipsis) }
            Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                Text(row.title, Modifier.weight(1f), if (row.finished) quiet else Color.Unspecified, style = MaterialTheme.typography.bodyMedium, maxLines = 3, overflow = TextOverflow.Ellipsis)
                // The day comes said from the core: `dueAt` is a date kept as an
                // instant, and the phone's calendar would move it.
                row.due?.let { due ->
                    Text(due.text, Modifier.alignByBaseline(), if (row.finished) quiet else dueColour(due.state), style = small, fontWeight = if (!row.finished && (due.state == DueState.TODAY || due.state.late)) FontWeight.Medium else null)
                }
            }
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                Text("#${row.seq}", style = small, fontFamily = Mono, color = quiet)
                PriorityPill(row.priority)
                if (row.finished) Text(statusLabel(LocalTexts.current.locale, row.status), style = small, color = LocalPalette.current.success)
                Text(row.list, Modifier.weight(1f), quiet, style = small, textAlign = TextAlign.End, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
        }
    }
}

private val DueState.late get() = this == DueState.OVERDUE || this == DueState.YESTERDAY

@Composable
internal fun dueColour(state: DueState): Color = when (state) {
    DueState.OVERDUE, DueState.YESTERDAY -> LocalPalette.current.destructive
    DueState.TODAY, DueState.TOMORROW -> LocalPalette.current.warning
    DueState.LATER -> MaterialTheme.colorScheme.onSurfaceVariant
}

@Composable
internal fun PriorityPill(priority: String) {
    val palette = LocalPalette.current
    val tone = when (priority) {
        "urgent" -> palette.destructive
        "high" -> palette.warning
        "normal" -> palette.info
        "low" -> palette.mutedForeground
        else -> return
    }
    Row(Modifier.background(tone.copy(alpha = 0.15f), CircleShape).padding(horizontal = 8.dp, vertical = 2.dp), Arrangement.spacedBy(5.dp), Alignment.CenterVertically) {
        Box(Modifier.size(6.dp).background(tone, CircleShape))
        Text(LocalTexts.current["work:taskPriority.$priority"], style = MaterialTheme.typography.labelMedium, color = tone)
    }
}

internal fun LazyListScope.message(phrase: String, action: String? = null, onAction: () -> Unit = {}) {
    item(key = "message") {
        Column(Modifier.fillMaxWidth().padding(vertical = 64.dp), Arrangement.spacedBy(16.dp), Alignment.CenterHorizontally) {
            Text(phrase, color = MaterialTheme.colorScheme.onSurfaceVariant, textAlign = TextAlign.Center)
            action?.let { Button(onAction, shape = ControlShape) { Text(it) } }
        }
    }
}

/** The shape of what is coming, so the screen does not jump when it does. */
internal fun LazyListScope.skeleton(texts: Texts) {
    item(key = "skeleton") {
        val pulse by rememberInfiniteTransition(label = "skeleton").animateFloat(0.4f, 0.9f, infiniteRepeatable(tween(800), RepeatMode.Reverse), label = "pulse")
        val bar = MaterialTheme.colorScheme.outlineVariant
        Column(Modifier.fillMaxWidth().alpha(pulse).semantics { contentDescription = texts["work:tree.loading"] }, Arrangement.spacedBy(12.dp)) {
            repeat(2) {
                Box(Modifier.padding(top = 12.dp).size(120.dp, 12.dp).background(bar, CircleShape))
                repeat(3) { Box(Modifier.fillMaxWidth().height(64.dp).background(bar, RoundedCornerShape(14.dp))) }
            }
        }
    }
}

/** The web keeps the bell on top of every screen; here it is on the first one, with its number. */
@Composable
private fun Bell(repository: CoreRepository, stage: Stage.Ready) {
    val texts = LocalTexts.current
    val navigator = LocalNavigator.current
    val changes by repository.changes.collectAsStateWithLifecycle()
    val unread by produceState(0L, changes) {
        value = repository.core().inboxView(texts.locale, InboxTab.ALL, emptyList()).takeIf { it.visit == stage.visit }?.unread ?: 0L
    }
    IconButton({ navigator.open(Route.Inbox) }) {
        Box {
            Icon(painterResource(R.drawable.ic_bell), texts["notifications:title"], Modifier.size(20.dp), MaterialTheme.colorScheme.onSurfaceVariant)
            if (unread > 0) Badge(if (unread > 99) "99+" else unread.toString(), Modifier.align(Alignment.TopEnd).offset(10.dp, (-8).dp))
        }
    }
}
