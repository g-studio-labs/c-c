package dev.guzstudio.cac.ui

import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Button
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.guzstudio.cac.R
import dev.guzstudio.cac.data.CoreRepository
import dev.guzstudio.cac.data.Stage
import uniffi.cac_core.CallInvite

/** Where one can talk: the voice room of each channel, with who is in it, and the open meetings. */
@Composable
fun CallRoomsScreen(repository: CoreRepository, stage: Stage.Ready) {
    val texts = LocalTexts.current
    val navigator = LocalNavigator.current
    val join = rememberCallStarter(repository)
    val tick by repository.changes.collectAsStateWithLifecycle()
    val rooms = remember(tick, stage.orgs.currentOrgId) { repository.coreNow?.callRooms().orEmpty() }
    var meetings by remember(stage.orgs.currentOrgId) { mutableStateOf<List<CallInvite>?>(null) }
    var failed by remember(stage.orgs.currentOrgId) { mutableStateOf(false) }
    var attempt by remember { mutableStateOf(0) }
    DisposableEffect(stage.orgs.currentOrgId) {
        repository.coreNow?.watchCallRooms(true)
        onDispose { repository.coreNow?.watchCallRooms(false) }
    }
    LaunchedEffect(stage.orgs.currentOrgId, attempt) {
        failed = false
        runCatching { repository.core().openMeetings() }.onSuccess { meetings = it }.onFailure { failed = true }
    }

    Column(Modifier.fillMaxSize()) {
        Row(Modifier.fillMaxWidth().heightIn(min = 56.dp).padding(horizontal = 4.dp), verticalAlignment = Alignment.CenterVertically) {
            IconButton48(R.drawable.ic_back, texts.resource(R.string.back)) { navigator.back() }
            Text(texts.resource(R.string.calls_title), Modifier.padding(start = 6.dp).semantics { heading() }, style = MaterialTheme.typography.titleMedium)
        }
        HorizontalDivider()
        LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            item { Section(texts["calls:openCalls"]) }
            when {
                failed -> item { Quiet(texts["common:last.requestsFailing"], texts["nav:updater.retry"]) { attempt++ } }
                meetings == null -> skeleton(texts)
                meetings!!.isEmpty() -> item { Quiet(texts["calls:noOpenCalls"]) }
                else -> items(meetings!!, key = { it.id }) { meeting ->
                    val names = meeting.occupants.joinToString { it.name }
                    Room(meeting.title, names) { join { joinMeetingCall(meeting.id) } }
                }
            }
            item { Section(texts.resource(R.string.call_rooms_voice)) }
            if (rooms.isEmpty()) item { Quiet(texts.resource(R.string.call_rooms_empty)) }
            items(rooms, key = { it.channel.spaceId }) { room ->
                Room("# ${room.channel.name}", room.inside.joinToString { it.name }) { join { joinChannelCall(room.channel.spaceId) } }
            }
        }
    }
}

@Composable
private fun Section(name: String) {
    Text(name, Modifier.padding(top = 8.dp).semantics { heading() }, MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.labelMedium)
}

@Composable
private fun Quiet(text: String, action: String? = null, onAction: () -> Unit = {}) {
    Column(Modifier.fillMaxWidth().padding(vertical = 8.dp), Arrangement.spacedBy(8.dp)) {
        Text(text, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
        action?.let { Button(onAction, Modifier.heightIn(min = 48.dp), shape = ControlShape) { Text(it) } }
    }
}

@Composable
private fun Room(name: String, inside: String, onJoin: () -> Unit) {
    val texts = LocalTexts.current
    Row(
        Modifier.fillMaxWidth().border(1.dp, MaterialTheme.colorScheme.outlineVariant, CardShape).padding(start = 14.dp, end = 10.dp, top = 8.dp, bottom = 8.dp),
        Arrangement.spacedBy(10.dp),
        Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Text(name, style = MaterialTheme.typography.titleSmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
            if (inside.isNotEmpty()) Text(inside, style = MaterialTheme.typography.bodySmall, color = LocalPalette.current.success, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
        Button(onJoin, Modifier.heightIn(min = 48.dp), shape = ControlShape) { Text(texts["calls:join"]) }
    }
}
