package dev.guzstudio.cac.ui

import androidx.compose.ui.semantics.Role
import androidx.compose.foundation.clickable
import android.os.Build
import android.text.format.DateFormat
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.FilterChip
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import com.journeyapps.barcodescanner.ScanContract
import com.journeyapps.barcodescanner.ScanOptions
import dev.guzstudio.cac.R
import dev.guzstudio.cac.core.CacException
import dev.guzstudio.cac.core.PendingPcLink
import dev.guzstudio.cac.core.errorPhrase
import dev.guzstudio.cac.core.parsePcQr
import dev.guzstudio.cac.core.pcMessageNote
import dev.guzstudio.cac.core.pcStatusLine
import dev.guzstudio.cac.data.CoreRepository
import java.util.Date
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import uniffi.cac_core.LinkedPc
import uniffi.cac_core.PcMessage
import uniffi.cac_core.PcQr

/*
 * «Mi PC»: talking to the Claude sessions of the person's computer. A screen of
 * its own, to be hung from Comunicación when that one exists; the rules are in
 * `core/src/linked_pc.rs`.
 */

private const val Refresh = 2500L

/** Runs [work] again and again while the screen is in view. */
@Composable
private fun WhileVisible(key: Any?, work: suspend () -> Unit) {
    val owner = LocalLifecycleOwner.current
    LaunchedEffect(owner, key) {
        owner.repeatOnLifecycle(Lifecycle.State.STARTED) {
            while (true) {
                work()
                delay(Refresh)
            }
        }
    }
}

