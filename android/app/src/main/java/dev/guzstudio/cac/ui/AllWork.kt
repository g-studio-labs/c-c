package dev.guzstudio.cac.ui

import androidx.compose.foundation.background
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
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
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
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import dev.guzstudio.cac.R
import dev.guzstudio.cac.core.CacCore
import dev.guzstudio.cac.core.WorkList
import dev.guzstudio.cac.core.statusLabel
import dev.guzstudio.cac.data.CoreRepository
import dev.guzstudio.cac.data.Stage
import java.time.LocalDate
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.cac_core.DueState
import uniffi.cac_core.FilterOptions
import uniffi.cac_core.OrgMember
import uniffi.cac_core.OutlineRow
import uniffi.cac_core.WorkSection

private val NO_PICKS = listOf("", "", "", "", "")

private class Listed(val list: WorkList, val options: FilterOptions)

/** Everything assigned (or whatever the filters ask), folded by space. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun AllWorkScreen(repository: CoreRepository, stage: Stage.Ready, search: Boolean) {
    val texts = LocalTexts.current
    val navigator = LocalNavigator.current
    val scope = rememberCoroutineScope()
    val state = stage.myWork
    var refreshing by remember { mutableStateOf(false) }
    var listed by remember { mutableStateOf<Listed?>(null) }
    var query by rememberSaveable { mutableStateOf("") }
    var writing by rememberSaveable { mutableStateOf(false) }
    // What was picked belongs to what is in view, as on the web: moving elsewhere
    // with a filter on would leave the list empty without saying why.
    var picks by rememberSaveable(state.scope?.id, stage.orgs.currentOrgId) { mutableStateOf(NO_PICKS) }
    var filtering by rememberSaveable { mutableStateOf(false) }
    var choosingScope by rememberSaveable { mutableStateOf(false) }
    var byDate by remember { mutableStateOf<Boolean?>(null) }
    var toggled by remember { mutableIntStateOf(0) }
    var only by rememberSaveable(stage.orgs.currentOrgId) { mutableStateOf<String?>(null) }
    val members by produceState(emptyList<OrgMember>(), stage.orgs.currentOrgId) { value = repository.core().workMembers() }
    val filter = workFilter(query, picks)
    val focus = remember { FocusRequester() }
    var asked by rememberSaveable { mutableStateOf(false) }
    LaunchedEffect(Unit) {
        byDate = repository.core().workByDate()
        if (search && !asked) {
            asked = true
            focus.requestFocus()
        }
    }

    LaunchedEffect(state, stage.orgs, stage.tree.spaces, texts, filter, members, byDate, toggled) {
        val core = repository.core()
        val dated = byDate ?: return@LaunchedEffect
        // The phone's own day: what is «today» in an agenda is where its reader is.
        val today = LocalDate.now().toString()
        listed = withContext(Dispatchers.Default) { Listed(core.workList(filter, texts.locale, dated, today), core.myWorkFilterOptions(members, filter)) }
    }

    fun clear() {
        query = ""
        picks = NO_PICKS
        scope.launch { repository.core().clearWorkFilters() }
    }

    Column(Modifier.fillMaxSize()) {
        Row(Modifier.fillMaxWidth().heightIn(min = 48.dp).padding(start = 4.dp, end = 8.dp), Arrangement.spacedBy(4.dp), Alignment.CenterVertically) {
            IconButton(navigator::back) { Icon(painterResource(R.drawable.ic_back), texts.resource(R.string.back), Modifier.size(22.dp)) }
            Text(texts["work:myWork.everywhere"], Modifier.weight(1f).semantics { heading() }, style = MaterialTheme.typography.titleLarge)
            FilterButton(listed?.list?.filters?.toInt() ?: 0) { filtering = true }
            IconButton({ writing = true }) { Icon(painterResource(R.drawable.ic_plus), texts["work:myWork.newTask"], Modifier.size(22.dp), MaterialTheme.colorScheme.primary) }
        }
        Box(Modifier.padding(horizontal = 16.dp, vertical = 6.dp)) {
            Field(
                value = query,
                onChange = { query = it },
                placeholder = texts["work:board.filter.search"],
                icon = R.drawable.ic_search,
                keyboard = KeyboardOptions(imeAction = ImeAction.Search),
                modifier = Modifier.focusRequester(focus).testTag("work-search"),
                trailing = if (query.isEmpty()) null else {
                    { IconButton(onClick = { query = "" }) { Icon(painterResource(R.drawable.ic_close), texts["work:board.filter.clear"], Modifier.size(18.dp)) } }
                },
            )
        }
        val filters = listed?.list?.filters?.toInt() ?: 0
        if (filters > 0) FiltersOn(filters, ::clear)
        val sections = listed?.list?.sections.orEmpty()
        // By date a section is a day, not a space.
        val spaces = if (byDate == true) emptyList() else sections
        // The one picked may have run out of tasks, or the search left it with none.
        val picked = spaces.find { it.id == only }
        if (spaces.size > 1) SpacePicker(spaces, picked?.id) { only = it }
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
            val shown = listed?.list
            val place = rememberLazyListState()
            // Always something that scrolls: it is what lets the empty and the failed ones be pulled too.
            LazyColumn(Modifier.fillMaxSize().testTag("work-list"), place, contentPadding = PaddingValues(horizontal = 16.dp, vertical = 8.dp)) {
                when {
                    shown == null -> skeleton(texts)
                    shown.sections.isNotEmpty() -> {
                        fun change(how: suspend (CacCore) -> Unit) {
                            scope.launch {
                                how(repository.core())
                                toggled++
                            }
                        }
                        sections(
                            picked?.let { listOf(it.copy(open = true, folded = false, foldable = false)) } ?: shown.sections,
                            byDate == true,
                            fold = { id -> change { it.foldWorkSpace(id) } },
                            more = { id ->
                                change {
                                    // What was being read goes away: without this the list lands spaces below.
                                    headerToReturnTo(shown.sections, id, place.firstVisibleItemIndex)?.let { at -> place.scrollToItem(at) }
                                    it.toggleWorkSpace(id)
                                }
                            },
                        ) { navigator.open(Route.Task(it)) }
                    }
                    filter.narrows() && state.tasks.isNotEmpty() -> message(texts["work:board.filter.noMatch"], texts["work:board.filter.clear"], ::clear)
                    state.error != null -> message(texts[shown.emptyReason], texts["nav:updater.retry"]) { scope.launch { repository.core().openWorkspace() } }
                    stage.orgs.currentOrgId == null -> message(texts["common:misc.noOrgsYet"])
                    state.loading || state.loadedKey == null -> skeleton(texts)
                    else -> message(texts[shown.emptyReason])
                }
            }
        }
    }
    listed?.takeIf { filtering && !choosingScope }?.let { now ->
        FilterSheet(
            now.options,
            picks,
            now.list.shown.toInt(),
            now.list.total.toInt(),
            now.list.filters.toInt(),
            state,
            byDate == true,
            onPicks = { picks = it },
            onScope = { choosingScope = true },
            onLens = { scope.launch { repository.core().showLens(it) } },
            onClosed = { scope.launch { repository.core().showClosed(it) } },
            onByDate = {
                byDate = it
                scope.launch { repository.core().setWorkByDate(it) }
            },
            onClear = ::clear,
        ) { filtering = false }
    }
    if (choosingScope) {
        ScopeSheet(stage, onDismiss = { choosingScope = false }) {
            choosingScope = false
            scope.launch { repository.core().showScope(it) }
        }
    }
    if (writing) {
        NewTaskScreen(onClose = { writing = false }) { id ->
            writing = false
            navigator.open(Route.Task(id))
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun FiltersOn(count: Int, onClear: () -> Unit) {
    val texts = LocalTexts.current
    // With large text the two do not fit side by side: the second one goes under.
    FlowRow(Modifier.fillMaxWidth().padding(horizontal = 16.dp), Arrangement.SpaceBetween, itemVerticalAlignment = Alignment.CenterVertically) {
        Text(texts.count("work:myWork.filtersSet", count), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.primary)
        TextButton(onClear) { Text(texts["work:board.filter.clear"]) }
    }
}

/** One tap to a space, without scrolling past the ones before it. */
@Composable
private fun SpacePicker(spaces: List<WorkSection>, picked: String?, pick: (String?) -> Unit) {
    val texts = LocalTexts.current
    LazyRow(Modifier.fillMaxWidth().testTag("work-spaces"), contentPadding = PaddingValues(horizontal = 16.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        item(key = "all") { FilterChip(picked == null, { pick(null) }, { Text(texts["work:myWork.lens.all"]) }) }
        items(spaces, key = { it.id }) { space ->
            FilterChip(picked == space.id, { pick(if (picked == space.id) null else space.id) }, { Text("${space.name} · ${space.count}") })
        }
    }
}

/** Where the header of a space about to show fewer tasks is, when it is already out of sight above. */
internal fun headerToReturnTo(sections: List<WorkSection>, id: String, firstVisible: Int): Int? {
    var at = 0
    for (section in sections) {
        if (section.id == id) return at.takeIf { section.open && it < firstVisible }
        at += itemCount(section)
    }
    return null
}

/** How many items [sections] draws for one. */
private fun itemCount(section: WorkSection): Int = when {
    section.folded -> 1
    else -> 1 + (if (section.open) section.rows else section.first).size + (if (section.foldable && section.hidden > 0) 1 else 0)
}

private fun LazyListScope.sections(sections: List<WorkSection>, byDate: Boolean, fold: (String) -> Unit, more: (String) -> Unit, onOpen: (String) -> Unit) {
    for (section in sections) {
        item(key = "section-${section.id}") { Header(section) { fold(section.id) } }
        if (section.folded) continue
        val rows = if (section.open) section.rows else section.first
        itemsIndexed(rows, key = { _, line -> line.row.id }) { index, line ->
            TaskRow(line, byDate, first = index == 0, last = index == rows.lastIndex) { onOpen(line.row.id) }
        }
        if (section.foldable && section.hidden > 0) {
            item(key = "more-${section.id}") {
                val texts = LocalTexts.current
                val label = if (section.open) texts["common:deploy.showLess"] else texts["common:deploy.showMore"].replace("{{count}}", "${section.hidden}")
                TextButton({ more(section.id) }, Modifier.heightIn(min = 48.dp)) {
                    // Heard out of its place, it has to say whose tasks they are.
                    Text(label, Modifier.semantics { contentDescription = "$label, ${section.name}" })
                }
            }
        }
    }
}

@Composable
private fun Header(section: WorkSection, toggle: () -> Unit) {
    val texts = LocalTexts.current
    val quiet = MaterialTheme.colorScheme.onSurfaceVariant
    val fold = if (!section.foldable) Modifier else Modifier
        .clip(ControlShape)
        .clickable(role = Role.Button, onClick = toggle)
        .semantics { stateDescription = texts.resource(if (section.folded) R.string.section_folded else R.string.section_open) }
    Row(
        Modifier.fillMaxWidth().then(fold).heightIn(min = if (section.foldable) 48.dp else 36.dp).padding(vertical = 6.dp),
        Arrangement.spacedBy(8.dp),
        Alignment.CenterVertically,
    ) {
        if (section.foldable) Icon(painterResource(if (section.folded) R.drawable.ic_right else R.drawable.ic_down), null, Modifier.size(16.dp), quiet)
        Text(
            "${section.name.uppercase()} · ${section.count}",
            style = MaterialTheme.typography.labelMedium.copy(letterSpacing = 0.025.em),
            color = quiet,
            modifier = Modifier.weight(1f).semantics { heading() },
        )
    }
}

/** Two lines: the title; below, the state and the date. */
@Composable
private fun TaskRow(line: OutlineRow, byDate: Boolean, first: Boolean, last: Boolean, onOpen: () -> Unit) {
    val texts = LocalTexts.current
    val row = line.row
    val quiet = MaterialTheme.colorScheme.onSurfaceVariant
    val border = MaterialTheme.colorScheme.outlineVariant
    val small = MaterialTheme.typography.bodySmall
    val top = if (first) 14.dp else 0.dp
    val bottom = if (last) 14.dp else 0.dp
    val shape = RoundedCornerShape(topStart = top, topEnd = top, bottomStart = bottom, bottomEnd = bottom)
    // With large text one line holds too few letters to tell two tasks apart.
    val titleLines = if (LocalDensity.current.fontScale >= 1.3f) 2 else 1
    Column(Modifier.fillMaxWidth().clip(shape).background(border).padding(start = 1.dp, end = 1.dp, top = 1.dp, bottom = if (last) 1.dp else 0.dp).clip(shape).background(LocalPalette.current.card)) {
        Column(
            Modifier.fillMaxWidth().clickable(role = Role.Button, onClick = onOpen).heightIn(min = 48.dp)
                .padding(start = if (line.nested) 32.dp else 12.dp, end = 12.dp, top = 9.dp, bottom = 9.dp),
            Arrangement.spacedBy(4.dp),
        ) {
            row.parent?.let { Text(it, style = small, color = quiet, maxLines = 1, overflow = TextOverflow.Ellipsis) }
            Text(row.title, color = if (row.finished) quiet else Color.Unspecified, style = MaterialTheme.typography.bodyMedium, maxLines = titleLines, overflow = TextOverflow.Ellipsis)
            Facts {
                PriorityDot(row.priority)
                Text(statusLabel(texts.locale, row.status), style = small, color = if (row.finished) LocalPalette.current.success else quiet)
                // The day comes said from the core: `dueAt` is a date kept as an
                // instant, and the phone's calendar would move it.
                row.due?.let { due ->
                    val late = due.state == DueState.TODAY || due.state.late
                    Text("·", style = small, color = quiet)
                    Text(due.text, style = small, color = if (row.finished) quiet else dueColour(due.state), fontWeight = if (!row.finished && late) FontWeight.Medium else null)
                }
                line.progress?.let {
                    Text("·", style = small, color = quiet)
                    Text(it, style = small, color = quiet)
                }
                // By date the group no longer says where the task lives.
                if (byDate) {
                    Text("·", style = small, color = quiet)
                    Text(row.list, style = small, color = quiet, maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
            }
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Facts(content: @Composable () -> Unit) {
    FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), itemVerticalAlignment = Alignment.CenterVertically) { content() }
}

/** Only what asks to be seen before the rest; the other priorities are inside the task. */
@Composable
private fun PriorityDot(priority: String) {
    val palette = LocalPalette.current
    val tone = when (priority) {
        "urgent" -> palette.destructive
        "high" -> palette.warning
        else -> return
    }
    val name = LocalTexts.current["work:taskPriority.$priority"]
    Box(Modifier.size(8.dp).background(tone, CircleShape).semantics { contentDescription = name })
}
