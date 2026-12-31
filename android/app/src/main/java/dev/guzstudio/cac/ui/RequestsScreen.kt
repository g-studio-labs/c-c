package dev.guzstudio.cac.ui

import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import uniffi.cac_core.AnswerTyped
import dev.guzstudio.cac.core.CacException
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.text.format.DateUtils
import android.widget.Toast
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.selection.selectable
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.guzstudio.cac.R
import dev.guzstudio.cac.core.RequestLine
import dev.guzstudio.cac.core.RequestsView
import dev.guzstudio.cac.core.maxAttachmentBytes
import dev.guzstudio.cac.data.CoreRepository
import dev.guzstudio.cac.data.Stage
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch
import uniffi.cac_core.AgentRequest
import uniffi.cac_core.AnswerDraft
import uniffi.cac_core.RequestKind
import uniffi.cac_core.RequestScope
import uniffi.cac_core.RequestStatus

/** «Por atender»: what agents are waiting for, each with the buttons of its kind. */
@Composable
internal fun RequestsScreen(repository: CoreRepository, stage: Stage.Ready) {
    // Why an answer did not go as asked. Here, so it outlives its card.
    var notice by rememberSaveable { mutableStateOf<String?>(null) }
    val answering = rememberCoroutineScope()
    notice?.let { said ->
        AlertDialog(
            onDismissRequest = { notice = null },
            text = { Text(said) },
            confirmButton = { TextButton({ notice = null }) { Text(LocalTexts.current["work:requests.closeConfirm"]) } },
        )
    }
    val texts = LocalTexts.current
    val navigator = LocalNavigator.current
    val changes by repository.changes.collectAsStateWithLifecycle()
    val tick = repository.ticks()
    val view by produceState<RequestsView?>(null, changes, tick, texts.locale, stage.visit) {
        // One of another visit is of another person.
        value = repository.core().requestsView(texts.locale).takeIf { it.visit == stage.visit }
    }
    DisposableEffect(Unit) {
        repository.act {
            it.showRequests()
            it.loadRequests()
        }
        onDispose { repository.act { it.leaveRequests() } }
    }
    val state = view?.state

    Column(Modifier.fillMaxSize()) {
        Row(Modifier.fillMaxWidth().padding(start = 4.dp, end = 16.dp), Arrangement.spacedBy(4.dp), Alignment.CenterVertically) {
            IconButton(navigator::back) { Icon(painterResource(R.drawable.ic_back), texts.resource(R.string.back), Modifier.size(22.dp)) }
            Text(texts["work:requests.title"], Modifier.weight(1f).semantics { heading() }, style = MaterialTheme.typography.titleLarge)
        }
        Text(
            texts["work:requests.lead"],
            Modifier.padding(start = 16.dp, end = 16.dp, bottom = 8.dp),
            MaterialTheme.colorScheme.onSurfaceVariant,
            style = MaterialTheme.typography.bodyMedium,
        )
        Segments(
            listOf(texts["work:requests.scope.mine"] to null, texts["work:requests.scope.team"] to null),
            if (state?.scope == RequestScope.TEAM) 1 else 0,
            Modifier.padding(horizontal = 16.dp),
        ) { at -> repository.act { it.setRequestScope(if (at == 0) RequestScope.MINE else RequestScope.TEAM) } }
        // The one someone came for (a line of «Hoy», a notice), brought into view once.
        val list = rememberLazyListState()
        val wanted = state?.highlight
        var shownFor by rememberSaveable { mutableStateOf<String?>(null) }
        LaunchedEffect(wanted, state?.open?.size, state?.closed?.size, state?.resolvedOpen) {
            if (state == null || wanted == null || shownFor == wanted) return@LaunchedEffect
            val above = state.elsewhere.size + (if (state.failed) 1 else 0)
            val open = state.open.indexOfFirst { it.code.equals(wanted, ignoreCase = true) }
            val closed = if (state.resolvedOpen) state.closed.indexOfFirst { it.code.equals(wanted, ignoreCase = true) } else -1
            val at = when {
                open >= 0 -> above + open
                // After the open ones, the «more» row and the fold of the resolved.
                closed >= 0 -> above + (if (state.open.isEmpty()) 1 else state.open.size) + (if (state.openPaging.more) 1 else 0) + 1 + closed
                else -> return@LaunchedEffect
            }
            list.scrollToItem(at)
            shownFor = wanted
        }
        LazyColumn(Modifier.fillMaxSize(), list, contentPadding = PaddingValues(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
            if (state == null || (!state.loaded && !state.failed)) {
                skeleton(texts)
                return@LazyColumn
            }
            items(state.elsewhere, key = { "org-${it.orgId}" }) { other ->
                Text(
                    view?.elsewhere?.get(other.orgId).orEmpty(),
                    Modifier.fillMaxWidth().clip(ControlShape).background(LocalPalette.current.muted)
                        .clickable(role = Role.Button) { repository.act { it.switchOrg(other.orgId) } }
                        .heightIn(min = 48.dp).padding(horizontal = 12.dp, vertical = 12.dp),
                    style = MaterialTheme.typography.bodyMedium,
                )
            }
            if (state.failed) {
                item(key = "failed") {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Text(texts["work:requests.errLoad"], Modifier.weight(1f), MaterialTheme.colorScheme.error)
                        TextButton({ repository.act { it.loadRequests() } }) { Text(texts["nav:updater.retry"]) }
                    }
                }
            }
            if (state.loaded && state.open.isEmpty()) {
                message(texts[if (state.scope == RequestScope.MINE) "work:requests.empty" else "work:requests.emptyTeam"])
            }
            items(state.open, key = { it.code }) { request ->
                RequestCard(repository, stage, request, view?.lines?.get(request.code), answering, request.code.equals(wanted, ignoreCase = true)) { notice = it }
            }
            if (state.openPaging.more) {
                item(key = "more") { LaunchedEffect(state.open.size) { repository.core().loadMoreRequests() } }
            }
            // The web folds the closed ones; what is in there is only asked for when unfolded.
            item(key = "resolved") {
                TextButton({ repository.act { it.setRequestsResolvedOpen(!state.resolvedOpen) } }, Modifier.heightIn(min = 48.dp)) {
                    Icon(painterResource(if (state.resolvedOpen) R.drawable.ic_down else R.drawable.ic_right), null, Modifier.size(16.dp))
                    val count = state.closed.size
                    Text(
                        if (state.resolvedOpen && state.closedPaging.loaded) texts["work:requests.resolved"].replace("{{count}}", count.toString()) else texts["work:requests.resolvedTitle"],
                        Modifier.padding(start = 6.dp),
                        style = MaterialTheme.typography.labelLarge,
                    )
                }
            }
            if (state.resolvedOpen) {
                items(state.closed, key = { it.code }) { request ->
                    RequestCard(repository, stage, request, view?.lines?.get(request.code), answering, request.code.equals(wanted, ignoreCase = true)) { notice = it }
                }
                if (state.closedPaging.more) {
                    item(key = "more-closed") { LaunchedEffect(state.closed.size) { repository.core().loadMoreRequests() } }
                }
            }
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun RequestCard(repository: CoreRepository, stage: Stage.Ready, request: AgentRequest, line: RequestLine?, answering: CoroutineScope, cameFor: Boolean, tell: (String) -> Unit) {
    val texts = LocalTexts.current
    val navigator = LocalNavigator.current
    val context = LocalContext.current
    val colours = MaterialTheme.colorScheme
    val quiet = colours.onSurfaceVariant
    val link: (String) -> Unit = { openInBrowser(context, it) }
    Column(
        Modifier.fillMaxWidth().clip(CardShape).border(if (cameFor) 2.dp else 1.dp, if (cameFor) colours.primary else colours.outlineVariant, CardShape).padding(14.dp),
        Arrangement.spacedBy(10.dp),
    ) {
        Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
            Text(line?.kind.orEmpty(), Modifier.background(LocalPalette.current.muted, ControlShape).padding(horizontal = 8.dp, vertical = 3.dp), style = MaterialTheme.typography.labelMedium)
            Text(line?.createdAt?.let(::ago).orEmpty(), Modifier.weight(1f), quiet, style = MaterialTheme.typography.bodySmall)
            TextButton({ copy(context, request.code, texts["work:requests.copied"].replace("{{code}}", request.code)) }) {
                Icon(painterResource(R.drawable.ic_copy), null, Modifier.size(14.dp))
                Text(request.code, Modifier.padding(start = 6.dp), style = MaterialTheme.typography.labelMedium, fontFamily = FontFamily.Monospace)
            }
        }
        line?.task?.takeIf { it.isNotEmpty() }?.let { task ->
            Text(
                task,
                Modifier.fillMaxWidth().clickable(role = Role.Button, onClickLabel = texts["work:requests.openTask"]) { navigator.open(Route.Task(request.task.id)) }
                    .heightIn(min = 48.dp).padding(vertical = 8.dp),
                colours.primary,
                style = MaterialTheme.typography.labelLarge,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
            )
        }
        Prose(request.summary, link)
        val asked = texts["work:requests.askedBy"].replace("{{name}}", request.requestedBy.name) +
            (if (request.via == "mcp") " ${texts["work:requests.viaAgent"]}" else "") +
            " · " + texts["work:requests.waitsOn"].replace("{{name}}", request.requestedOf.name)
        Text(asked, color = quiet, style = MaterialTheme.typography.bodySmall)
        KindBody(request, link)
        WhyAsked(request, link)
        when {
            request.status != RequestStatus.OPEN -> Outcome(request, line, link)
            request.canAnswer -> Answer(repository, stage, request, answering, tell)
            else -> Text(texts["work:requests.notYours"].replace("{{name}}", request.requestedOf.name), color = quiet, style = MaterialTheme.typography.bodySmall)
        }
    }
}

@Composable
private fun Part(label: String, content: @Composable () -> Unit) {
    Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
        Text(label, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
        content()
    }
}

@Composable
private fun Boxed(content: @Composable () -> Unit) {
    Column(Modifier.fillMaxWidth().background(LocalPalette.current.muted, ControlShape).padding(12.dp)) { content() }
}

@Composable
private fun Steps(steps: List<String>, link: (String) -> Unit) {
    steps.forEachIndexed { at, step ->
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Text("${at + 1}.", style = MaterialTheme.typography.bodyMedium)
            Prose(step, link)
        }
    }
}

@Composable
private fun KindBody(request: AgentRequest, link: (String) -> Unit) {
    val texts = LocalTexts.current
    val context = LocalContext.current
    val body = request.body
    when (request.kind) {
        RequestKind.APPROVE_MESSAGE -> {
            Part(texts["work:requests.destination"]) {
                if (body.destinationUrl.isNotEmpty()) {
                    TextButton({ link(body.destinationUrl) }, contentPadding = PaddingValues(0.dp)) { Text(body.destination) }
                } else {
                    Text(body.destination, style = MaterialTheme.typography.bodyMedium)
                }
            }
            Part(texts["work:requests.draft"]) { Boxed { Text(body.draft, style = MaterialTheme.typography.bodyMedium) } }
        }
        RequestKind.TEST -> {
            if (body.url.isNotEmpty()) {
                OutlinedButton({ link(body.url) }, Modifier.heightIn(min = 48.dp), shape = ControlShape) { Text(texts["work:requests.openScreen"]) }
            }
            Part(texts["work:requests.steps"]) { Steps(body.steps, link) }
            Part(texts["work:requests.expected"]) { Prose(body.expected, link) }
        }
        RequestKind.DECIDE -> if (body.question.isNotEmpty()) Prose(body.question, link)
        RequestKind.RUN -> {
            Part(texts["work:requests.where"]) { Prose(body.where, link) }
            if (body.steps.isNotEmpty()) {
                Part(texts["work:requests.steps"]) { Steps(body.steps, link) }
            } else {
                Part(texts["work:requests.command"]) {
                    Boxed { Text(body.command, style = MaterialTheme.typography.bodySmall, fontFamily = FontFamily.Monospace) }
                    TextButton({ copy(context, body.command, texts["work:requests.commandCopied"]) }) { Text(texts["work:requests.copyCommand"]) }
                }
            }
            Part(texts["work:requests.expected"]) { Prose(body.expected, link) }
            if (body.undo.isNotEmpty()) Part(texts["work:requests.undo"]) { Prose(body.undo, link) }
        }
        RequestKind.OBTAIN -> {
            Part(texts["work:requests.what"]) { Prose(body.what, link) }
            Part(texts["work:requests.from"]) { Prose(body.from, link) }
        }
        // A kind of a newer server: its summary is all there is to show.
        RequestKind.UNKNOWN -> Unit
    }
}

private enum class Step { IDLE, EDIT, REJECT, FAILS }

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Answer(repository: CoreRepository, stage: Stage.Ready, request: AgentRequest, answering: CoroutineScope, tell: (String) -> Unit) {
    val texts = LocalTexts.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val owner = stage.session.id
    var step by rememberSaveable(request.code) { mutableStateOf(Step.IDLE) }
    // Kept by the core, not by the screen: leaving with «back» must not lose it.
    var typed by remember(owner, request.code) { mutableStateOf(repository.coreNow().requestTyped(request.code)) }
    var confirming by remember { mutableStateOf<Asked?>(null) }
    fun keep(next: AnswerTyped) {
        typed = next
        repository.coreNow().keepRequestTyped(owner, request.code, next)
    }
    var busy by remember { mutableStateOf(false) }

    fun say(text: String) = Toast.makeText(context, text, Toast.LENGTH_LONG).show()
    fun send(draft: AnswerDraft, version: Long = request.version) {
        busy = true
        // The screen's scope: answering takes the card away before this returns.
        answering.launch {
            runCatching { repository.core().answerRequest(request.code, version, draft) }.onFailure {
                // A window, not a toast: the system cuts a toast at two lines.
                tell(
                    when ((it as? CacException.Server)?.code) {
                        "request-changed" -> texts["errors:request-changed"]
                        // Say how it really ended, not just that it ended.
                        "answered-differently" -> listOfNotNull(
                            texts["errors:answered-differently"],
                            repository.core().requestsView(texts.locale).lines[request.code]?.outcome,
                        ).joinToString("\n")
                        else -> texts[if (inDoubt(it)) "common:last.sentUnknown" else "work:requests.errAnswer"]
                    },
                )
            }
            busy = false
        }
    }
    fun ask(draft: AnswerDraft, label: String) {
        if (confirmsFirst(draft)) confirming = Asked(draft, request.version, label) else send(draft)
    }
    val pick = rememberLauncherForActivityResult(ActivityResultContracts.PickVisualMedia()) { uri ->
        if (uri == null) return@rememberLauncherForActivityResult
        busy = true
        scope.launch {
            runCatching {
                val (name, bytes) = readPicked(context, uri, maxAttachmentBytes().toLong())!!
                repository.core().attachRequestScreenshot(request.task.id, name, bytes)
            }.onSuccess {
                keep(typed.copy(screenshotUrl = it.url, screenshotName = it.fileName))
            }.onFailure { say(texts["work:requests.errScreenshot"]) }
            busy = false
        }
    }

    @Composable
    fun Box(value: String, label: String, lines: Int = 2, onChange: (String) -> Unit) {
        OutlinedTextField(value, onChange, Modifier.fillMaxWidth(), label = { Text(label) }, minLines = lines, shape = ControlShape)
    }

    @Composable
    fun Main(label: String, enabled: Boolean = true, onClick: () -> Unit) {
        Button(onClick, Modifier.heightIn(min = 48.dp), enabled = enabled && !busy, shape = ControlShape) { Text(label) }
    }

    @Composable
    fun Other(label: String, danger: Boolean = false, enabled: Boolean = true, onClick: () -> Unit) {
        val colours = if (danger) ButtonDefaults.outlinedButtonColors(contentColor = MaterialTheme.colorScheme.error) else ButtonDefaults.outlinedButtonColors()
        OutlinedButton(onClick, Modifier.heightIn(min = 48.dp), enabled = enabled && !busy, shape = ControlShape, colors = colours) { Text(label) }
    }

    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        when (request.kind) {
            RequestKind.APPROVE_MESSAGE -> when (step) {
                Step.EDIT -> {
                    LaunchedEffect(request.body.draft) {
                        val box = rebased(EditBox(typed.edited, typed.editedFrom, typed.aside), request.body.draft)
                        keep(typed.copy(edited = box.text, editedFrom = box.from, aside = box.aside))
                    }
                    if (typed.aside.isNotEmpty()) {
                        Text(texts["work:requests.draftChanged"], color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall)
                        Part(texts["work:requests.yourText"]) { Boxed { Text(typed.aside, style = MaterialTheme.typography.bodyMedium) } }
                        TextButton({ keep(typed.copy(edited = typed.aside, aside = "")) }) { Text(texts["work:requests.restoreMine"]) }
                    }
                    Box(typed.edited, texts["work:requests.finalText"], 5) { keep(typed.copy(edited = it)) }
                    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        Main(texts["work:requests.approveThis"], typed.edited.isNotBlank() && typed.editedFrom == request.body.draft) {
                            ask(AnswerDraft.Approve(typed.edited, request.body.draft), texts["work:requests.approve"])
                        }
                        Other(texts["work:requests.cancel"]) { step = Step.IDLE }
                    }
                }
                Step.REJECT -> {
                    Box(typed.note, texts["work:requests.rejectReason"]) { keep(typed.copy(note = it)) }
                    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        Main(texts["work:requests.sendReject"], typed.note.isNotBlank()) { send(AnswerDraft.Reject(typed.note)) }
                        Other(texts["work:requests.cancel"]) { step = Step.IDLE }
                    }
                }
                else -> FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Main(texts["work:requests.approve"]) { ask(AnswerDraft.Approve(null, request.body.draft), texts["work:requests.approve"]) }
                    Other(texts["work:requests.editApprove"]) { step = Step.EDIT }
                    Other(texts["work:requests.reject"], danger = true) { step = Step.REJECT }
                }
            }
            RequestKind.TEST -> {
                Box(typed.note, texts[if (step == Step.FAILS) "work:requests.noteRequired" else "work:requests.noteOptional"]) { keep(typed.copy(note = it)) }
                TextButton({ pick.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageOnly)) }, enabled = !busy) {
                    Text(if (typed.screenshotName.isEmpty()) texts["work:requests.screenshot"] else texts["work:requests.screenshotAttached"].replace("{{name}}", typed.screenshotName))
                }
                FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Main(texts["work:requests.works"]) { ask(AnswerDraft.Works(typed.note, typed.screenshotUrl), texts["work:requests.works"]) }
                    // «It does not work» asks what was seen: the first tap asks for the note.
                    Other(texts["work:requests.fails"], danger = true, enabled = step != Step.FAILS || typed.note.isNotBlank()) {
                        if (typed.note.isBlank()) step = Step.FAILS else send(AnswerDraft.Fails(typed.note, typed.screenshotUrl))
                    }
                }
            }
            RequestKind.DECIDE -> {
                // A tap chooses and the button below sends: an answer cannot be undone.
                for (option in request.body.options) {
                    val colours = MaterialTheme.colorScheme
                    val on = typed.chosen == option.label
                    Column(
                        Modifier.fillMaxWidth().clip(ControlShape).background(if (on) LocalPalette.current.muted else colours.background)
                            .border(if (on) 2.dp else 1.dp, if (on) colours.primary else colours.outline, ControlShape)
                            .selectable(on, enabled = !busy, role = Role.RadioButton) { keep(typed.copy(chosen = option.label)) }.heightIn(min = 48.dp).padding(12.dp),
                        Arrangement.spacedBy(4.dp),
                    ) {
                        Text(option.label, style = MaterialTheme.typography.labelLarge)
                        if (option.recommended) Text(texts["work:requests.recommended"], style = MaterialTheme.typography.labelSmall, color = colours.primary)
                        Text(option.consequence, style = MaterialTheme.typography.bodySmall, color = colours.onSurfaceVariant)
                    }
                }
                Box(typed.note, texts["work:requests.noteOptional"]) { keep(typed.copy(note = it)) }
                typed.chosen.takeIf { label -> request.body.options.any { it.label == label } }?.let { label ->
                    Main(texts["work:requests.answerWith"].replace("{{option}}", label)) { send(AnswerDraft.Choose(label, typed.note)) }
                }
            }
            RequestKind.RUN -> if (request.body.steps.isNotEmpty()) {
                Box(typed.note, texts["work:requests.noteOptional"]) { keep(typed.copy(note = it)) }
                Main(texts["work:requests.done"]) { ask(AnswerDraft.Done(typed.note, ""), texts["work:requests.done"]) }
            } else {
                Box(typed.output, texts["work:requests.output"], 3) { keep(typed.copy(output = it)) }
                Main(texts["work:requests.done"]) { ask(AnswerDraft.Done("", typed.output), texts["work:requests.done"]) }
            }
            RequestKind.OBTAIN -> {
                Box(typed.note, texts["work:requests.noteOptional"]) { keep(typed.copy(note = it)) }
                Main(texts["work:requests.ready"]) { ask(AnswerDraft.Done(typed.note, ""), texts["work:requests.ready"]) }
            }
            RequestKind.UNKNOWN -> Unit
        }
    }

    confirming?.let { asked ->
        // What was read is what gets answered: if it changed underneath, this
        // closes the way and shows the new one.
        val changed = asked.version != request.version
        val approval = asked.draft is AnswerDraft.Approve
        AlertDialog(
            onDismissRequest = { confirming = null },
            title = { Text(texts[if (approval) "work:requests.confirmApprove" else "work:requests.confirmAnswer"]) },
            text = {
                Column(Modifier.verticalScroll(rememberScrollState()), Arrangement.spacedBy(8.dp)) {
                    if (changed) {
                        Text(texts["work:requests.changedWhileConfirming"], color = MaterialTheme.colorScheme.error)
                        Text(request.summary)
                        if (approval) Boxed { Text(request.body.draft) }
                    } else if (approval) {
                        Text(texts["work:requests.confirmApproveBody"].replace("{{destination}}", request.body.destination))
                    } else {
                        Text(texts["work:requests.confirmAnswerBody"].replace("{{answer}}", asked.label))
                    }
                }
            },
            confirmButton = {
                if (!changed) {
                    TextButton({
                        confirming = null
                        send(asked.draft, asked.version)
                    }) { Text(asked.label) }
                }
            },
            dismissButton = { TextButton({ confirming = null }) { Text(texts[if (changed) "work:requests.closeConfirm" else "work:requests.cancel"]) } },
        )
    }
}

