package dev.guzstudio.cac.ui

import android.text.format.DateFormat
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.guzstudio.cac.R
import dev.guzstudio.cac.core.CacException
import dev.guzstudio.cac.core.CommsView
import dev.guzstudio.cac.core.errorPhrase
import dev.guzstudio.cac.data.CoreRepository
import dev.guzstudio.cac.data.Stage
import java.util.Date
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.cac_core.CommsRow
import uniffi.cac_core.Conversation

/** An hour the way this phone writes it: 12 or 24, with its own separators. */
@Composable
internal fun phoneTime(millis: Long): String {
    val context = LocalContext.current
    return remember(millis, context) { DateFormat.getTimeFormat(context).format(Date(millis)) }
}

internal fun routeTo(conversation: Conversation): Route.Conversation = when (conversation) {
    is Conversation.Channel -> Route.Conversation("space", conversation.spaceId)
    is Conversation.Direct -> Route.Conversation("dm", conversation.conversationId)
}

internal fun conversationOf(route: Route.Conversation): Conversation =
    if (route.kind == "dm") Conversation.Direct(route.id) else Conversation.Channel(route.id)

/** The second tab of the web's bar on a phone: the channels and the direct conversations. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun CommsScreen(repository: CoreRepository, stage: Stage.Ready) {
    val texts = LocalTexts.current
    val navigator = LocalNavigator.current
    val scope = rememberCoroutineScope()
    val changes by repository.changes.collectAsStateWithLifecycle()
    var view by remember { mutableStateOf<CommsView?>(null) }
    var directs by rememberSaveable { mutableStateOf(false) }
    var query by rememberSaveable { mutableStateOf("") }
    var writingTo by rememberSaveable { mutableStateOf(false) }
    // The organization the new group is being written for.
    var creatingIn by rememberSaveable { mutableStateOf<String?>(null) }
    var refreshing by remember { mutableStateOf(false) }
    val hasPc = rememberHasPc(repository)

    LaunchedEffect(changes, query, texts) {
        view = withContext(Dispatchers.Default) { repository.core().commsView(query, texts.locale) }
    }
    LaunchedEffect(stage.orgs.currentOrgId) { repository.core().reloadComms() }

    val groups by repository.groups.work.collectAsStateWithLifecycle()
    val org = stage.orgs.currentOrgId
    // Its people are of that organization: the form does not follow to another.
    if (creatingIn != org) creatingIn = null
    val made = groups.of(stage.visit).creating[org]?.made
    LaunchedEffect(made) {
        if (made == null || org == null) return@LaunchedEffect
        repository.groups.forgetNew(org)
        // With the form closed the group is only one more in the list.
        if (creatingIn == org) {
            creatingIn = null
            navigator.open(routeTo(made))
        }
    }

    // One of another visit, or of the organization left behind, is not painted.
    val panel = view?.takeIf { it.visit == stage.visit && it.orgId == stage.orgs.currentOrgId }?.panel

    Column(Modifier.fillMaxSize()) {
        Segments(
            listOf(texts["nav:mobile.channels"] to panel?.channels?.badge, texts["nav:mobile.directs"] to panel?.directs?.badge),
            chosen = if (directs) 1 else 0,
            modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
        ) { directs = it == 1 }
        Field(
            value = query,
            onChange = { query = it },
            placeholder = texts["nav:comms.filter"],
            icon = R.drawable.ic_search,
            modifier = Modifier.padding(start = 16.dp, end = 16.dp, bottom = 10.dp).testTag("comms-filter"),
            trailing = if (query.isEmpty()) null else {
                { IconButton(onClick = { query = "" }) { Icon(painterResource(R.drawable.ic_close), texts["work:board.filter.clear"], Modifier.size(18.dp)) } }
            },
        )
        HorizontalDivider()
        PullToRefreshBox(
            isRefreshing = refreshing,
            onRefresh = {
                refreshing = true
                scope.launch {
                    try {
                        repository.core().reloadComms()
                    } finally {
                        refreshing = false
                    }
                }
            },
            modifier = Modifier.fillMaxSize(),
        ) {
            LazyColumn(Modifier.fillMaxSize().testTag("comms-list"), contentPadding = PaddingValues(vertical = 4.dp)) {
                if (panel == null) {
                    skeleton(texts)
                } else {
                    val rows = if (directs) panel.directs.rows else panel.channels.rows
                    // «Mi PC» se habla como un directo; la pantalla vive en MyPc.kt.
                    if (directs && hasPc && query.isBlank()) item(key = "my-pc") { MyPcRow { navigator.open(Route.MyPc) } }
                    items(rows, key = { it.conversation.toString() }) { row ->
                        val id = when (val of = row.conversation) {
                            is Conversation.Channel -> of.spaceId
                            is Conversation.Direct -> of.conversationId
                        }
                        CommsRowItem(row, view?.sentAt?.get(id)) { navigator.open(routeTo(row.conversation)) }
                        if (row.setApart) HorizontalDivider(Modifier.padding(horizontal = 16.dp, vertical = 4.dp))
                    }
                    when {
                        panel.nothingMatches -> message(texts["work:board.filter.noMatch"])
                        !directs && panel.noChannels -> message(texts["common:last.channelsInSpaces"])
                        directs && rows.isEmpty() && query.isBlank() -> message(texts["nav:comms.nothingToRead"])
                    }
                    if (directs && panel.offersNewConversation) {
                        item(key = "new") { NewRow(R.drawable.ic_user_plus, texts["nav:comms.newConversation"]) { writingTo = true } }
                    }
                    if (directs && panel.offersNewGroup) {
                        item(key = "new-group") { NewRow(R.drawable.ic_users, texts["chat:groupNew"]) { creatingIn = org } }
                    }
                }
            }
        }
    }

    if (writingTo) {
        PeopleSheet(repository, onDismiss = { writingTo = false }) { conversation ->
            writingTo = false
            navigator.open(routeTo(conversation))
        }
    }
    creatingIn?.let { of -> key(of) { NewGroupSheet(repository, stage.visit, of) { creatingIn = null } } }
}

@Composable
private fun NewRow(icon: Int, label: String, onClick: () -> Unit) {
    Row(
        Modifier.fillMaxWidth().clickable(role = Role.Button, onClick = onClick).heightIn(min = 56.dp).padding(horizontal = 16.dp, vertical = 8.dp),
        Arrangement.spacedBy(12.dp),
        Alignment.CenterVertically,
    ) {
        Icon(painterResource(icon), null, Modifier.size(20.dp), MaterialTheme.colorScheme.onSurfaceVariant)
        Text(label, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

/**
 * The web's switch, with what is unread on each side. Each option is as wide as
 * its name plus an even share of what is left; if they do not fit, it slides.
 */
