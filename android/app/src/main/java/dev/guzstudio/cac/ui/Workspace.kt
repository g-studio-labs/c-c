package dev.guzstudio.cac.ui

import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.spring
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.statusBars
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.guzstudio.cac.R
import dev.guzstudio.cac.core.CommsBadge
import dev.guzstudio.cac.data.CoreRepository
import dev.guzstudio.cac.data.Stage
import kotlinx.coroutines.launch
import uniffi.cac_core.VoicePhase

@Composable
fun WorkspaceScreen(repository: CoreRepository, stage: Stage.Inside) {
    val scope = rememberCoroutineScope()
    val texts = LocalTexts.current
    var more by rememberSaveable { mutableStateOf(false) }
    val disconnected by repository.disconnected.collectAsStateWithLifecycle()
    val org = (stage as? Stage.Ready)?.orgs?.currentOrgId
    val reopen: () -> Unit = { scope.launch { repository.core().openWorkspace() } }
    val navigator = rememberNavigator()
    var tab by rememberSaveable { mutableIntStateOf(0) }
    val changes by repository.changes.collectAsStateWithLifecycle()
    val unread by produceState<CommsBadge?>(null, changes) { value = repository.core().commsBadge() }
    val badge = unread?.takeIf { it.visit == stage.visit }?.badge
    // What agents are waiting for, on «More»: seen without opening it.
    val waiting by produceState(0L, changes) {
        value = repository.core().requestsView(texts.locale).takeIf { it.visit == stage.visit }?.state?.mineCount ?: 0L
    }

    // Nobody is reading a task any more: the core stops keeping it up to date.
    LaunchedEffect(navigator.stack.none { it is Route.Task }) {
        if (navigator.stack.none { it is Route.Task }) repository.core().closeTask()
    }

    // Here and not in the conversation, which may have been left or drawn again meanwhile.
    val groups by repository.groups.work.collectAsStateWithLifecycle()
    LaunchedEffect(groups) {
        for (id in groups.of(stage.visit).left) {
            navigator.close(Route.Conversation("dm", id))
            repository.groups.closed(id)
        }
    }

    val call = rememberCall(repository)
    val inCall = call != null && call.state.phase != VoicePhase.OUT
    // Joining, from wherever, opens the call. It stays when the call ends with something to say.
    LaunchedEffect(inCall) {
        if (inCall && call?.state?.stageOpen == true) navigator.open(Route.Call)
        else if (!inCall && call?.error == null) navigator.close(Route.Call)
    }
    val bar = inCall && navigator.stack.lastOrNull() != Route.Call

    CompositionLocalProvider(LocalNavigator provides navigator) {
        Column {
        if (bar) CallBar(repository) { navigator.open(Route.Call) }
        NavigationHost(
            navigator,
            // The bar already sits under the status bar.
            modifier = if (bar) Modifier.weight(1f).consumeWindowInsets(WindowInsets.statusBars) else Modifier.weight(1f),
            home = {
                Scaffold(bottomBar = { TabBar(tab, badge, waiting.takeIf { it > 0 }?.let { if (it > 99) "99+" else it.toString() }, more, onTab = { tab = it }, onMore = { more = true }) }) { padding ->
                    Column(Modifier.padding(padding).consumeWindowInsets(padding).imePadding()) {
                        if (disconnected) DisconnectedNotice(reopen)
                        UnsentNotice(repository, reading = null)
                        org?.let { GroupNotice(repository, stage.visit, it, reading = null) }
                        Loaded(stage, reopen) { if (tab == 0) MyWorkScreen(repository, it) else CommsScreen(repository, it) }
                    }
                }
            },
            // A screen on top has no tab bar, and the keyboard pushes it up.
            screen = { route ->
                Scaffold { padding ->
                    Column(Modifier.padding(padding).consumeWindowInsets(padding).imePadding()) {
                        if (disconnected) DisconnectedNotice(reopen)
                        UnsentNotice(repository, reading = route)
                        org?.let { GroupNotice(repository, stage.visit, it, reading = route) }
                        Loaded(stage, reopen) { ready ->
                            when (route) {
                                is Route.Conversation -> ThreadScreen(repository, ready, route)
                                is Route.Task -> TaskScreen(repository, ready, route.id)
                                is Route.AllWork -> AllWorkScreen(repository, ready, route.search)
                                Route.Docs -> DocsScreen(repository, ready, navigator::back)
                                Route.MyPc -> MyPcScreen(repository, navigator::back)
                                Route.Requests -> RequestsScreen(repository, ready)
                                Route.Inbox -> InboxScreen(repository, ready)
                                Route.Account -> AccountScreen(repository, stage, navigator::back)
                                Route.Org -> OrgScreen(repository, navigator::back)
                                Route.Notes -> NotesScreen(repository, ready, navigator::back)
                                Route.Calls -> CallRoomsScreen(repository, ready)
                                Route.Call -> CallScreen(repository)
                            }
                        }
                    }
                }
            },
        )
        }
        IncomingCall(repository)
    }

    val hasPc = rememberHasPc(repository)
    if (more) {
        val locale = LocalTexts.current.locale
        MoreSheet(
            stage,
            waiting = waiting,
            onRequests = {
                more = false
                navigator.open(Route.Requests)
            },
            onDismiss = { more = false },
            onAccount = {
                more = false
                navigator.open(Route.Account)
            },
            onNotes = {
                more = false
                navigator.open(Route.Notes)
            },
            onOrganization = {
                more = false
                navigator.open(Route.Org)
            },
            onDocs = {
                more = false
                navigator.open(Route.Docs)
            },
            onMyPc = {
                more = false
                navigator.open(Route.MyPc)
            }.takeIf { hasPc },
            onOrg = { id ->
                more = false
                scope.launch { repository.core().switchOrg(id) }
            },
            onLogOut = { scope.launch { repository.core().logout() } },
            onCalls = {
                more = false
                navigator.open(Route.Calls)
            },
        )
    }
}

