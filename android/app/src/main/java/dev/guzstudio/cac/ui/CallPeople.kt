package dev.guzstudio.cac.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.guzstudio.cac.R
import dev.guzstudio.cac.core.Call
import dev.guzstudio.cac.core.Callee
import dev.guzstudio.cac.data.CoreRepository
import kotlinx.coroutines.launch
import uniffi.cac_core.VoicePhase

/** Who to ring into the room one is in. */
@Composable
internal fun CalleePicker(repository: CoreRepository, onClose: () -> Unit) {
    val texts = LocalTexts.current
    val people by produceState<List<Callee>?>(null) { value = repository.core().callees() }
    AlertDialog(
        onDismissRequest = onClose,
        title = { Text(texts["calls:invite"]) },
        text = {
            val list = people
            when {
                list == null -> Box(Modifier.fillMaxWidth(), Alignment.Center) { CircularProgressIndicator() }
                list.isEmpty() -> Text(texts.resource(R.string.call_nobody_to_ring))
                else -> LazyColumn {
                    items(list, key = { it.id }) { person ->
                        Text(
                            person.name,
                            Modifier.fillMaxWidth().clip(ControlShape).clickable(role = Role.Button) {
                                onClose()
                                // Not this dialog's scope: it is gone by now.
                                repository.launch { ringColleague(person.id, person.name) }
                            }.heightIn(min = 48.dp).padding(vertical = 14.dp),
                            // The dialog's default grey reads as a disabled row.
                            color = MaterialTheme.colorScheme.onSurface,
                        )
                    }
                }
            }
        },
        confirmButton = { TextButton(onClose, Modifier.heightIn(min = 48.dp)) { Text(texts["calls:cancelRing"]) } },
    )
}

/** Who is being rung and how it goes. */
@Composable
internal fun OutgoingRingRow(repository: CoreRepository, call: Call) {
    val ring = call.state.outgoing ?: return
    val texts = LocalTexts.current
    val scope = rememberCoroutineScope()
    Row(Modifier.fillMaxWidth().padding(start = 16.dp, end = 4.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
        Column(Modifier.weight(1f).padding(vertical = 8.dp)) {
            Text(texts["calls:ringing"].replace("{{name}}", ring.name), style = MaterialTheme.typography.bodyMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
            if (ring.unanswered) Text(texts["calls:didNotAnswer"], style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        if (ring.unanswered) {
            TextButton({ scope.launch { repository.core().ringColleague(ring.userId, ring.name) } }, Modifier.heightIn(min = 48.dp)) { Text(texts["calls:ringAgain"]) }
        }
        TextButton({ scope.launch { repository.core().cancelOutgoingRing() } }, Modifier.heightIn(min = 48.dp)) { Text(texts["calls:cancelRing"]) }
    }
}

/** «Call» for a channel header: joins the voice room of that channel. */
@Composable
fun ChannelCallButton(repository: CoreRepository, spaceId: String) {
    val call = rememberCall(repository)
    val start = rememberCallStarter(repository)
    val navigator = LocalNavigator.current
    // Already in that room, the button takes back to it.
    val there = call != null && call.state.phase != VoicePhase.OUT && call.state.spaceId == spaceId
    IconButton48(R.drawable.ic_phone, LocalTexts.current["common:voice.join"], tint = if (there) LocalPalette.current.success else null) {
        if (there) navigator.open(Route.Call) else start { joinChannelCall(spaceId) }
    }
}
