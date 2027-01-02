package dev.guzstudio.cac.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.guzstudio.cac.R
import dev.guzstudio.cac.core.InboxDestination
import dev.guzstudio.cac.core.InboxView
import dev.guzstudio.cac.data.CoreRepository
import dev.guzstudio.cac.data.Stage
import kotlinx.coroutines.launch
import uniffi.cac_core.InboxGroup
import uniffi.cac_core.InboxIcon
import uniffi.cac_core.InboxRow
import uniffi.cac_core.InboxTab
import uniffi.cac_core.InboxTone

/** The web's bell panel, on a screen of its own: a phone has no room to hang it from the corner. */
@Composable
internal fun InboxScreen(repository: CoreRepository, stage: Stage.Ready) {
    val texts = LocalTexts.current
    val navigator = LocalNavigator.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var tab by rememberSaveable { mutableStateOf(InboxTab.ALL) }
    var expanded by rememberSaveable { mutableStateOf(emptyList<String>()) }
    val changes by repository.changes.collectAsStateWithLifecycle()
    val view by produceState<InboxView?>(null, changes, tab, expanded, texts) {
        value = repository.core().inboxView(texts.locale, tab, expanded)
    }
    LaunchedEffect(stage.visit) { repository.core().loadInbox() }
    val panel = view?.takeIf { it.visit == stage.visit }?.panel

    fun go(link: String, org: String) {
        scope.launch {
            when (val destination = repository.core().openNotice(link, org)) {
                InboxDestination.NoLink -> Unit
                is InboxDestination.Task -> navigator.open(Route.Task(destination.taskId))
                is InboxDestination.Chat -> navigator.open(routeTo(destination.conversation))
                InboxDestination.Requests -> navigator.open(Route.Requests)
                InboxDestination.Docs -> navigator.open(Route.Docs)
                InboxDestination.Call -> navigator.open(Route.Call)
                is InboxDestination.Browser -> if (!openInBrowser(context, destination.url)) notHere(context, texts)
                InboxDestination.Nowhere -> {
                    // A conversation not in the list may be a group one was taken out of.
                    val direct = directOf(link)
                    when (direct?.let { askForMissing(repository.core(), it) }) {
                        Missing.CLOSED -> toast(context, texts["chat:groupClosed"])
                        Missing.UNREACHED -> toast(context, texts["chat:couldNotLoad"])
                        Missing.THERE -> navigator.open(Route.Conversation("dm", direct))
                        Missing.ELSEWHERE, null -> notHere(context, texts)
                    }
                }
            }
        }
    }
    fun openRow(row: InboxRow) {
        repository.act { it.markNoticesRead(listOf(row.id)) }
        if (row.link.isNotEmpty()) go(row.link, row.orgId)
    }
    fun openGroup(group: InboxGroup) {
        // Opening the conversation is having read it, all of it.
        repository.act { it.markNoticeGroupRead(group.key) }
        if (group.link.isNotEmpty()) go(group.link, group.orgId)
    }

    Column(Modifier.fillMaxSize()) {
        Row(Modifier.fillMaxWidth().padding(start = 4.dp, end = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            IconButton(navigator::back) { Icon(painterResource(R.drawable.ic_back), texts.resource(R.string.back), Modifier.size(22.dp)) }
            Text(texts["notifications:title"], Modifier.weight(1f).semantics { heading() }, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.titleLarge)
            if (panel?.canMarkAll == true) {
                val markAll: () -> Unit = { repository.act { it.markAllNoticesRead() } }
                // With large text the words leave the title no room.
                if (LocalDensity.current.fontScale >= 1.3f) {
                    IconButton(markAll) { Icon(painterResource(R.drawable.ic_check_check), texts["notifications:markAllRead"], Modifier.size(22.dp), MaterialTheme.colorScheme.primary) }
                } else {
                    TextButton(markAll) { Text(texts["notifications:markAllRead"]) }
                }
            }
        }
        val tabs = listOf(InboxTab.ALL to "all", InboxTab.TALK to "talk", InboxTab.TASKS to "tasks", InboxTab.SYSTEM to "system")
        Segments(tabs.map { texts["notifications:tab.${it.second}"] to null }, tabs.indexOfFirst { it.first == tab }, Modifier.padding(horizontal = 16.dp, vertical = 8.dp)) { tab = tabs[it].first }
        LazyColumn(Modifier.fillMaxSize()) {
            when {
                panel == null || panel.loading -> skeleton(texts)
                panel.failed -> message(texts["common:last.requestsFailing"], texts["nav:updater.retry"]) { repository.act { it.loadInbox() } }
                panel.empty || (panel.unread.isEmpty() && panel.read.isEmpty()) -> message(texts["notifications:empty"])
                else -> {
                    groups(panel.unread, ::openRow, ::openGroup) { key -> expanded = if (key in expanded) expanded - key else expanded + key }
                    if (panel.read.isNotEmpty()) {
                        item(key = "read") {
                            Text(
                                texts["notifications:read"].uppercase(),
                                Modifier.padding(start = 16.dp, top = 16.dp, bottom = 4.dp).semantics { heading() },
                                MaterialTheme.colorScheme.onSurfaceVariant,
                                style = MaterialTheme.typography.labelSmall,
                            )
                        }
                        groups(panel.read, ::openRow, ::openGroup) { key -> expanded = if (key in expanded) expanded - key else expanded + key }
                    }
                }
            }
        }
    }
}

private fun LazyListScope.groups(list: List<InboxGroup>, open: (InboxRow) -> Unit, openGroup: (InboxGroup) -> Unit, toggle: (String) -> Unit) {
    items(list, key = { "${it.unread}:${it.key}" }) { group ->
        Column {
            if (group.alone) {
                group.rows.firstOrNull()?.let { NoticeRow(it.icon, it.tone, it.title, it.body, it.tag, it.agent, it.`when`, it.unread, null, { open(it) }) }
            } else {
                NoticeRow(group.icon, group.tone, group.title, group.detail, group.tag, group.agent, group.`when`, group.unread, group.count.toString(), { openGroup(group) }) {
                    val label = LocalTexts.current[if (group.expanded) "notifications:collapse" else "notifications:expand"].replace("{{name}}", group.title)
                    IconButton({ toggle(group.key) }) {
                        Icon(painterResource(if (group.expanded) R.drawable.ic_doc_chevron_down else R.drawable.ic_doc_chevron), label, Modifier.size(18.dp))
                    }
                }
                if (group.expanded) {
                    Column(Modifier.padding(start = 24.dp)) {
                        for (row in group.rows) NoticeRow(row.icon, row.tone, row.title, row.body, row.tag, row.agent, row.`when`, row.unread, null, { open(row) })
                        group.showing?.let { Text(it, Modifier.padding(horizontal = 16.dp, vertical = 8.dp), MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.bodySmall) }
                    }
                }
            }
            HorizontalDivider()
        }
    }
}

@Composable
private fun NoticeRow(
    icon: InboxIcon,
    tone: InboxTone,
    title: String,
    body: String,
    tag: String?,
    agent: Boolean,
    at: String,
    unread: Boolean,
    count: String?,
    onClick: () -> Unit,
    toggle: @Composable (() -> Unit)? = null,
) {
    val texts = LocalTexts.current
    val colours = MaterialTheme.colorScheme
    val quiet = colours.onSurfaceVariant
    Row(
        Modifier.fillMaxWidth().clickable(role = Role.Button, onClick = onClick).heightIn(min = 56.dp).padding(start = 16.dp, end = if (toggle == null) 16.dp else 4.dp, top = 8.dp, bottom = 8.dp),
        Arrangement.spacedBy(12.dp),
    ) {
        Box {
            Icon(painterResource(drawing(icon)), null, Modifier.padding(top = 2.dp).size(18.dp), colour(tone))
            // In the margin, where it lines up whether or not the row has an arrow.
            if (unread) {
                val label = texts["notifications:title"]
                Box(Modifier.offset((-12).dp, 7.dp).size(8.dp).semantics { contentDescription = label }) { Dot() }
            }
        }
        Column(Modifier.weight(1f), Arrangement.spacedBy(2.dp)) {
            Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(6.dp), Alignment.CenterVertically) {
                Text(title, Modifier.weight(1f, fill = false), maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodyMedium, fontWeight = if (unread) FontWeight.SemiBold else FontWeight.Normal)
                count?.let { Badge(it, quiet = !unread) }
            }
            if (body.isNotEmpty()) Text(body, color = quiet, style = MaterialTheme.typography.bodySmall, maxLines = 2, overflow = TextOverflow.Ellipsis)
            // Its own line: beside the title, on a phone, there is room for neither.
            val about = listOfNotNull(tag, texts["notifications:agent"].takeIf { agent }, at).distinct()
            Text(about.joinToString(" · "), color = quiet, style = MaterialTheme.typography.labelSmall)
        }
        toggle?.invoke()
    }
}