@Composable
fun MyPcScreen(repository: CoreRepository, onBack: () -> Unit) {
    val texts = LocalTexts.current
    var pcs by remember { mutableStateOf<List<LinkedPc>?>(null) }
    var open by rememberSaveable { mutableStateOf<String?>(null) }
    var problem by remember { mutableStateOf<String?>(null) }
    // Cuándo se supo por última vez: sin conexión, lo pintado es de entonces.
    var seenAt by remember { mutableStateOf<Date?>(null) }
    val offline by repository.disconnected.collectAsStateWithLifecycle(false)
    val context = LocalContext.current

    WhileVisible(Unit) {
        try {
            pcs = repository.core().linkedPcs()
            seenAt = Date()
            problem = null
        } catch (error: CacException) {
            problem = errorPhrase(texts.locale, error, null)
        }
    }

    val shown = pcs?.let { all -> all.firstOrNull { it.id == open } ?: all.singleOrNull() }
    val choosing = open != null && (pcs?.size ?: 0) > 1
    BackHandler(choosing) { open = null }

    Column(Modifier.fillMaxSize()) {
        Row(Modifier.fillMaxWidth().heightIn(min = 52.dp).padding(horizontal = 4.dp), verticalAlignment = Alignment.CenterVertically) {
            IconButton({ if (choosing) open = null else onBack() }) { Icon(painterResource(R.drawable.ic_back), texts.resource(R.string.back), Modifier.size(22.dp)) }
            Column(Modifier.weight(1f).padding(horizontal = 4.dp)) {
                Text(shown?.name ?: texts["common:pc.title"], style = MaterialTheme.typography.titleMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                shown?.let {
                    val stale = seenAt?.takeIf { offline || problem != null }
                    val line = if (stale == null) pcStatusLine(texts.locale, it)
                    else texts["common:pc.lastSeen"].replace("{{time}}", DateFormat.getTimeFormat(context).format(stale))
                    Text(line, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.testTag("pc-status"))
                }
            }
            shown?.let { PcMenu(repository, it) { open = null; pcs = null } }
        }
        HorizontalDivider()
        // Sin conexión ya lo dice el aviso de arriba: una sola vez.
        problem?.takeUnless { offline }?.let { Text(it, Modifier.padding(16.dp), color = MaterialTheme.colorScheme.error) }
        when {
            shown != null -> Conversation(repository, shown)
            else -> Column(Modifier.padding(16.dp), Arrangement.spacedBy(12.dp)) {
                val all = pcs ?: return@Column
                if (all.isEmpty()) Text(texts["common:pc.none"])
                for (pc in all) OutlinedButton({ open = pc.id }, Modifier.fillMaxWidth(), shape = ControlShape) { Text(pc.name) }
                OwnScan(all) { open = it }
            }
        }
    }
}

/** What can be done to the computer. Disconnecting is kept out of reach of a stray tap, and asks. */
@Composable
private fun PcMenu(repository: CoreRepository, pc: LinkedPc, done: () -> Unit) {
    val texts = LocalTexts.current
    val scope = rememberCoroutineScope()
    var open by remember { mutableStateOf(false) }
    var asking by remember { mutableStateOf(false) }
    Box {
        IconButton({ open = true }) { Icon(painterResource(R.drawable.ic_dots), texts["nav:mobile.more"], Modifier.size(20.dp)) }
        DropdownMenu(open, { open = false }) {
            DropdownMenuItem({ Text(texts["common:pc.disconnect"]) }, {
                open = false
                asking = true
            })
        }
    }
    if (!asking) return
    AlertDialog(
        onDismissRequest = { asking = false },
        text = { Text(texts["common:pc.disconnectAsk"]) },
        confirmButton = {
            TextButton({
                asking = false
                scope.launch {
                    try {
                        repository.core().disconnectPc(pc.id)
                        done()
                    } catch (_: CacException) {
                        // The next refresh shows it is still there.
                    }
                }
            }) { Text(texts["common:pc.disconnect"]) }
        },
        dismissButton = { TextButton({ asking = false }) { Text(texts["common:pc.cancel"]) } },
    )
}

/** Whether to show any way into «Mi PC»: not until the server says it has it. */
@Composable
internal fun rememberHasPc(repository: CoreRepository): Boolean {
    var has by rememberSaveable { mutableStateOf(false) }
    val offline by repository.disconnected.collectAsStateWithLifecycle(false)
    LaunchedEffect(offline) {
        try {
            has = repository.core().hasLinkedPc()
        } catch (_: CacException) {
            // No answer: keep what was known.
        }
    }
    return has
}

/** The way in from the direct conversations. */
@Composable
internal fun MyPcRow(onClick: () -> Unit) {
    val texts = LocalTexts.current
    Row(
        Modifier.fillMaxWidth().clickable(role = Role.Button, onClick = onClick).heightIn(min = 56.dp).padding(horizontal = 16.dp),
        Arrangement.spacedBy(12.dp),
        Alignment.CenterVertically,
    ) {
        Icon(painterResource(R.drawable.ic_monitor), null, Modifier.size(20.dp), MaterialTheme.colorScheme.onSurfaceVariant)
        Text(texts["common:pc.title"], style = MaterialTheme.typography.bodyMedium)
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Conversation(repository: CoreRepository, pc: LinkedPc) {
    val texts = LocalTexts.current
    val scope = rememberCoroutineScope()
    var messages by remember(pc.id) { mutableStateOf<List<PcMessage>>(emptyList()) }
    var draft by rememberSaveable(pc.id) { mutableStateOf("") }
    var target by rememberSaveable(pc.id) { mutableStateOf<String?>(null) }
    var sending by remember { mutableStateOf(false) }
    var problem by remember { mutableStateOf<String?>(null) }
    var changed by remember { mutableStateOf(0) }
    val list = rememberLazyListState()
    val offline by repository.disconnected.collectAsStateWithLifecycle(false)

    WhileVisible(pc.id to changed) {
        try {
            messages = repository.core().pcMessages(pc.id)
        } catch (_: CacException) {
            // The list above already says the connection is failing.
        }
    }
    LaunchedEffect(messages.size) { if (messages.isNotEmpty()) list.scrollToItem(messages.lastIndex) }

    fun run(work: suspend () -> Unit) {
        scope.launch {
            sending = true
            problem = null
            try {
                work()
                changed++
            } catch (error: CacException) {
                problem = errorPhrase(texts.locale, error, null)
            } finally {
                sending = false
            }
        }
    }

    Column(Modifier.fillMaxSize()) {
        LazyColumn(Modifier.weight(1f).fillMaxWidth(), list, verticalArrangement = Arrangement.spacedBy(8.dp), contentPadding = androidx.compose.foundation.layout.PaddingValues(12.dp)) {
            items(messages, key = { it.id }) { message ->
                Column(Modifier.fillMaxWidth(), horizontalAlignment = if (message.fromPc) Alignment.Start else Alignment.End) {
                    Text(
                        message.body,
                        Modifier.background(if (message.fromPc) MaterialTheme.colorScheme.surfaceContainer else MaterialTheme.colorScheme.primaryContainer, ControlShape)
                            .padding(horizontal = 12.dp, vertical = 8.dp),
                    )
                    pcMessageNote(texts.locale, message)?.let { note ->
                        Text(note.text, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        if (note.choose) Reassign(pc, message) { session -> run { repository.core().assignPcMessage(pc.id, message.id, session) } }
                    }
                }
            }
        }
        problem?.let { Text(it, Modifier.padding(horizontal = 16.dp), color = MaterialTheme.colorScheme.error) }
        // A quién va el siguiente mensaje. Sin ninguna marcada, lo decide cac.
        // Sin conexión no se sabe quién sigue escuchando.
        if (pc.sessions.size > 1 && !offline) {
            FlowRow(Modifier.padding(horizontal = 12.dp), horizontalArrangement = Arrangement.spacedBy(8.dp), itemVerticalAlignment = Alignment.CenterVertically) {
                Text(texts["common:pc.to"], style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                for (session in pc.sessions) {
                    val chosen = target == session.sessionId
                    FilterChip(chosen, { target = if (chosen) null else session.sessionId }, { Text(session.name) }, shape = ControlShape)
                }
            }
        }
        Text(texts["common:pc.limit"], Modifier.padding(horizontal = 16.dp), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        Row(Modifier.padding(12.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) { Field(draft, { draft = it }, Modifier.testTag("pc-draft"), placeholder = texts["common:pc.write"]) }
            IconButton(
                {
                    val body = draft
                    run {
                        repository.core().sendToPc(pc.id, body, target?.takeIf { id -> pc.sessions.any { it.sessionId == id } })
                        if (draft == body) draft = ""
                    }
                },
                enabled = !sending && draft.isNotBlank(),
            ) { Icon(painterResource(R.drawable.ic_send), texts["common:pc.send"], Modifier.size(22.dp)) }
        }
    }
}

/**
 * What can be done with a message nobody is working on. When cac could not tell
 * whom it is for, the sessions are the answer and are all in sight; when it is
 * already with one, moving it is the exception and waits behind its own name.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Reassign(pc: LinkedPc, message: PcMessage, give: (String) -> Unit) {
    val texts = LocalTexts.current
    if (message.state == "choose") {
        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            for (session in pc.sessions) OutlinedButton({ give(session.sessionId) }, shape = ControlShape) { Text(session.name) }
        }
        return
    }
    val others = pc.sessions.filter { it.name != message.sessionName }
    if (others.isEmpty()) return
    var open by remember { mutableStateOf(false) }
    Box {
        TextButton({ open = true }) { Text(texts["common:pc.moveTo"]) }
        DropdownMenu(open, { open = false }) {
            for (session in others) DropdownMenuItem({ Text(session.name) }, {
                open = false
                give(session.sessionId)
            })
        }
    }
}

/** The camera, and behind a link a field for whoever cannot use it. Gives back only what is a cac QR. */
@Composable
private fun QrInput(onQr: (PcQr) -> Unit) {
    val texts = LocalTexts.current
    var pasting by rememberSaveable { mutableStateOf(false) }
    var pasted by remember { mutableStateOf("") }
    var bad by remember { mutableStateOf(false) }
    fun read(text: String) {
        val qr = parsePcQr(text)
        bad = qr == null
        qr?.let(onQr)
    }
    val camera = rememberLauncherForActivityResult(ScanContract()) { result -> result.contents?.let(::read) }
    val prompt = texts["common:pc.scan"]

    OutlinedButton(
        { camera.launch(ScanOptions().setDesiredBarcodeFormats(ScanOptions.QR_CODE).setPrompt(prompt).setBeepEnabled(false).setOrientationLocked(false)) },
        Modifier.fillMaxWidth().heightIn(min = 48.dp),
        shape = ControlShape,
    ) { Text(prompt) }
    if (!pasting) {
        TextButton({ pasting = true }, Modifier.fillMaxWidth()) { Text(texts["common:pc.pasteLink"]) }
        return
    }
    Field(
        pasted,
        { pasted = it; bad = false },
        Modifier.testTag("pc-paste"),
        placeholder = texts["common:pc.paste"],
        // Un código no se corrige ni se le ponen mayúsculas.
        keyboard = KeyboardOptions(capitalization = KeyboardCapitalization.None, autoCorrectEnabled = false, keyboardType = KeyboardType.Ascii),
    )
    // Con botón y no al teclear: un código a medias no se puede reclamar.
    if (pasted.isNotBlank()) TextButton({ read(pasted.trim()) }) { Text(texts["common:pc.continue"]) }
    if (bad) Text(texts["common:pc.badQr"], color = MaterialTheme.colorScheme.error)
}

/** Scanning with someone already in: it only opens a computer that is theirs. */
@Composable
private fun OwnScan(mine: List<LinkedPc>, open: (String) -> Unit) {
    val texts = LocalTexts.current
    var foreign by remember { mutableStateOf(false) }
    QrInput { qr ->
        foreign = mine.none { it.id == qr.pcId }
        if (!foreign) open(qr.pcId)
    }
    if (foreign) Text(texts["common:pc.notMine"], color = MaterialTheme.colorScheme.error)
}

/**
 * Signing in by scanning the QR of «Conectar esta PC», around the usual [form].
 * Once a code is claimed the form goes away: what is left says which account
 * and computer it is, and the person goes on or cancels.
 */
@Composable
fun PcSignIn(repository: CoreRepository, form: @Composable () -> Unit) {
    val texts = LocalTexts.current
    val scope = rememberCoroutineScope()
    var pending by remember { mutableStateOf<PendingPcLink?>(null) }
    var waiting by remember { mutableStateOf(false) }
    var problem by remember { mutableStateOf<String?>(null) }

    fun failed(error: CacException) {
        problem = if (error is CacException.Server && error.status == 410.toUShort()) texts["common:pc.qrExpired"]
        else errorPhrase(texts.locale, error, "common:pc.linkFailed")
        pending = null
        waiting = false
    }

    val link = pending
    val offered = rememberHasPc(repository)
    if (link == null) {
        form()
        if (offered) QrInput { qr ->
            problem = null
            scope.launch {
                try {
                    pending = repository.core().claimPcLink(qr, Build.MODEL)
                } catch (error: CacException) {
                    failed(error)
                }
            }
        }
        problem?.let { Text(it, color = MaterialTheme.colorScheme.error) }
        return
    }
    val claim = link.claim()
    Text(texts["common:pc.enterAs"].replace("{{account}}", claim.account).replace("{{pc}}", claim.pcName))
    Text(claim.check, Modifier.fillMaxWidth().testTag("pc-check"), style = MaterialTheme.typography.displayMedium, textAlign = TextAlign.Center)
    if (waiting) {
        Text(texts["common:pc.check"].replace("{{check}}", claim.check), style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
        LaunchedEffect(link) {
            while (true) {
                try {
                    if (repository.core().finishPcLink(link) != null) break
                } catch (error: CacException) {
                    failed(error)
                    break
                }
                delay(Refresh)
            }
        }
    } else {
        // El sí de este lado: sin él, un QR ajeno metería el teléfono en otra cuenta.
        PrimaryButton(texts["common:pc.continue"]) { waiting = true }
    }
    TextButton({ pending = null; waiting = false }, Modifier.fillMaxWidth()) { Text(texts["common:pc.cancel"]) }
}
