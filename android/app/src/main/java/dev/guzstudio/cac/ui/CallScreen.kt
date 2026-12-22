package dev.guzstudio.cac.ui

import android.Manifest
import android.content.pm.PackageManager
import android.os.Build
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.rememberTransformableState
import androidx.compose.foundation.gestures.transformable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.guzstudio.cac.R
import dev.guzstudio.cac.calls.AudioRoute
import dev.guzstudio.cac.calls.CallAudio
import dev.guzstudio.cac.calls.CallMic
import dev.guzstudio.cac.calls.callMic
import dev.guzstudio.cac.core.CacCore
import dev.guzstudio.cac.core.Call
import dev.guzstudio.cac.data.CoreRepository
import io.livekit.android.renderer.TextureViewRenderer
import kotlinx.coroutines.launch
import uniffi.cac_core.Publishing
import uniffi.cac_core.VideoSource
import uniffi.cac_core.VoiceLayout
import uniffi.cac_core.VoicePhase
import uniffi.cac_core.VoiceTile

/** The call as it is now: read again on every notice of the core. */
@Composable
internal fun rememberCall(repository: CoreRepository): Call? {
    val tick by repository.ticks.collectAsStateWithLifecycle()
    val locale = LocalTexts.current.locale
    return remember(tick, locale) { repository.coreNow?.call(locale) }
}

/**
 * Runs what joins a call once the phone has been asked for what a call uses. A
 * «no» does not stop it: without the microphone one joins to listen.
 */
@Composable
internal fun rememberCallStarter(repository: CoreRepository): (suspend CacCore.() -> Unit) -> Unit {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var pending by remember { mutableStateOf<(suspend CacCore.() -> Unit)?>(null) }
    fun run(action: suspend CacCore.() -> Unit) {
        scope.launch { repository.core().action() }
    }
    val ask = rememberLauncherForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) {
        pending?.let(::run)
        pending = null
    }
    return { action ->
        val wanted = buildList {
            add(Manifest.permission.RECORD_AUDIO)
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) add(Manifest.permission.BLUETOOTH_CONNECT)
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) add(Manifest.permission.POST_NOTIFICATIONS)
        }.filter { context.checkSelfPermission(it) != PackageManager.PERMISSION_GRANTED }
        if (wanted.isEmpty()) {
            run(action)
        } else {
            pending = action
            ask.launch(wanted.toTypedArray())
        }
    }
}

@Composable
fun CallScreen(repository: CoreRepository) {
    val call = rememberCall(repository) ?: return
    val navigator = LocalNavigator.current
    val scope = rememberCoroutineScope()
    var chat by rememberSaveable { mutableStateOf(false) }
    fun act(action: suspend CacCore.() -> Unit) {
        scope.launch { repository.core().action() }
    }
    var picking by rememberSaveable { mutableStateOf(false) }
    if (picking) CalleePicker(repository) { picking = false }
    val view = LocalView.current
    DisposableEffect(Unit) {
        repository.coreNow?.showCall(true)
        view.keepScreenOn = true
        onDispose {
            view.keepScreenOn = false
            repository.coreNow?.showCall(false)
        }
    }
    val inside = call.state.phase != VoicePhase.OUT
    LaunchedEffect(chat, inside) { repository.core().showCallChat(chat && inside) }

    Column(Modifier.fillMaxSize()) {
        Header(call, chat, onInvite = { picking = true }, onChat = { chat = !chat }, onBack = { navigator.back() })
        HorizontalDivider()
        if (!inside) {
            Over(call) {
                act { clearCallError() }
                navigator.back()
            }
        } else {
            Banners(repository, call, ::act)
            OutgoingRingRow(repository, call)
            Box(Modifier.weight(1f).fillMaxWidth()) {
                when {
                    call.state.phase == VoicePhase.JOINING -> Joining(call)
                    chat && call.hasChat -> CallChatPanel(call) { body -> repository.core().sendCallChat(body) }
                    else -> Stage(repository, call, ::act)
                }
            }
            HorizontalDivider()
            Controls(repository, call, ::act)
        }
    }
}

