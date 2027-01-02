package dev.guzstudio.cac.ui

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.webkit.MimeTypeMap
import android.widget.Toast
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.core.content.FileProvider
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.guzstudio.cac.R
import dev.guzstudio.cac.core.CacException
import dev.guzstudio.cac.core.ThreadView
import dev.guzstudio.cac.core.errorPhrase
import dev.guzstudio.cac.data.CoreRepository
import dev.guzstudio.cac.data.Stage
import java.io.File
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.cac_core.BodyFile
import uniffi.cac_core.Conversation
import uniffi.cac_core.SeatedAgent
import uniffi.cac_core.ThreadLink

/** What says one is out of the group, until the group is in front again: somebody added one back. */
internal fun goneSaying(said: String?, closed: String?, wasGroup: Boolean, inFront: Boolean): String? = when {
    wasGroup && closed != null -> closed
    inFront -> null
    else -> said
}

/** A channel or a direct conversation, over the tabs. */
@Composable
fun ThreadScreen(repository: CoreRepository, stage: Stage.Ready, route: Route.Conversation) {
    val texts = LocalTexts.current
    val navigator = LocalNavigator.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val conversation = remember(route) { conversationOf(route) }
    val changes by repository.changes.collectAsStateWithLifecycle()
    var view by remember { mutableStateOf<ThreadView?>(null) }
    var problem by remember { mutableStateOf<String?>(null) }
    var acting by remember { mutableStateOf<String?>(null) }
    var looking by rememberSaveable { mutableStateOf<String?>(null) }
    var people by rememberSaveable { mutableStateOf(false) }
    // A group can stop being one's own while its screen is here, or covered.
    var wasGroup by rememberSaveable { mutableStateOf(false) }
    val groups by repository.groups.work.collectAsStateWithLifecycle()
    val groupWork = groups.of(stage.visit)
    var gone by rememberSaveable { mutableStateOf<String?>(null) }
    // Of this visit: the screen is composed under `key(visit)`.
    val pictures = remember { mutableStateMapOf<String, ImageBitmap>() }

    LaunchedEffect(changes, texts, conversation) {
        view = withContext(Dispatchers.Default) { repository.core().threadView(texts.locale) }
    }
    val shown = view?.takeIf { it.visit == stage.visit && it.conversation == conversation }

    // In front while this screen is. The list of channels may not have arrived
    // (the process was killed) or may no longer have this one: it is asked for
    // once per try, and then the screen waits for news instead of asking again.
    // Not through `act`, whose notice would bring this effect back for ever.
    var attempt by remember { mutableIntStateOf(0) }
    var listed by remember(attempt) { mutableStateOf(false) }
    var missing by remember { mutableStateOf(false) }
    LaunchedEffect(conversation, attempt) {
        repository.core().reloadChannels()
        listed = true
    }
    LaunchedEffect(conversation, changes, shown == null, listed) {
        if (shown != null) return@LaunchedEffect
        val core = repository.core()
        val there = core.frontConversation(conversation)
        missing = !there && listed
        if (there) core.followConversation()
    }
    LaunchedEffect(shown?.group) { if (shown?.group == true) wasGroup = true }
    val closed = view?.takeIf { it.visit == stage.visit }?.closed
    LaunchedEffect(closed, wasGroup, shown != null) { gone = goneSaying(gone, closed, wasGroup, shown != null) }
    // Not in the list, with nothing that says why: the server tells a group one is no longer in.
    // Once left, this is still drawn while it goes away.
    val leaving = groupWork.leaving(route.id) || route !in navigator.stack
    LaunchedEffect(missing, leaving) {
        if (!missing || leaving || conversation !is Conversation.Direct) return@LaunchedEffect
        if (askForMissing(repository.core(), conversation.conversationId) == Missing.CLOSED) gone = texts["chat:groupClosed"]
    }

    DisposableEffect(conversation) {
        onDispose {
            repository.act { core ->
                // Unless another one has taken its place meanwhile.
                if (core.threadView(texts.locale).conversation == conversation) {
                    core.leaveConversation()
                    core.followConversation()
                }
            }
        }
    }

    fun run(fallback: String, work: suspend (dev.guzstudio.cac.core.CacCore) -> Unit) {
        problem = null
        repository.act { core ->
            try {
                work(core)
            } catch (error: CacException) {
                problem = errorPhrase(texts.locale, error, fallback)
            }
        }
    }

    fun openFile(file: BodyFile) = run("chat:couldNotLoad") { core ->
        val target = sharedFile(context, stage.visit, file)
        core.saveMessageFile(file.path, target.absolutePath)
        withContext(Dispatchers.Main) { hand(context, target, texts) }
    }

    fun follow(href: String) {
        scope.launch {
            val core = repository.core()
            when (val link = core.messageLink(href)) {
                is ThreadLink.File -> openFile(BodyFile(link.path, href.substringAfterLast('/')))
                is ThreadLink.Task -> navigator.open(Route.Task(link.id))
                is ThreadLink.Web -> browse(context, link.url, texts)
                is ThreadLink.Inert -> Unit
                is ThreadLink.Place -> core.followMessageLink(href).conversation?.let { navigator.open(routeTo(it)) } ?: notHere(context, texts)
                else -> notHere(context, texts)
            }
        }
    }

    val peopleShown = people && shown?.group == true
    Column(Modifier.fillMaxSize()) {
        Header(repository, shown, onPeople = { people = true }) { navigator.back() }
        SeatedAgents(repository, stage, conversation)
        HorizontalDivider()
        Box(Modifier.weight(1f)) {
            when {
                shown == null && missing && !leaving -> LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(16.dp)) {
                    message(texts["chat:couldNotLoad"], texts["chat:retry"]) {
                        missing = false
                        attempt++
                    }
                }
                shown == null || (shown.loading && shown.rows.isEmpty()) -> LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(16.dp)) { skeleton(texts) }
                shown.failed && shown.rows.isEmpty() -> LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(16.dp)) {
                    message(texts["chat:couldNotLoad"], texts["chat:retry"]) { repository.act { it.retryThread() } }
                }
                shown.rows.isEmpty() -> LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(16.dp)) {
                    message(
                        if (shown.group) texts.resource(R.string.group_empty)
                        else if (conversation is Conversation.Direct) texts["common:misc.dmEmpty"]
                        else texts["chat:emptyChannel"].replace("{{name}}", shown.title?.title.orEmpty().removePrefix("#")),
                    )
                }
                else -> Messages(
                    repository,
                    shown,
                    pictures,
                    MessageActions(
                        link = ::follow,
                        file = ::openFile,
                        picture = { looking = it },
                        react = { id, emoji, on -> run("chat:reactFailed") { it.react(conversation, id, emoji, on) } },
                        more = { acting = it },
                    ),
                )
            }
        }
        if (!peopleShown && gone == null) {
            changeProblem(texts, groupWork.changes[route.id])?.let { Notice(it, texts["work:board.filter.clear"], Modifier.announced()) { repository.groups.forget(route.id) } }
        }
        problem?.let { Notice(it, texts["work:board.filter.clear"]) { problem = null } }
        if (shown != null && shown.canWrite) Composer(repository, stage, conversation, shown, ::run) { problem = it }
    }

    // Shown, it is of the organization in front.
    val org = stage.orgs.currentOrgId
    if (peopleShown && org != null) GroupPeopleSheet(repository, stage.visit, org, route.id) { people = false }
    gone?.let { said ->
        fun back() {
            gone = null
            repository.groups.forget(route.id)
            repository.act { it.leaveConversation() }
            navigator.close(route)
        }
        AlertDialog(
            onDismissRequest = ::back,
            confirmButton = { TextButton(::back, Modifier.heightIn(min = 48.dp)) { Text(texts.resource(R.string.group_back_to_list)) } },
            text = { Text(said, style = MaterialTheme.typography.bodyLarge) },
            shape = CardShape,
            containerColor = MaterialTheme.colorScheme.surfaceContainer,
        )
    }

    acting?.let { id ->
        val row = shown?.rows?.firstOrNull { it.line.id == id }
        if (row == null) acting = null
        else MessageSheet(repository, conversation, row, ::run) { acting = null }
    }
    looking?.let { path ->
        shown?.let { PictureViewer(repository, it.pictures, path, pictures) { looking = null } }
    }
}