/** The web's bar on a phone. It says only what this app can open, and grows with it. */
@Composable
private fun TabBar(tab: Int, unread: String?, waiting: String?, more: Boolean, onTab: (Int) -> Unit, onMore: () -> Unit) {
    val texts = LocalTexts.current
    val primary = MaterialTheme.colorScheme.primary
    val at by animateFloatAsState(if (more) 2f else tab.toFloat(), spring(stiffness = Spring.StiffnessMediumLow), label = "tab")
    Column(Modifier.background(MaterialTheme.colorScheme.background)) {
        HorizontalDivider()
        Row(
            Modifier.fillMaxWidth().drawBehind {
                val width = size.width / 3
                drawRect(primary, Offset(width * if (layoutDirection == LayoutDirection.Rtl) 2 - at else at, 0f), Size(width, 2.dp.toPx()))
            }.navigationBarsPadding().selectableGroup(),
        ) {
            // A third of the screen does not hold «Comunicación» at double size, so the bar's text stops growing before it is cut.
            val density = LocalDensity.current
            CompositionLocalProvider(LocalDensity provides Density(density.density, density.fontScale.coerceAtMost(1.5f))) {
                Tab(R.drawable.ic_inbox, texts["nav:mobile.myWork"], !more && tab == 0, Modifier.weight(1f)) { onTab(0) }
                Tab(R.drawable.ic_messages, texts["nav:mobile.comms"], !more && tab == 1, Modifier.weight(1f), unread) { onTab(1) }
                Tab(R.drawable.ic_more, texts["nav:mobile.more"], more, Modifier.weight(1f), waiting, onClick = onMore)
            }
        }
    }
}

@Composable
private fun Tab(icon: Int, name: String, selected: Boolean, modifier: Modifier, badge: String? = null, onClick: () -> Unit) {
    val tone = if (selected) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurfaceVariant
    Column(modifier.selectable(selected, role = Role.Tab, onClick = onClick).height(56.dp), Arrangement.spacedBy(2.dp, Alignment.CenterVertically), Alignment.CenterHorizontally) {
        Box {
            Icon(painterResource(icon), null, Modifier.size(20.dp), tone)
            badge?.let { Badge(it, Modifier.align(Alignment.TopEnd).offset(12.dp, (-6).dp)) }
        }
        Text(name, style = MaterialTheme.typography.labelSmall, color = tone)
    }
}

/** Every destination that needs the workspace goes in here: while it loads, and when it could not, there is no screen to fill. */
@Composable
private fun Loaded(stage: Stage.Inside, retry: () -> Unit, content: @Composable (Stage.Ready) -> Unit) {
    val texts = LocalTexts.current
    when (stage) {
        is Stage.Ready -> content(stage)
        is Stage.Opening -> LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(16.dp)) { skeleton(texts) }
        is Stage.Failed -> LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(16.dp)) {
            message(texts["common:last.requestsFailing"], texts["nav:updater.retry"], retry)
        }
    }
}

@Composable
private fun DisconnectedNotice(onReconnect: () -> Unit) {
    val texts = LocalTexts.current
    Row(
        Modifier.fillMaxWidth().background(MaterialTheme.colorScheme.errorContainer).padding(start = 16.dp, end = 8.dp).semantics { liveRegion = LiveRegionMode.Polite },
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(painterResource(R.drawable.ic_offline), null, Modifier.size(20.dp), MaterialTheme.colorScheme.error)
        Text(
            texts["common:last.connectionProblems"],
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.error,
            modifier = Modifier.weight(1f).padding(horizontal = 12.dp),
        )
        TextButton(onReconnect) { Text(texts["common:last.reconnect"]) }
    }
}