@Composable
internal fun Segments(options: List<Pair<String, String?>>, chosen: Int, modifier: Modifier, onChoose: (Int) -> Unit) {
    BoxWithConstraints(modifier.fillMaxWidth().background(LocalPalette.current.muted, ControlShape).padding(2.dp)) {
        val room = constraints.maxWidth
        Layout(
            modifier = Modifier.horizontalScroll(rememberScrollState()).selectableGroup(),
            content = { options.forEachIndexed { index, option -> Segment(option.first, option.second, index == chosen) { onChoose(index) } } },
        ) { parts, _ ->
            val natural = parts.map { it.maxIntrinsicWidth(Constraints.Infinity) }
            val spare = (room - natural.sum()).coerceAtLeast(0)
            val widths = natural.mapIndexed { at, width -> width + spare / parts.size + if (at < spare % parts.size) 1 else 0 }
            val height = parts.mapIndexed { at, part -> part.minIntrinsicHeight(widths[at]) }.maxOrNull() ?: 0
            val placed = parts.mapIndexed { at, part -> part.measure(Constraints.fixed(widths[at], height)) }
            layout(widths.sum(), height) {
                var x = 0
                for (part in placed) {
                    part.placeRelative(x, 0)
                    x += part.width
                }
            }
        }
    }
}

@Composable
private fun Segment(name: String, badge: String?, on: Boolean, onChoose: () -> Unit) {
    val colours = MaterialTheme.colorScheme
    Row(
        Modifier.clip(ControlShape)
            .then(if (on) Modifier.background(colours.background).border(1.dp, colours.outlineVariant, ControlShape) else Modifier)
            .selectable(on, role = Role.Tab, onClick = onChoose).heightIn(min = 48.dp).padding(horizontal = 8.dp),
        Arrangement.spacedBy(6.dp, Alignment.CenterHorizontally),
        Alignment.CenterVertically,
    ) {
        Text(name, maxLines = 1, softWrap = false, style = MaterialTheme.typography.labelLarge, color = if (on) colours.onSurface else colours.onSurfaceVariant)
        badge?.let { Badge(it) }
    }
}

@Composable
internal fun Badge(count: String, modifier: Modifier = Modifier, quiet: Boolean = false) {
    val colours = MaterialTheme.colorScheme
    Box(modifier.heightIn(min = 18.dp).widthIn(min = 18.dp).background(if (quiet) colours.surfaceVariant else colours.primary, CircleShape).padding(horizontal = 5.dp), Alignment.Center) {
        Text(count, style = MaterialTheme.typography.labelSmall, color = if (quiet) colours.onSurfaceVariant else colours.onPrimary, maxLines = 1)
    }
}

@Composable
internal fun PresenceDot(present: Boolean, said: String) {
    val tone = if (present) LocalPalette.current.success else MaterialTheme.colorScheme.outline
    Box(Modifier.size(8.dp).background(tone, CircleShape).semantics { contentDescription = said })
}