/** Why it is asked and what each answer does; folded when it is long. */
@Composable
private fun WhyAsked(request: AgentRequest, link: (String) -> Unit) {
    val texts = LocalTexts.current
    val why = request.context ?: return
    val parts = listOf(
        "why" to why.why,
        "checked" to why.checked,
        "ifYes" to why.ifYes,
        "ifNo" to why.ifNo,
        "whyNotAgent" to why.whyNotAgent,
    ).filter { it.second.isNotBlank() }
    if (parts.isEmpty() && why.links.isEmpty()) return
    val long = parts.sumOf { it.second.length } > 400
    var open by rememberSaveable(request.code) { mutableStateOf(!long) }
    Row(
        Modifier.fillMaxWidth().clickable(role = Role.Button) { open = !open }.heightIn(min = 48.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(painterResource(if (open) R.drawable.ic_doc_chevron_down else R.drawable.ic_doc_chevron), null, Modifier.size(16.dp), MaterialTheme.colorScheme.primary)
        Text(texts["work:requests.context.title"], Modifier.padding(start = 6.dp), style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.primary)
    }
    if (!open) return
    for ((name, said) in parts) Part(texts["work:requests.context.$name"]) { Prose(said, link) }
    if (why.links.isNotEmpty()) {
        Part(texts["work:requests.context.links"]) {
            for (href in why.links) TextButton({ link(href) }, Modifier.heightIn(min = 48.dp)) { Text(href) }
        }
    }
}

@Composable
private fun Outcome(request: AgentRequest, line: RequestLine?, link: (String) -> Unit) {
    val texts = LocalTexts.current
    val answer = request.answer
    Boxed {
        Text(line?.outcome.orEmpty(), style = MaterialTheme.typography.labelLarge)
        if (request.kind != RequestKind.TEST && !answer?.note.isNullOrEmpty()) Text(answer!!.note, style = MaterialTheme.typography.bodyMedium)
        if (!answer?.output.isNullOrEmpty()) Text(answer!!.output, style = MaterialTheme.typography.bodySmall, fontFamily = FontFamily.Monospace)
        if (answer?.edited == true && answer.finalText.isNotEmpty()) Text(answer.finalText, style = MaterialTheme.typography.bodySmall)
        request.answeredBy?.let { by ->
            val said = texts["work:requests.outcome.by"].replace("{{name}}", by.name).replace("{{when}}", line?.answeredAt?.let(::ago).orEmpty())
            val via = if (request.answeredVia == "session") " · ${texts["work:requests.outcome.viaSession"]}" else ""
            Text(said + via, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        if (request.publishedUrl.isNotEmpty()) TextButton({ link(request.publishedUrl) }) { Text(texts["work:requests.outcome.published"]) }
    }
}

/** How long ago, the way this phone says it. */
private fun ago(millis: Long): String = DateUtils.getRelativeTimeSpanString(millis, System.currentTimeMillis(), DateUtils.MINUTE_IN_MILLIS, DateUtils.FORMAT_ABBREV_RELATIVE).toString()

private fun copy(context: Context, text: String, said: String) {
    (context.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager).setPrimaryClip(ClipData.newPlainText(null, text))
    Toast.makeText(context, said, Toast.LENGTH_SHORT).show()
}
