package dev.guzstudio.cac.ui

import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.border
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
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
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
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.em
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.guzstudio.cac.R
import dev.guzstudio.cac.core.TodayScreen
import dev.guzstudio.cac.core.todayRefusal
import dev.guzstudio.cac.data.CoreRepository
import dev.guzstudio.cac.data.Stage
import java.time.LocalDate
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.cac_core.DueState
import uniffi.cac_core.InboxTab
import uniffi.cac_core.TodayBlock
import uniffi.cac_core.TodayOpened
import uniffi.cac_core.TodayPhase
import uniffi.cac_core.TodayRow
import uniffi.cac_core.TodayTarget

/** «My work» opens on «Today»: what the server's brief says, and the whole list one tap away. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun MyWorkScreen(repository: CoreRepository, stage: Stage.Ready) {
    val texts = LocalTexts.current
    val navigator = LocalNavigator.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var refreshing by remember { mutableStateOf(false) }
    var writing by rememberSaveable { mutableStateOf(false) }
    var refused by rememberSaveable { mutableStateOf<String?>(null) }
    val state = stage.myWork
    val changes by repository.changes.collectAsStateWithLifecycle()
    val day = LocalDate.now().toString()
    val screen by produceState<TodayScreen?>(null, changes, state, texts, day) {
        val core = repository.core()
        // One of another visit is of another person.
        value = withContext(Dispatchers.Default) { core.todayScreen(texts.locale, day) }.takeIf { it.visit == stage.visit }
    }
    LaunchedEffect(stage.visit) { repository.core().loadToday() }

    fun follow(target: TodayTarget) {
        scope.launch {
            when (val opened = repository.core().openToday(target)) {
                is TodayOpened.Refused -> refused = todayRefusal(texts.locale, opened.code)
                is TodayOpened.Outside -> if (!openInBrowser(context, opened.url)) notHere(context, texts)
                TodayOpened.Here -> when (target) {
                    is TodayTarget.Task -> navigator.open(Route.Task(target.taskId))
                    is TodayTarget.Request -> navigator.open(Route.Requests)
                    else -> Unit
                }
            }
        }
    }

    Column(Modifier.fillMaxSize()) {
        Column(Modifier.padding(horizontal = 16.dp)) {
            Row(Modifier.heightIn(min = 48.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
                Text(texts["work:brief.title"], style = MaterialTheme.typography.titleLarge, modifier = Modifier.semantics { heading() })
                Text(screen?.view?.day.orEmpty(), Modifier.weight(1f), MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.bodyMedium, maxLines = 1)
                Bell(repository, stage)
                IconButton({ navigator.open(Route.AllWork(search = true)) }) {
                    Icon(painterResource(R.drawable.ic_search), texts["work:board.filter.search"], Modifier.size(20.dp), MaterialTheme.colorScheme.onSurfaceVariant)
                }
                IconButton({ writing = true }) { Icon(painterResource(R.drawable.ic_plus), texts["work:myWork.newTask"], Modifier.size(22.dp), MaterialTheme.colorScheme.primary) }
            }
        }
        HorizontalDivider()
        PullToRefreshBox(
            isRefreshing = refreshing,
            onRefresh = {
                refreshing = true
                scope.launch {
                    try {
                        repository.core().loadToday()
                        repository.core().reloadMyWork()
                    } finally {
                        refreshing = false
                    }
                }
            },
            modifier = Modifier.weight(1f).fillMaxWidth(),
        ) {
            val view = screen?.view
            LazyColumn(Modifier.fillMaxSize().testTag("today-list"), contentPadding = PaddingValues(start = 16.dp, end = 16.dp, bottom = 16.dp)) {
                when {
                    stage.orgs.currentOrgId == null -> message(texts["common:misc.noOrgsYet"])
                    view == null || view.phase == TodayPhase.LOADING -> skeleton(texts)
                    else -> {
                        if (view.stale) item(key = "stale") { Note(texts["work:brief.stale"], MaterialTheme.colorScheme.error) }
                        when (view.phase) {
                            TodayPhase.FAILED -> message(texts["work:brief.failed"], texts["nav:updater.retry"]) { scope.launch { repository.core().loadToday() } }
                            TodayPhase.NO_BRIEF -> message(texts["work:brief.none"])
                            TodayPhase.EMPTY -> message(texts["work:brief.empty"])
                            else -> view.blocks.forEach { block(it, ::follow) }
                        }
                    }
                }
            }
        }
        HorizontalDivider()
        val waiting = state.loading || state.loadedKey == null || state.error != null
        Row(
            Modifier.fillMaxWidth().clickable(role = Role.Button) { navigator.open(Route.AllWork()) }.testTag("all-work").heightIn(min = 56.dp).padding(horizontal = 16.dp, vertical = 8.dp),
            Arrangement.spacedBy(8.dp),
            Alignment.CenterVertically,
        ) {
            Column(Modifier.weight(1f)) {
                val total = screen?.total?.takeUnless { waiting }
                Text(texts["work:myWork.everywhere"] + " · " + (total?.toString() ?: "…"), style = MaterialTheme.typography.labelLarge)
                val filters = screen?.filters?.toInt() ?: 0
                if (filters > 0) Text(texts.count("work:myWork.filtersSet", filters), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.primary)
            }
            Icon(painterResource(R.drawable.ic_right), null, Modifier.size(18.dp), MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }
    refused?.let { said ->
        AlertDialog(
            onDismissRequest = { refused = null },
            text = { Text(said) },
            confirmButton = { TextButton({ refused = null }) { Text(texts["work:requests.closeConfirm"]) } },
        )
    }
    if (writing) {
        NewTaskScreen(onClose = { writing = false }) { id ->
            writing = false
            navigator.open(Route.Task(id))
        }
    }
}

@Composable
private fun Note(text: String, colour: Color) {
    Text(text, Modifier.padding(top = 12.dp), colour, style = MaterialTheme.typography.bodySmall)
}

private fun LazyListScope.block(block: TodayBlock, follow: (TodayTarget) -> Unit) {
    item(key = "today-${block.key}") {
        Column(Modifier.padding(top = 16.dp)) {
            Text(
                "${block.title.uppercase()} · ${block.count}",
                style = MaterialTheme.typography.labelMedium.copy(letterSpacing = 0.025.em),
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.padding(bottom = 6.dp).semantics { heading() },
            )
            Column(Modifier.fillMaxWidth().clip(CardShape).border(1.dp, MaterialTheme.colorScheme.outlineVariant, CardShape).background(LocalPalette.current.card)) {
                block.rows.forEachIndexed { index, row ->
                    if (index > 0) HorizontalDivider()
                    Line(row) { follow(row.target) }
                }
            }
            block.more?.let { Text(it, Modifier.padding(start = 12.dp, top = 6.dp), MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.bodySmall) }
        }
    }
}

@Composable
private fun Line(row: TodayRow, onOpen: () -> Unit) {
    val quiet = MaterialTheme.colorScheme.onSurfaceVariant
    val leads = row.target != TodayTarget.Nowhere
    Column(
        Modifier.fillMaxWidth().then(if (leads) Modifier.clickable(role = Role.Button, onClick = onOpen) else Modifier).heightIn(min = 48.dp).padding(horizontal = 12.dp, vertical = 11.dp),
        Arrangement.spacedBy(4.dp, Alignment.CenterVertically),
    ) {
        Text(row.label, style = MaterialTheme.typography.bodyMedium, maxLines = 2, overflow = TextOverflow.Ellipsis)
        row.note?.let { Text(it, style = MaterialTheme.typography.bodySmall, color = if (row.overdue) LocalPalette.current.destructive else quiet) }
    }
}

internal val DueState.late get() = this == DueState.OVERDUE || this == DueState.YESTERDAY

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