/** The web lets a long preview push the time and the badge out of the screen; here they keep their place. */
@Composable
private fun CommsRowItem(row: CommsRow, sentAt: Long?, onClick: () -> Unit) {
    val texts = LocalTexts.current
    val quiet = MaterialTheme.colorScheme.onSurfaceVariant
    val unread = row.badge != null
    val members = row.members?.let { texts.count("common:count.members", it.toInt()) }
    Row(
        Modifier.fillMaxWidth().clickable(role = Role.Button, onClick = onClick).heightIn(min = 60.dp).padding(horizontal = 16.dp, vertical = 8.dp),
        Arrangement.spacedBy(12.dp),
        Alignment.CenterVertically,
    ) {
        Box(Modifier.size(20.dp), Alignment.Center) {
            val present = row.present
            if (present != null) PresenceDot(present, row.seenTitle)
            else if (members != null) Icon(painterResource(R.drawable.ic_users), texts.resource(R.string.group_icon), Modifier.size(20.dp), MaterialTheme.colorScheme.primary)
            else Icon(painterResource(if (row.general) R.drawable.ic_megaphone else R.drawable.ic_hash), null, Modifier.size(18.dp), quiet)
        }
        Column(Modifier.weight(1f), Arrangement.spacedBy(2.dp)) {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(row.name, Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium, fontWeight = if (unread) FontWeight.SemiBold else FontWeight.Medium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                // The core writes an hour for today's and a day for older ones.
                row.time?.let { said -> if (sentAt != null && ':' in said) phoneTime(sentAt) else said }?.let { Text(it, style = MaterialTheme.typography.labelSmall, color = if (unread) MaterialTheme.colorScheme.primary else quiet) }
            }
            // A group says how many are in it, before what was last written.
            val preview = listOfNotNull(members, row.preview).joinToString(" · ").ifEmpty { null }
            if (preview != null || unread) {
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                    row.ticks?.let { Ticks(it) }
                    Text(preview.orEmpty(), Modifier.weight(1f), if (unread) MaterialTheme.colorScheme.onSurface else quiet, style = MaterialTheme.typography.bodySmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    row.badge?.let { Badge(it) }
                }
            }
        }
    }
}

/** Sent, or read by the other. */
@Composable
internal fun Ticks(read: Boolean) {
    val texts = LocalTexts.current
    Icon(
        painterResource(if (read) R.drawable.ic_check_check else R.drawable.ic_check),
        texts[if (read) "chat:readByOther" else "chat:sentNotRead"],
        Modifier.size(14.dp),
        if (read) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurfaceVariant,
    )
}

/** Who to write to. The list comes from the core; choosing opens the conversation there was or a new one. */
@Composable
private fun PeopleSheet(repository: CoreRepository, onDismiss: () -> Unit, onOpen: (Conversation) -> Unit) {
    val texts = LocalTexts.current
    val scope = rememberCoroutineScope()
    val changes by repository.changes.collectAsStateWithLifecycle()
    var query by remember { mutableStateOf("") }
    var problem by remember { mutableStateOf<String?>(null) }
    var opening by remember { mutableStateOf(false) }
    val load = rememberPeopleLoad(repository)
    val people = remember(query, changes, load.loaded) { repository.coreNow().people(query) }
    val anybody = remember(changes, load.loaded) { repository.coreNow().people("").isNotEmpty() }

    Sheet(onDismiss) {
        Column(Modifier.fillMaxHeight(0.8f)) {
            SheetTitle(texts["common:misc.startConversation"])
            Field(query, { query = it }, Modifier.padding(horizontal = 16.dp, vertical = 8.dp).testTag("people-search"), placeholder = texts["nav:comms.filter"], icon = R.drawable.ic_search)
            problem?.let { Text(it, Modifier.padding(horizontal = 16.dp), MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall) }
            LazyColumn(Modifier.weight(1f)) {
                items(people, key = { it.id }) { person ->
                    Column(
                        Modifier.fillMaxWidth().clickable(enabled = !opening, role = Role.Button) {
                            opening = true
                            scope.launch {
                                try {
                                    onOpen(repository.core().openConversationWith(person.id))
                                } catch (error: CacException) {
                                    problem = errorPhrase(texts.locale, error, "chat:couldNotOpenConversation")
                                } finally {
                                    opening = false
                                }
                            }
                        }.heightIn(min = 52.dp).padding(horizontal = 18.dp, vertical = 8.dp),
                        Arrangement.Center,
                    ) {
                        Text(person.name?.takeIf(String::isNotBlank) ?: person.username, style = MaterialTheme.typography.bodyMedium)
                        Text("@${person.username}", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                }
                noPeople(texts, noPeople(people.isNotEmpty(), load.loaded, anybody), texts["common:misc.nobodyElse"], load.retry)
            }
        }
    }
}
