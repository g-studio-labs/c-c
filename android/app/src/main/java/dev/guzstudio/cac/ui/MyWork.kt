package dev.guzstudio.cac.ui

import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.relocation.BringIntoViewRequester
import androidx.compose.foundation.relocation.bringIntoViewRequester
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.guzstudio.cac.data.CoreRepository
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.cac_core.DueState
import uniffi.cac_core.MyWorkState
import uniffi.cac_core.OrgsState
import uniffi.cac_core.Session
import uniffi.cac_core.TaskFilter
import uniffi.cac_core.WorkGroup
import uniffi.cac_core.WorkLens
import uniffi.cac_core.WorkRow

private val LENSES = listOf(
    WorkLens.ASSIGNED to "assigned",
    WorkLens.CREATED to "created",
    WorkLens.WATCHING to "watching",
    WorkLens.CLIENTS to "clients",
    WorkLens.ALL to "all",
)

private val EVERYTHING = TaskFilter(query = "", assignee = "", priority = "", tag = "", category = "", area = "")

/** What the list says, all of it from the core and from the same moment. */
private class WorkContent(val groups: List<WorkGroup>, val emptyReason: String, val finished: Map<String, String>)

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun MyWorkScreen(repository: CoreRepository, session: Session) {
    val texts = LocalTexts.current
    val scope = rememberCoroutineScope()
    val opened by repository.opened.collectAsStateWithLifecycle()
    val work by repository.myWork.collectAsStateWithLifecycle()
    val orgs by repository.orgs.collectAsStateWithLifecycle()
    val tree by repository.tree.collectAsStateWithLifecycle()
    var refreshing by remember { mutableStateOf(false) }
    var content by remember { mutableStateOf<WorkContent?>(null) }
    val state = work ?: return

    // The organization decides what «today» is, and the tree the order of the spaces.
    LaunchedEffect(state, orgs, tree?.spaces, texts) {
        val core = repository.core()
        content = withContext(Dispatchers.Default) {
            WorkContent(
                groups = core.myWorkGroups(EVERYTHING, texts.locale),
                emptyReason = core.myWorkEmptyReason(),
                finished = state.tasks.filter { it.status == "resolved" || it.status == "closed" }.associate { it.id to it.statusName },
            )
        }
    }

    Column(Modifier.fillMaxSize()) {
        LensBar(state, onLens = { scope.launch { repository.core().showLens(it) } }, onClosed = { scope.launch { repository.core().showClosed(it) } })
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
            LazyColumn(Modifier.fillMaxSize().testTag("work-list"), contentPadding = PaddingValues(16.dp)) {
                when {
                    shown == null -> skeleton(texts)
                    shown.groups.isNotEmpty() -> groups(shown)
                    state.error != null -> message(texts[shown.emptyReason], texts["nav:updater.retry"]) { scope.launch { repository.core().openWorkspace() } }
                    state.loading || (opened != session.id && state.loadedKey == null) -> skeleton(texts)
                    else -> withoutRows(orgs, shown, texts) { scope.launch { repository.core().openWorkspace() } }
                }
            }
        }
    }
}

private fun LazyListScope.withoutRows(orgs: OrgsState?, content: WorkContent, texts: Texts, retry: () -> Unit) = when {
    orgs?.currentOrgId != null -> message(texts[content.emptyReason])
    orgs?.error != null -> message(texts["common:last.requestsFailing"], texts["nav:updater.retry"], retry)
    else -> message(texts["common:misc.noOrgsYet"])
}

@Composable
private fun LensBar(state: MyWorkState, onLens: (WorkLens) -> Unit, onClosed: (Boolean) -> Unit) {
    val texts = LocalTexts.current
    Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(horizontal = 16.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
        for ((lens, name) in LENSES) {
            val place = remember { BringIntoViewRequester() }
            // The core remembers the lens between starts, and it may be past the edge.
            LaunchedEffect(state.lens == lens) { if (state.lens == lens) place.bringIntoView() }
            FilterChip(state.lens == lens, onClick = { onLens(lens) }, label = { Text(texts["work:myWork.lens.$name"]) }, modifier = Modifier.bringIntoViewRequester(place))
        }
        Box(Modifier.width(1.dp).height(24.dp).background(MaterialTheme.colorScheme.outlineVariant))
        FilterChip(state.includeClosed, onClick = { onClosed(!state.includeClosed) }, label = { Text(texts["work:myWork.showFinished"]) })
    }
}