@Composable
private fun Dot() {
    val tone = MaterialTheme.colorScheme.primary
    androidx.compose.foundation.Canvas(Modifier.size(8.dp)) { drawCircle(tone) }
}

private fun drawing(icon: InboxIcon) = when (icon) {
    InboxIcon.MENTION -> R.drawable.ic_bell
    InboxIcon.DIRECT -> R.drawable.ic_chat
    InboxIcon.CHANNEL -> R.drawable.ic_hash
    InboxIcon.POST -> R.drawable.ic_megaphone
    InboxIcon.TASK -> R.drawable.ic_square_check
    InboxIcon.ASSIGNED -> R.drawable.ic_user_plus
    InboxIcon.REPORT -> R.drawable.ic_flag
    InboxIcon.REVIEW -> R.drawable.ic_check_check
    InboxIcon.AGENT -> R.drawable.ic_bot
    InboxIcon.MEETING -> R.drawable.ic_calendar
    InboxIcon.CI, InboxIcon.DEPLOY, InboxIcon.BACKUP -> R.drawable.ic_retry
    InboxIcon.TELEMETRY -> R.drawable.ic_offline
    InboxIcon.UNKNOWN -> R.drawable.ic_status
}

@Composable
private fun colour(tone: InboxTone) = when (tone) {
    InboxTone.PRIMARY -> MaterialTheme.colorScheme.primary
    InboxTone.MUTED -> MaterialTheme.colorScheme.onSurfaceVariant
    InboxTone.FOREGROUND -> MaterialTheme.colorScheme.onSurface
    InboxTone.WARNING -> LocalPalette.current.warning
    InboxTone.DANGER -> MaterialTheme.colorScheme.error
}