@Composable
private fun Header(call: Call, chat: Boolean, onInvite: () -> Unit, onChat: () -> Unit, onBack: () -> Unit) {
    val texts = LocalTexts.current
    Row(Modifier.fillMaxWidth().heightIn(min = 56.dp).padding(horizontal = 4.dp), verticalAlignment = Alignment.CenterVertically) {
        IconButton48(R.drawable.ic_minimize, texts["calls:minimize"], onClick = onBack)
        Column(Modifier.weight(1f).padding(horizontal = 6.dp)) {
            Text(call.roomName, style = MaterialTheme.typography.titleSmall, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.semantics { heading() })
            if (call.state.phase != VoicePhase.OUT) {
                Text(call.status, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
        }
        if (call.state.recording != null) {
            Text("REC", Modifier.background(MaterialTheme.colorScheme.errorContainer, ControlShape).padding(horizontal = 8.dp, vertical = 4.dp), MaterialTheme.colorScheme.error, style = MaterialTheme.typography.labelMedium)
        }
        if (call.state.phase == VoicePhase.IN) IconButton48(R.drawable.ic_user_plus, texts["calls:invite"], onClick = onInvite)
        if (call.hasChat && call.state.phase == VoicePhase.IN) {
            val unread = call.state.chat.unread.toInt()
            Box {
                IconButton48(R.drawable.ic_chat, texts[if (chat) "common:last.hideChat" else "common:last.chat"], tint = if (chat) MaterialTheme.colorScheme.primary else null, onClick = onChat)
                if (unread > 0 && !chat) {
                    Text(
                        if (unread > 9) "9+" else "$unread",
                        Modifier.align(Alignment.TopEnd).background(MaterialTheme.colorScheme.primary, CircleShape).padding(horizontal = 5.dp),
                        MaterialTheme.colorScheme.onPrimary,
                        style = MaterialTheme.typography.labelSmall,
                    )
                }
            }
        }
    }
}

/** The call ended by itself, or never got in: what happened, and the way out. */
@Composable
private fun ColumnScope.Over(call: Call, onClose: () -> Unit) {
    val texts = LocalTexts.current
    Column(Modifier.weight(1f).fillMaxWidth().padding(24.dp), Arrangement.spacedBy(16.dp, Alignment.CenterVertically), Alignment.CenterHorizontally) {
        call.error?.let { Text(it, textAlign = TextAlign.Center, color = MaterialTheme.colorScheme.error) }
        TextButton(onClose, Modifier.heightIn(min = 48.dp)) { Text(texts.resource(R.string.back)) }
    }
}

@Composable
private fun Banner(text: String, alarm: Boolean, action: String? = null, onAction: () -> Unit = {}) {
    val colours = MaterialTheme.colorScheme
    Row(
        Modifier.fillMaxWidth().background(if (alarm) colours.errorContainer else colours.primaryContainer).padding(start = 16.dp, end = 4.dp).heightIn(min = 40.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(text, Modifier.weight(1f).padding(vertical = 8.dp), if (alarm) colours.error else colours.onPrimaryContainer, style = MaterialTheme.typography.bodySmall)
        action?.let { TextButton(onAction, Modifier.heightIn(min = 48.dp)) { Text(it) } }
    }
}

@Composable
private fun Banners(repository: CoreRepository, call: Call, act: (suspend CacCore.() -> Unit) -> Unit) {
    val texts = LocalTexts.current
    val audio by repository.calls.audio.collectAsStateWithLifecycle()
    if (call.state.recording != null) Banner(texts["calls:recordingNow"], alarm = true)
    if (audio.interrupted) Banner(texts.resource(R.string.call_interrupted), alarm = true)
    if (call.state.cameraPaused) Banner(texts["common:voice.cameraPaused"], alarm = false)
    call.listenOnly?.let { Banner(it, alarm = true) }
    call.error?.let { Banner(it, alarm = true, action = texts["common:last.dismiss"]) { act { clearCallError() } } }
    for (lobby in call.lobbies) {
        for (guest in lobby.guests) {
            Row(Modifier.fillMaxWidth().background(MaterialTheme.colorScheme.primaryContainer).padding(start = 16.dp, end = 4.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(texts["calls:knockTitle"].replace("{{name}}", guest.name), Modifier.weight(1f), style = MaterialTheme.typography.bodySmall)
                TextButton({ act { runCatching { rejectCallGuest(lobby.inviteId, guest.id) } } }, Modifier.heightIn(min = 48.dp)) { Text(texts["calls:reject"]) }
                TextButton({ act { runCatching { admitCallGuest(lobby.inviteId, guest.id) } } }, Modifier.heightIn(min = 48.dp)) { Text(texts["calls:admit"]) }
            }
        }
    }
}

@Composable
private fun Joining(call: Call) {
    val texts = LocalTexts.current
    Column(Modifier.fillMaxSize(), Arrangement.spacedBy(14.dp, Alignment.CenterVertically), Alignment.CenterHorizontally) {
        CircularProgressIndicator()
        Text(texts["calls:joiningRoom"].replace("{{room}}", call.roomName), color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

@Composable
private fun Stage(repository: CoreRepository, call: Call, act: (suspend CacCore.() -> Unit) -> Unit) {
    val texts = LocalTexts.current
    when (val layout = call.layout) {
        is VoiceLayout.Grid -> BoxWithConstraints(Modifier.fillMaxSize().padding(10.dp)) {
            // One under another up to three; from four, two across, or they are slivers.
            val across = if (layout.tiles.size > 3) 2 else 1
            val rows = layout.tiles.chunked(across)
            val height = maxOf(140.dp, (maxHeight - 10.dp * (rows.size - 1)) / rows.size)
            LazyColumn(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                items(rows, key = { row -> row.first().identity }) { row ->
                    Row(Modifier.fillMaxWidth().height(height), Arrangement.spacedBy(10.dp)) {
                        for (tile in row) {
                            Tile(repository, tile, Modifier.weight(1f).fillMaxSize(), small = false) { if (tile.camera) act { focusCallVideo(tile.identity, VideoSource.CAMERA) } }
                        }
                        repeat(across - row.size) { Box(Modifier.weight(1f)) }
                    }
                }
            }
        }
        is VoiceLayout.Stage -> Column(Modifier.fillMaxSize().padding(10.dp), Arrangement.spacedBy(10.dp)) {
            val item = layout.onStage
            Box(Modifier.weight(1f).fillMaxWidth().clip(CardShape).background(Color.Black).border(2.dp, MaterialTheme.colorScheme.primary, CardShape)) {
                // A shared screen is small on a phone: two fingers make it readable.
                var scale by remember(item.identity, item.source) { mutableFloatStateOf(1f) }
                var shift by remember(item.identity, item.source) { mutableStateOf(Offset.Zero) }
                val zoom = rememberTransformableState { factor, pan, _ ->
                    scale = (scale * factor).coerceIn(1f, 5f)
                    shift = if (scale == 1f) Offset.Zero else shift + pan
                }
                Video(repository, item.identity, item.source, fill = false, Modifier.fillMaxSize().transformable(zoom).graphicsLayer(scaleX = scale, scaleY = scale, translationX = shift.x, translationY = shift.y))
                val caption = if (item.source == VideoSource.SCREEN) texts["calls:isSharing"].replace("{{name}}", item.name) else item.name
                Text(caption, Modifier.align(Alignment.BottomStart).padding(10.dp).background(Color.Black.copy(alpha = 0.65f), CircleShape).padding(horizontal = 10.dp, vertical = 4.dp), Color.White, style = MaterialTheme.typography.labelMedium)
                if (call.state.focus != null) {
                    TextButton({ act { focusCallVideo(item.identity, item.source) } }, Modifier.align(Alignment.TopEnd).padding(6.dp).heightIn(min = 48.dp).background(Color.Black.copy(alpha = 0.65f), ControlShape)) {
                        Text(texts["calls:backToGrid"], color = Color.White)
                    }
                }
            }
            LazyRow(Modifier.height(104.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                items(layout.strip, key = { it.identity }) { tile ->
                    Tile(repository, tile, Modifier.width(128.dp).fillMaxSize(), small = true) { if (tile.camera) act { focusCallVideo(tile.identity, VideoSource.CAMERA) } }
                }
            }
        }
    }
}

@Composable
private fun Tile(repository: CoreRepository, tile: VoiceTile, modifier: Modifier, small: Boolean, onClick: () -> Unit) {
    val texts = LocalTexts.current
    val colours = MaterialTheme.colorScheme
    val speaking = LocalPalette.current.success
    val audio by repository.calls.audio.collectAsStateWithLifecycle()
    val muted = tile.muted || (tile.me && audio.interrupted)
    Box(
        modifier.clip(CardShape).background(colours.surfaceContainerLow).border(2.dp, if (tile.speaking) speaking else colours.outlineVariant, CardShape)
            .clickable(enabled = tile.camera, role = Role.Button, onClickLabel = texts["calls:toStage"], onClick = onClick),
    ) {
        Box(Modifier.align(Alignment.Center).size(if (small) 40.dp else 72.dp).background(colours.primaryContainer, CircleShape), Alignment.Center) {
            Text(tile.initials, style = if (small) MaterialTheme.typography.labelLarge else MaterialTheme.typography.titleLarge, color = colours.onPrimaryContainer)
        }
        if (tile.camera) Video(repository, tile.identity, VideoSource.CAMERA, fill = true, Modifier.fillMaxSize())
        Row(
            Modifier.align(Alignment.BottomStart).padding(8.dp).background(colours.background.copy(alpha = 0.8f), CircleShape).padding(horizontal = 10.dp, vertical = 4.dp),
            Arrangement.spacedBy(6.dp),
            Alignment.CenterVertically,
        ) {
            if (muted) Icon(painterResource(R.drawable.ic_mic_off), texts["common:voice.mute"], Modifier.size(14.dp), colours.error)
            Text(tile.name, style = MaterialTheme.typography.labelMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
            if (tile.guest) Text(texts["calls:guestBadge"], style = MaterialTheme.typography.labelSmall, color = colours.primary)
        }
    }
}

@Composable
private fun Video(repository: CoreRepository, identity: String, source: VideoSource, fill: Boolean, modifier: Modifier) {
    val changes by repository.calls.videoChanges.collectAsStateWithLifecycle()
    val track = remember(identity, source, changes) { repository.calls.videoTrack(identity, source) } ?: return
    androidx.compose.runtime.key(track) {
        AndroidView(
            factory = { context ->
                TextureViewRenderer(context).also { view ->
                    repository.calls.prepare(view, fill)
                    track.addRenderer(view)
                }
            },
            modifier = modifier,
            onRelease = { view ->
                runCatching { track.removeRenderer(view) }
                view.release()
            },
        )
    }
}

@Composable
private fun Round(icon: Int, label: String, caption: Int, active: Boolean, modifier: Modifier = Modifier, alarm: Boolean = true, filled: Color? = null, onClick: () -> Unit) {
    val colours = MaterialTheme.colorScheme
    val tone = if (alarm) colours.error else colours.primary
    // A phone has no hover: each button says in a word what it is.
    Column(modifier.width(68.dp), Arrangement.spacedBy(6.dp), Alignment.CenterHorizontally) {
    Box(
        Modifier.size(56.dp).clip(CircleShape)
            .background(filled ?: if (active) tone.copy(alpha = 0.14f) else colours.surfaceContainerLow)
            .border(1.dp, filled ?: if (active) tone else colours.outline, CircleShape)
            .clickable(role = Role.Button, onClick = onClick)
            .semantics { contentDescription = label },
        Alignment.Center,
    ) {
        Icon(painterResource(icon), null, Modifier.size(22.dp), if (filled != null) colours.background else if (active) tone else colours.onSurface)
    }
    Text(LocalTexts.current.resource(caption), Modifier.clearAndSetSemantics {}, colours.onSurfaceVariant, style = MaterialTheme.typography.labelSmall, textAlign = TextAlign.Center)
    }
}

@Composable
internal fun IconButton48(icon: Int, label: String, modifier: Modifier = Modifier, tint: Color? = null, onClick: () -> Unit) {
    Box(modifier.size(48.dp).clip(CircleShape).clickable(role = Role.Button, onClick = onClick).semantics { contentDescription = label }, Alignment.Center) {
        Icon(painterResource(icon), null, Modifier.size(20.dp), tint ?: MaterialTheme.colorScheme.onSurface)
    }
}

private fun AudioRoute.icon() = when (this) {
    AudioRoute.BLUETOOTH -> R.drawable.ic_bluetooth
    AudioRoute.HEADSET -> R.drawable.ic_headset
    AudioRoute.SPEAKER -> R.drawable.ic_speaker
    AudioRoute.EARPIECE -> R.drawable.ic_earpiece
}

private fun AudioRoute.label() = when (this) {
    AudioRoute.BLUETOOTH -> R.string.call_route_bluetooth
    AudioRoute.HEADSET -> R.string.call_route_headset
    AudioRoute.SPEAKER -> R.string.call_route_speaker
    AudioRoute.EARPIECE -> R.string.call_route_earpiece
}

/** Where the sound goes: the phone's own answer to the web's device settings. */
@Composable
private fun Output(repository: CoreRepository, audio: CallAudio) {
    val texts = LocalTexts.current
    var open by remember { mutableStateOf(false) }
    val now = audio.route ?: AudioRoute.SPEAKER
    Box {
        Round(now.icon(), "${texts.resource(R.string.call_output)}: ${texts.resource(now.label())}", R.string.call_caption_output, active = false) { open = true }
        DropdownMenu(open, { open = false }) {
            for (route in audio.routes) {
                DropdownMenuItem(
                    text = { Text(texts.resource(route.label()), fontWeight = if (route == now) FontWeight.SemiBold else null) },
                    leadingIcon = { Icon(painterResource(route.icon()), null, Modifier.size(18.dp)) },
                    trailingIcon = { if (route == now) Icon(painterResource(R.drawable.ic_check), null, Modifier.size(18.dp)) },
                    onClick = {
                        open = false
                        repository.calls.selectRoute(route)
                    },
                )
            }
        }
    }
}

@Composable
private fun Controls(repository: CoreRepository, call: Call, act: (suspend CacCore.() -> Unit) -> Unit) {
    val texts = LocalTexts.current
    val context = LocalContext.current
    val audio by repository.calls.audio.collectAsStateWithLifecycle()
    val camera = call.state.camera
    // Refused or not, the engine says which: it checks the permission itself.
    val askCamera = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { act { toggleCallCamera() } }
    Column(Modifier.fillMaxWidth().background(MaterialTheme.colorScheme.surfaceContainer), horizontalAlignment = Alignment.CenterHorizontally) {
        if (camera == Publishing.ON) {
            TextButton({ repository.calls.flipCamera() }, Modifier.heightIn(min = 48.dp)) {
                Icon(painterResource(R.drawable.ic_flip_camera), null, Modifier.padding(end = 8.dp).size(18.dp))
                Text(texts.resource(R.string.call_flip_camera))
            }
        }
        Row(Modifier.fillMaxWidth().padding(vertical = 14.dp), Arrangement.SpaceEvenly, Alignment.CenterVertically) {
            val mic = call.state.mic
            Round(if (callMic(call.state.mic, audio.interrupted, call.listenOnly != null) == CallMic.OPEN) R.drawable.ic_mic else R.drawable.ic_mic_off, texts[if (mic) "common:voice.mute" else "common:voice.unmute"], R.string.call_caption_mic, active = !mic) { act { toggleCallMic() } }
            val cam = camera != Publishing.OFF
            Round(if (cam) R.drawable.ic_video else R.drawable.ic_video_off, texts[if (cam) "common:voice.cameraOff" else "common:voice.cameraOn"], R.string.call_caption_camera, active = cam, alarm = false) {
                if (!cam && context.checkSelfPermission(Manifest.permission.CAMERA) != PackageManager.PERMISSION_GRANTED) askCamera.launch(Manifest.permission.CAMERA)
                else act { toggleCallCamera() }
            }
            Output(repository, audio)
            val deaf = call.state.deaf
            Round(if (deaf) R.drawable.ic_headphone_off else R.drawable.ic_headphones, texts[if (deaf) "common:voice.undeafen" else "common:voice.deafen"], R.string.call_caption_deafen, active = deaf) { act { toggleCallDeaf() } }
            Round(R.drawable.ic_phone_off, texts["common:voice.leave"], R.string.call_caption_leave, active = false, filled = MaterialTheme.colorScheme.error) { act { leaveCall() } }
        }
    }
}

@Composable
private fun CallChatPanel(call: Call, send: suspend (String) -> Unit) {
    val texts = LocalTexts.current
    val scope = rememberCoroutineScope()
    var draft by rememberSaveable { mutableStateOf("") }
    var failed by remember { mutableStateOf<String?>(null) }
    var sending by remember { mutableStateOf(false) }
    val messages = call.state.chat.messages
    val list = rememberLazyListState()
    LaunchedEffect(messages.size) { if (messages.isNotEmpty()) list.scrollToItem(messages.lastIndex) }
    fun submit() {
        if (draft.isBlank() || sending) return
        sending = true
        scope.launch {
            // What was written stays in the field until the server has it.
            runCatching { send(draft) }.onSuccess {
                draft = ""
                failed = null
            }.onFailure { failed = texts["common:last.requestsFailing"] }
            sending = false
        }
    }
    Column(Modifier.fillMaxSize()) {
        LazyColumn(Modifier.weight(1f).fillMaxWidth().padding(horizontal = 16.dp), list, verticalArrangement = Arrangement.spacedBy(12.dp)) {
            items(messages, key = { it.id }) { message ->
                Column(Modifier.padding(top = 4.dp)) {
                    Text(message.authorName, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    Text(message.body, style = MaterialTheme.typography.bodyMedium)
                }
            }
        }
        failed?.let { Text(it, Modifier.padding(horizontal = 16.dp), MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall) }
        Row(Modifier.padding(start = 12.dp, end = 4.dp, top = 8.dp, bottom = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            Box(Modifier.weight(1f)) {
                Field(draft, { draft = it }, placeholder = texts.resource(R.string.call_message_hint), keyboard = KeyboardOptions(imeAction = ImeAction.Send), actions = KeyboardActions(onSend = { submit() }))
            }
            IconButton48(R.drawable.ic_send, texts["chat:send"], tint = MaterialTheme.colorScheme.primary, onClick = ::submit)
        }
    }
}