private fun LazyListScope.groups(content: WorkContent) {
    for (group in content.groups) {
        item(key = "space-${group.spaceId}") {
            Text(
                "${group.name} · ${group.rows.size}",
                style = MaterialTheme.typography.labelLarge,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.padding(top = 12.dp, bottom = 6.dp).semantics { heading() },
            )
        }
        itemsIndexed(group.rows, key = { _, row -> row.id }) { index, row ->
            Row(row, content.finished[row.id], first = index == 0, last = index == group.rows.lastIndex)
        }
    }
}

@Composable
private fun Row(row: WorkRow, finished: String?, first: Boolean, last: Boolean) {
    val quiet = MaterialTheme.colorScheme.onSurfaceVariant
    val shape = RoundedCornerShape(
        topStart = if (first) 14.dp else 0.dp, topEnd = if (first) 14.dp else 0.dp,
        bottomStart = if (last) 14.dp else 0.dp, bottomEnd = if (last) 14.dp else 0.dp,
    )
    Column(Modifier.fillMaxWidth().clip(shape).background(LocalPalette.current.card)) {
        if (!first) HorizontalDivider()
        Column(Modifier.padding(horizontal = 14.dp, vertical = 12.dp).semantics(mergeDescendants = true) {}, Arrangement.spacedBy(6.dp)) {
            row.parent?.let { Text(it, style = MaterialTheme.typography.bodySmall, color = quiet, maxLines = 1, overflow = TextOverflow.Ellipsis) }
            Text(row.title, style = MaterialTheme.typography.bodyLarge, maxLines = 3, overflow = TextOverflow.Ellipsis, color = if (finished == null) Color.Unspecified else quiet)
            Row(horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically) {
                Text("#${row.seq}", style = MaterialTheme.typography.bodySmall, fontFamily = FontFamily.Monospace, color = quiet)
                Priority(row.priority)
                finished?.let { Text(it, style = MaterialTheme.typography.bodySmall, color = LocalPalette.current.success) }
                Text(row.list, style = MaterialTheme.typography.bodySmall, color = quiet, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
                // The day comes said from the core: `dueAt` is a date kept as an
                // instant, and the phone's calendar would move it.
                row.due?.let { due ->
                    Text(due.text, style = MaterialTheme.typography.bodySmall, color = if (finished == null) dueColour(due.state) else quiet, fontWeight = if (finished == null && (due.state == DueState.TODAY || due.state.late)) FontWeight.Medium else null)
                }
            }
        }
    }
}

private val DueState.late get() = this == DueState.OVERDUE || this == DueState.YESTERDAY

@Composable
private fun dueColour(state: DueState): Color = when (state) {
    DueState.OVERDUE, DueState.YESTERDAY -> LocalPalette.current.destructive
    DueState.TODAY, DueState.TOMORROW -> LocalPalette.current.warning
    DueState.LATER -> MaterialTheme.colorScheme.onSurfaceVariant
}

@Composable
private fun Priority(priority: String) {
    val palette = LocalPalette.current
    val tone = when (priority) {
        "urgent" -> palette.destructive
        "high" -> palette.warning
        "normal" -> palette.info
        "low" -> palette.mutedForeground
        else -> return
    }
    Row(horizontalArrangement = Arrangement.spacedBy(5.dp), verticalAlignment = Alignment.CenterVertically) {
        Box(Modifier.size(6.dp).background(tone, CircleShape))
        Text(LocalTexts.current["work:taskPriority.$priority"], style = MaterialTheme.typography.bodySmall, color = tone)
    }
}

private fun LazyListScope.message(phrase: String, action: String? = null, onAction: () -> Unit = {}) {
    item(key = "message") {
        Column(Modifier.fillMaxWidth().padding(vertical = 64.dp), Arrangement.spacedBy(16.dp), Alignment.CenterHorizontally) {
            Text(phrase, color = MaterialTheme.colorScheme.onSurfaceVariant, textAlign = TextAlign.Center)
            action?.let { Button(onAction) { Text(it) } }
        }
    }
}

/** The shape of what is coming, so the screen does not jump when it does. */
private fun LazyListScope.skeleton(texts: Texts) {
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