@Composable
private fun Header(repository: CoreRepository, view: ThreadView?, onPeople: () -> Unit, onBack: () -> Unit) {
    val texts = LocalTexts.current
    val quiet = MaterialTheme.colorScheme.onSurfaceVariant
    val title = view?.title
    Row(Modifier.fillMaxWidth().heightIn(min = 56.dp).padding(horizontal = 4.dp), verticalAlignment = Alignment.CenterVertically) {
        IconButton(onBack) { Icon(painterResource(R.drawable.ic_back), texts["common:misc.backToChannels"], Modifier.size(22.dp)) }
        if (title?.direct == true) Box(Modifier.padding(end = 8.dp)) { PresenceDot(title.present, title.seenTitle) }
        val members = title?.members
        if (members != null) Icon(painterResource(R.drawable.ic_users), texts.resource(R.string.group_icon), Modifier.padding(end = 8.dp).size(20.dp), MaterialTheme.colorScheme.primary)
        // In a group the whole title opens who is in it.
        val opens = if (members == null) Modifier else Modifier.clip(ControlShape).clickable(role = Role.Button, onClickLabel = texts["chat:groupPeople"], onClick = onPeople).heightIn(min = 48.dp)
        Column(Modifier.weight(1f).then(opens), Arrangement.Center) {
            Text(title?.title.orEmpty(), Modifier.semantics { heading() }, style = MaterialTheme.typography.titleMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
            members?.let {
                Row(horizontalArrangement = Arrangement.spacedBy(4.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.primary, maxLines = 1)
                    Icon(painterResource(R.drawable.ic_right), null, Modifier.size(14.dp), MaterialTheme.colorScheme.primary)
                }
            }
            val under = if (title?.direct == true) title.seenTitle else view?.around?.let { texts["chat:aroundTitle"].replace("{{names}}", it) }
            under?.takeIf(String::isNotBlank)?.let {
                Row(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalAlignment = Alignment.CenterVertically) {
                    // In a channel the names alone do not say they are around.
                    if (title?.direct != true) Box(Modifier.size(6.dp).background(LocalPalette.current.success, CircleShape))
                    Text(it, style = MaterialTheme.typography.bodySmall, color = quiet, maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
            }
        }
        val followed = view?.followed
        val channel = view?.conversation as? Conversation.Channel
        if (channel != null) ChannelCallButton(repository, channel.spaceId)
        if (followed != null && channel != null) {
            IconButton({ repository.act { core -> runCatching { core.setFollowing(channel.spaceId, !followed) } } }) {
                Icon(
                    painterResource(if (followed) R.drawable.ic_bell else R.drawable.ic_bell_off),
                    texts[if (followed) "chat:followingTitle" else "chat:notFollowingTitle"],
                    Modifier.size(20.dp),
                    if (followed) MaterialTheme.colorScheme.primary else quiet,
                )
            }
        }
    }
}

/** Who else answers in this channel and is not a person, and whose it is. */
@Composable
private fun SeatedAgents(repository: CoreRepository, stage: Stage.Ready, conversation: Conversation) {
    val texts = LocalTexts.current
    val quiet = MaterialTheme.colorScheme.onSurfaceVariant
    val space = (conversation as? Conversation.Channel)?.spaceId ?: return
    var seated by remember(space, stage.visit) { mutableStateOf<List<SeatedAgent>>(emptyList()) }
    LaunchedEffect(space, stage.visit) { seated = repository.core().seatedAgents(space) }
    if (seated.isEmpty()) return
    Row(
        Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(start = 16.dp, end = 16.dp, bottom = 8.dp),
        Arrangement.spacedBy(8.dp),
    ) {
        for (agent in seated) {
            Row(
                Modifier.background(MaterialTheme.colorScheme.surfaceVariant, CircleShape).padding(horizontal = 10.dp, vertical = 4.dp),
                Arrangement.spacedBy(6.dp),
                Alignment.CenterVertically,
            ) {
                Icon(painterResource(R.drawable.ic_bot), null, Modifier.size(14.dp), quiet)
                Text(agent.name, style = MaterialTheme.typography.labelMedium)
                Text(texts["work:task.agentOf"].replace("{{name}}", agent.ownerName), style = MaterialTheme.typography.bodySmall, color = quiet)
            }
        }
    }
}

@Composable
internal fun Notice(text: String, dismiss: String, modifier: Modifier = Modifier, action: String? = null, onAction: () -> Unit = {}, onDismiss: () -> Unit) {
    Row(
        modifier.fillMaxWidth().background(MaterialTheme.colorScheme.errorContainer).padding(start = 16.dp).heightIn(min = 48.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(text, Modifier.weight(1f).padding(vertical = 6.dp), MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodyMedium)
        action?.let { TextButton(onAction) { Text(it) } }
        IconButton(onDismiss) { Icon(painterResource(R.drawable.ic_close), dismiss, Modifier.size(18.dp), MaterialTheme.colorScheme.error) }
    }
}

/** The list, from the newest at the bottom. */
@Composable
private fun Messages(repository: CoreRepository, view: ThreadView, pictures: MutableMap<String, ImageBitmap>, actions: MessageActions) {
    val texts = LocalTexts.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val list = rememberLazyListState()
    val rows = remember(view.rows) { view.rows.asReversed() }
    val atTail by remember { derivedStateOf { list.firstVisibleItemIndex == 0 && list.firstVisibleItemScrollOffset < 80 } }
    var placed by rememberSaveable { mutableStateOf(false) }
    var seen by remember { mutableStateOf(view.arrivals) }
    var waiting by remember { mutableStateOf(false) }

    // Entering, what was not read is what comes first.
    LaunchedEffect(Unit) {
        if (!placed) {
            val new = rows.indexOfFirst { it.line.newFrom }
            if (new > 0) list.scrollToItem(new, -list.layoutInfo.viewportSize.height * 2 / 3)
            placed = true
        }
    }
    LaunchedEffect(Unit) {
        snapshotFlow { atTail }.distinctUntilChanged().collect { here ->
            if (here) waiting = false
            repository.act { it.threadAtTail(here) }
        }
    }
    LaunchedEffect(view.arrivals, rows.firstOrNull()?.line?.id) {
        if (view.arrivals != seen) {
            seen = view.arrivals
            if (list.firstVisibleItemIndex <= 1 || rows.firstOrNull()?.line?.mine == true) list.animateScrollToItem(0) else waiting = true
        }
    }
    LaunchedEffect(view.hasMore, view.loadingOlder, view.olderFailed, rows.size) {
        if (view.hasMore && !view.loadingOlder && !view.olderFailed) {
            snapshotFlow { list.layoutInfo.visibleItemsInfo.lastOrNull()?.index ?: 0 }
                .collect { last -> if (last >= rows.size - 5) repository.act { it.loadOlder() } }
        }
    }

    Box(Modifier.fillMaxSize()) {
        LazyColumn(Modifier.fillMaxSize().testTag("thread-list"), state = list, reverseLayout = true, contentPadding = PaddingValues(vertical = 8.dp)) {
            itemsIndexed(rows, key = { _, row -> row.line.id }) { _, row ->
                Column(Modifier.fillMaxWidth()) {
                    row.line.day?.let { Rule(it, MaterialTheme.colorScheme.onSurfaceVariant) }
                    if (row.line.newFrom) Rule(texts["chat:unreadDivider"], MaterialTheme.colorScheme.primary)
                    Message(repository, row, pictures, actions) { quoted ->
                        val at = rows.indexOfFirst { it.line.id == quoted }
                        if (at >= 0) scope.launch { list.animateScrollToItem(at) }
                        else Toast.makeText(context, texts[if (view.hasMore) "chat:quoteNotLoaded" else "chat:quoteMissing"], Toast.LENGTH_SHORT).show()
                    }
                }
            }
            when {
                view.loadingOlder -> item(key = "older") { Box(Modifier.fillMaxWidth().padding(12.dp), Alignment.Center) { CircularProgressIndicator(Modifier.size(24.dp), strokeWidth = 2.dp) } }
                view.olderFailed -> item(key = "older") {
                    Column(Modifier.fillMaxWidth(), horizontalAlignment = Alignment.CenterHorizontally) {
                        Text(texts["chat:couldNotLoadOlder"], style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        TextButton({ repository.act { it.loadOlder() } }) { Text(texts["chat:retry"]) }
                    }
                }
            }
        }
        if (!atTail) {
            Row(
                Modifier.align(Alignment.BottomEnd).padding(12.dp).shadow(4.dp, CircleShape).clip(CircleShape)
                    .background(if (waiting) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.surfaceContainerHigh)
                    .clickable(role = Role.Button) { scope.launch { list.animateScrollToItem(0) } }
                    .heightIn(min = 48.dp).padding(horizontal = 14.dp),
                Arrangement.spacedBy(8.dp),
                Alignment.CenterVertically,
            ) {
                val tone = if (waiting) MaterialTheme.colorScheme.onPrimary else MaterialTheme.colorScheme.onSurface
                if (waiting) Text(texts["chat:newMessages"], style = MaterialTheme.typography.labelLarge, color = tone)
                Icon(painterResource(R.drawable.ic_arrow_down), if (waiting) null else texts["chat:newMessages"], Modifier.size(20.dp), tone)
            }
        }
    }
}

/** The line that starts a day, or what was not read. */
@Composable
private fun Rule(text: String, tone: androidx.compose.ui.graphics.Color) {
    Row(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp), Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
        HorizontalDivider(Modifier.weight(1f), color = tone.copy(alpha = 0.3f))
        Text(text, style = MaterialTheme.typography.labelMedium, color = tone)
        HorizontalDivider(Modifier.weight(1f), color = tone.copy(alpha = 0.3f))
    }
}

/** In the cache, under this visit, with its own name so that the other app says it. */
private fun sharedFile(context: Context, visit: ULong, file: BodyFile): File {
    val folder = File(sharedFiles(context), "chat/$visit/${file.path.hashCode().toUInt()}")
    folder.mkdirs()
    return File(folder, File(file.name).name.ifBlank { "file" })
}

private fun hand(context: Context, file: File, texts: Texts) {
    val uri = FileProvider.getUriForFile(context, "${context.packageName}.files", file)
    val type = MimeTypeMap.getSingleton().getMimeTypeFromExtension(file.extension.lowercase()) ?: "application/octet-stream"
    start(context, Intent(Intent.ACTION_VIEW).setDataAndType(uri, type).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION), texts)
}

private fun browse(context: Context, url: String, texts: Texts) {
    if (!openInBrowser(context, url)) notHere(context, texts)
}

private fun start(context: Context, intent: Intent, texts: Texts) {
    try {
        context.startActivity(intent)
    } catch (_: ActivityNotFoundException) {
        notHere(context, texts)
    }
}

internal fun notHere(context: Context, texts: Texts) = toast(context, texts.resource(R.string.link_not_here))

internal fun toast(context: Context, text: String) = Toast.makeText(context, text, Toast.LENGTH_LONG).show()
