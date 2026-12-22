package dev.guzstudio.cac.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.CenterAlignedTopAppBar
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.ListItem
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.material3.adaptive.navigationsuite.NavigationSuiteScaffold
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.guzstudio.cac.BuildConfig
import dev.guzstudio.cac.R
import dev.guzstudio.cac.core.initials
import dev.guzstudio.cac.core.orgHint
import dev.guzstudio.cac.data.CoreRepository
import dev.guzstudio.cac.data.Stage
import kotlinx.coroutines.launch
import uniffi.cac_core.OrgsState
import uniffi.cac_core.Session

private enum class Destination(val label: String, val icon: Int) {
    WORK("nav:mobile.myWork", R.drawable.ic_work),
    ACCOUNT("nav:rail.account", R.drawable.ic_account),
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun WorkspaceScreen(repository: CoreRepository, stage: Stage.Inside) {
    val texts = LocalTexts.current
    val scope = rememberCoroutineScope()
    var destination by rememberSaveable { mutableStateOf(Destination.WORK) }
    var choosingOrg by rememberSaveable { mutableStateOf(false) }
    val disconnected by repository.disconnected.collectAsStateWithLifecycle()
    val reopen: () -> Unit = { scope.launch { repository.core().openWorkspace() } }

    BackHandler(destination != Destination.WORK) { destination = Destination.WORK }

    NavigationSuiteScaffold(
        navigationSuiteItems = {
            for (item in Destination.entries) {
                item(
                    selected = destination == item,
                    onClick = { destination = item },
                    icon = { Icon(painterResource(item.icon), contentDescription = null) },
                    label = { Text(texts[item.label]) },
                )
            }
        },
    ) {
        Scaffold(
            topBar = {
                CenterAlignedTopAppBar(
                    title = { if (stage is Stage.Ready) OrgButton(stage.orgs) { choosingOrg = true } },
                    colors = TopAppBarDefaults.topAppBarColors(scrolledContainerColor = MaterialTheme.colorScheme.background),
                )
            },
        ) { padding ->
            Column(Modifier.padding(padding)) {
                if (disconnected) DisconnectedNotice(reopen)
                when (destination) {
                    Destination.WORK -> Loaded(stage, reopen) { MyWorkScreen(repository, it) }
                    Destination.ACCOUNT -> AccountScreen(stage.session) { scope.launch { repository.core().logout() } }
                }
            }
        }
    }

    if (choosingOrg && stage is Stage.Ready) {
        OrgSheet(stage, onDismiss = { choosingOrg = false }) { id ->
            choosingOrg = false
            scope.launch { repository.core().switchOrg(id) }
        }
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
private fun OrgButton(orgs: OrgsState, onClick: () -> Unit) {
    val texts = LocalTexts.current
    val name = orgs.orgs.find { it.id == orgs.currentOrgId }?.name ?: return
    TextButton(onClick, enabled = orgs.orgs.size > 1) {
        Text(name, style = MaterialTheme.typography.titleMedium, color = MaterialTheme.colorScheme.onSurface, maxLines = 1, overflow = TextOverflow.Ellipsis)
        if (orgs.orgs.size > 1) {
            Icon(painterResource(R.drawable.ic_expand), texts["common:misc.switchOrg"], Modifier.padding(start = 4.dp).size(18.dp), MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun OrgSheet(stage: Stage.Ready, onDismiss: () -> Unit, onChoose: (String) -> Unit) {
    val texts = LocalTexts.current
    val orgs = stage.orgs
    ModalBottomSheet(onDismiss, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        Text(texts["common:misc.organizations"], style = MaterialTheme.typography.titleMedium, modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp))
        LazyColumn {
            items(orgs.orgs, key = { it.id }) { org ->
                val current = org.id == orgs.currentOrgId
                // The tree only knows the spaces of the organization in view.
                val spaces = stage.tree.takeIf { it.orgId == org.id }?.spaces?.size ?: 0
                val hint = remember(org, spaces, texts) { orgHint(org, spaces.toUInt(), texts.locale) }
                ListItem(
                    headlineContent = { Text(org.name) },
                    supportingContent = { Text(hint) },
                    leadingContent = { RadioButton(current, onClick = null) },
                    colors = ListItemDefaults.colors(containerColor = Color.Transparent),
                    modifier = Modifier.selectable(current, role = Role.RadioButton) { if (current) onDismiss() else onChoose(org.id) },
                )
            }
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

@Composable
private fun AccountScreen(session: Session, onLogOut: () -> Unit) {
    val texts = LocalTexts.current
    val face = remember(session) { initials(session.name, session.username) }
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(24.dp), Arrangement.spacedBy(8.dp), Alignment.CenterHorizontally) {
        Box(Modifier.size(72.dp).clip(CircleShape).background(MaterialTheme.colorScheme.primaryContainer), Alignment.Center) {
            Text(face, style = MaterialTheme.typography.headlineSmall, color = MaterialTheme.colorScheme.onPrimaryContainer)
        }
        Text(session.name?.takeIf(String::isNotBlank) ?: session.username, style = MaterialTheme.typography.titleLarge)
        session.email?.let { Text(it, color = MaterialTheme.colorScheme.onSurfaceVariant) }
        OutlinedButton(onLogOut, Modifier.padding(top = 16.dp)) { Text(texts["nav:account.logOut"]) }
        Text(
            texts["common:appMenu.version"].replace("{{version}}", BuildConfig.VERSION_NAME),
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
    }
}
