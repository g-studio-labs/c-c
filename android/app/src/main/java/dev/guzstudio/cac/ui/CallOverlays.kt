package dev.guzstudio.cac.ui

import android.media.RingtoneManager
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.guzstudio.cac.R
import dev.guzstudio.cac.calls.CallMic
import dev.guzstudio.cac.calls.callMic
import dev.guzstudio.cac.data.CoreRepository
import kotlinx.coroutines.launch
import uniffi.cac_core.VoicePhase

/** «You are still in the call», over every other screen: minimizing does not hang up. */
@Composable
fun CallBar(repository: CoreRepository, onOpen: () -> Unit) {
    val call = rememberCall(repository)?.takeIf { it.state.phase != VoicePhase.OUT } ?: return
    val texts = LocalTexts.current
    val scope = rememberCoroutineScope()
    val success = LocalPalette.current.success
    val audio by repository.calls.audio.collectAsStateWithLifecycle()
    Row(
        Modifier.fillMaxWidth().background(MaterialTheme.colorScheme.surfaceContainer).statusBarsPadding()
            .clickable(role = Role.Button, onClickLabel = texts["common:servers.backToCall"], onClick = onOpen).padding(start = 16.dp, end = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(Modifier.size(8.dp).background(success, CircleShape))
        Column(Modifier.weight(1f).padding(horizontal = 12.dp, vertical = 6.dp)) {
            Text(call.roomName, style = MaterialTheme.typography.titleSmall, color = success, maxLines = 1, overflow = TextOverflow.Ellipsis)
            // A phone call takes the audio: said here too, since the call screen may not be open.
            val line = when {
                audio.interrupted -> texts.resource(R.string.call_interrupted)
                call.state.cameraPaused -> texts["common:voice.cameraPaused"]
                else -> call.status
            }
            val colour = if (audio.interrupted) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurfaceVariant
            Text(if (call.state.recording != null) "REC · $line" else line, style = MaterialTheme.typography.bodySmall, color = colour, maxLines = 2, overflow = TextOverflow.Ellipsis)
        }
        val mic = call.state.mic
        IconButton48(if (callMic(call.state.mic, audio.interrupted, call.listenOnly != null) == CallMic.OPEN) R.drawable.ic_mic else R.drawable.ic_mic_off, texts[if (mic) "common:voice.mute" else "common:voice.unmute"], tint = if (mic) null else MaterialTheme.colorScheme.error) {
            scope.launch { repository.core().toggleCallMic() }
        }
        IconButton48(R.drawable.ic_phone_off, texts["common:voice.leave"], tint = MaterialTheme.colorScheme.error) { scope.launch { repository.core().leaveCall() } }
    }
}

/** Someone is calling while the app is open. With the app closed there is no ring yet. */
@Composable
fun IncomingCall(repository: CoreRepository) {
    val call = rememberCall(repository) ?: return
    val ring = call.state.incoming ?: return
    val texts = LocalTexts.current
    val scope = rememberCoroutineScope()
    val join = rememberCallStarter(repository)
    val context = LocalContext.current
    DisposableEffect(ring.ringId) {
        // The phone's own ringtone: it keeps to the phone's silent and vibrate settings.
        val tone = RingtoneManager.getRingtone(context, RingtoneManager.getDefaultUri(RingtoneManager.TYPE_RINGTONE))
        if (!call.state.deaf) tone?.play()
        onDispose { tone?.stop() }
    }
    fun decline() {
        scope.launch { repository.core().declineCallRing(ring) }
    }
    // One card per ring: a tap that started on one does not end on the next.
    key(ring.ringId) {
        AlertDialog(
            onDismissRequest = ::decline,
            title = { Text(ring.from.name) },
            text = {
                Text(
                    if (ring.inviteId != null) texts["calls:callingYouTo"].replace("{{title}}", ring.title)
                    else texts["calls:callingYouToChannel"].replace("{{channel}}", ring.spaceName),
                )
            },
            confirmButton = { Button({ join { acceptCallRing(ring) } }, Modifier.heightIn(min = 48.dp), shape = ControlShape) { Text(texts["calls:join"]) } },
            dismissButton = { TextButton(::decline, Modifier.heightIn(min = 48.dp)) { Text(texts["calls:declineCall"]) } },
        )
    }
}
