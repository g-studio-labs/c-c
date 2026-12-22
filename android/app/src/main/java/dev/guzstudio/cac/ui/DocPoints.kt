package dev.guzstudio.cac.ui

import androidx.compose.foundation.border
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.runtime.remember
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.material3.OutlinedTextField
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Button
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.unit.dp
import dev.guzstudio.cac.core.CacCore
import dev.guzstudio.cac.core.DocPointCard
import dev.guzstudio.cac.core.DocPointMark
import dev.guzstudio.cac.core.DocPointMessageRow
import dev.guzstudio.cac.core.DocPointsView
import dev.guzstudio.cac.data.CoreRepository
import kotlinx.coroutines.launch

/** What can be written under a point; `NONE` shows the buttons. */
private enum class Writing { NONE, REPLY, APPLY, DISCARD }

/**
 * The points the open page asks to be answered, below its text. A page without
 * any adds nothing. `changed` reads them again after something was sent.
 */
internal fun LazyListScope.docPoints(repository: CoreRepository, page: String, view: DocPointsView?, texts: Texts, changed: () -> Unit) {
    if (view == null) return
    val empty = view.points.isEmpty() && view.general.isEmpty()
    if (empty && view.problem == null) return
    // The keys carry the page: point ids repeat from one page to another, and what is
    // half written is saved under the key. Without it, a reply shows up on another page.
    item(key = "points-title") {
        Column(Modifier.padding(start = 16.dp, end = 16.dp, top = 24.dp, bottom = 8.dp)) {
            HorizontalDivider()
            Text(texts["work:docPoints.title"], Modifier.padding(top = 16.dp).semantics { heading() }, style = MaterialTheme.typography.titleSmall)
            view.unapplied?.let { Text(it, style = MaterialTheme.typography.bodySmall, color = LocalPalette.current.warning) }
            view.problem?.let { Text(it, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.error) }
            view.problem?.let { TextButton(changed, Modifier.heightIn(min = 48.dp)) { Text(texts["nav:updater.retry"]) } }
        }
    }
    items(view.points.size, key = { "point-$page-${view.points[it].id}" }) { at -> PointCard(repository, view.points[at], changed) }
    if (!empty) item(key = "points-general-$page") { General(repository, view.general, changed) }
}

@Composable
private fun PointCard(repository: CoreRepository, point: DocPointCard, changed: () -> Unit) {
    val texts = LocalTexts.current
    val quiet = MaterialTheme.colorScheme.onSurfaceVariant
    val small = MaterialTheme.typography.bodySmall
    Column(
        Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 5.dp).border(1.dp, MaterialTheme.colorScheme.outlineVariant, CardShape).padding(14.dp),
        Arrangement.spacedBy(8.dp),
    ) {
        @OptIn(ExperimentalLayoutApi::class)
        FlowRow(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            Text(point.state, style = small, fontWeight = FontWeight.Medium, color = if (point.pending) LocalPalette.current.warning else quiet)
            if (point.retired) Text(texts["work:docPoints.retired"], style = small, color = quiet)
        }
        // Text and nothing else, here and in the thread: an outsider may have written it.
        Text(point.text, style = MaterialTheme.typography.bodyMedium, fontWeight = FontWeight.Medium)
        if (point.consensus.isNotEmpty()) Text(point.consensus, style = small)
        for (detail in point.details) Text(detail, style = small, color = quiet)
        for (message in point.messages) Message(repository, message)
        Actions(repository, point.id, if (point.retired) emptyList() else if (point.open) listOf(Writing.REPLY, Writing.APPLY, Writing.DISCARD) else listOf(Writing.REPLY), !point.open && !point.retired, changed)
    }
}

@Composable
private fun General(repository: CoreRepository, messages: List<DocPointMessageRow>, changed: () -> Unit) {
    val texts = LocalTexts.current
    Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp), Arrangement.spacedBy(8.dp)) {
        Text(texts["work:docPoints.general"], Modifier.semantics { heading() }, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
        if (messages.isEmpty()) Text(texts["work:docPoints.generalNone"], style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        for (message in messages) Message(repository, message)
        Actions(repository, "", listOf(Writing.REPLY), false, changed)
    }
}

@Composable
private fun Message(repository: CoreRepository, message: DocPointMessageRow) {
    val quiet = MaterialTheme.colorScheme.onSurfaceVariant
    val small = MaterialTheme.typography.bodySmall
    val status = message.statusLine
    if (status != null) {
        Text(status, style = small, color = quiet)
        return
    }
    Column(Modifier.fillMaxWidth().border(1.dp, MaterialTheme.colorScheme.outlineVariant, ControlShape).padding(10.dp), Arrangement.spacedBy(3.dp)) {
        @OptIn(ExperimentalLayoutApi::class)
        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Text(message.name, style = small, fontWeight = FontWeight.Medium)
            Text(message.`when`, style = small, color = quiet)
            for (note in message.notes) Text(note, style = small, color = quiet)
        }
        for (line in message.lines) Text(line, style = MaterialTheme.typography.bodyMedium)
        Files(repository, message)
    }
}

@Composable
private fun Files(repository: CoreRepository, message: DocPointMessageRow) {
    val texts = LocalTexts.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var failed by remember { mutableStateOf(false) }
    message.files.forEachIndexed { index, file ->
        TextButton({
            scope.launch {
                failed = !openDownloaded(context, "${message.id}-$index", file.name) { repository.core().docPointFile(message.id, index.toUInt()) }
            }
        }, Modifier.heightIn(min = 48.dp)) { Text(file.label) }
    }
    if (failed) Text(texts["work:docPoints.attachmentFailed"], style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
}

/** The buttons under a point, and the one box that opens from them. A refusal keeps what was written. */
@Composable
private fun Actions(repository: CoreRepository, pointId: String, offered: List<Writing>, reopens: Boolean, changed: () -> Unit) {
    val texts = LocalTexts.current
    val scope = rememberCoroutineScope()
    var writing by rememberSaveable { mutableStateOf(Writing.NONE) }
    var written by rememberSaveable { mutableStateOf("") }
    var problem by rememberSaveable { mutableStateOf<String?>(null) }
    var busy by rememberSaveable { mutableStateOf(false) }

    fun send(what: suspend CacCore.() -> String?) {
        busy = true
        scope.launch {
            try {
                problem = repository.core().what()
                if (problem == null) {
                    writing = Writing.NONE
                    written = ""
                    changed()
                }
            } finally {
                busy = false
            }
        }
    }

    fun label(kind: Writing) = texts[when (kind) {
        Writing.APPLY -> "work:docPoints.apply"
        Writing.DISCARD -> "work:docPoints.discard"
        else -> "work:docPoints.reply"
    }]

    problem?.let { Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error) }
    val locale = texts.locale
    if (writing == Writing.NONE) {
        @OptIn(ExperimentalLayoutApi::class)
        FlowRow {
            for (kind in offered) TextButton({ writing = kind }, Modifier.heightIn(min = 48.dp)) { Text(label(kind)) }
            if (reopens) TextButton({ send { markDocPoint(pointId, DocPointMark.Reopened, locale) } }, Modifier.heightIn(min = 48.dp), enabled = !busy) { Text(texts["work:docPoints.reopen"]) }
        }
        return
    }
    // The box opens ready to type: tapping "Reply" already said what comes next.
    val focus = remember { FocusRequester() }
    LaunchedEffect(writing) { focus.requestFocus() }
    val hint = texts[when (writing) {
        Writing.APPLY -> "work:docPoints.shaPlaceholder"
        Writing.DISCARD -> "work:docPoints.notePlaceholder"
        else -> "work:docPoints.replyPlaceholder"
    }]
    // Not the shared one-line field: a reply is a few lines and its hint does not fit in one.
    OutlinedTextField(
        written,
        { written = it },
        Modifier.fillMaxWidth().focusRequester(focus).semantics { contentDescription = hint },
        placeholder = { Text(hint) },
        singleLine = writing == Writing.APPLY,
        minLines = if (writing == Writing.APPLY) 1 else 2,
        shape = ControlShape,
        keyboardOptions = KeyboardOptions(capitalization = if (writing == Writing.APPLY) KeyboardCapitalization.None else KeyboardCapitalization.Sentences),
    )
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        val ready = !busy && (writing != Writing.REPLY || written.isNotBlank())
        Button(
            {
                val text = written
                when (writing) {
                    Writing.APPLY -> send { markDocPoint(pointId, DocPointMark.Applied(text), locale) }
                    Writing.DISCARD -> send { markDocPoint(pointId, DocPointMark.Discarded(text), locale) }
                    else -> send { replyDocPoint(pointId, text, locale) }
                }
            },
            Modifier.heightIn(min = 48.dp),
            enabled = ready,
            shape = ControlShape,
        ) { Text(if (busy) texts["work:docPoints.sending"] else if (writing == Writing.REPLY) texts["work:docPoints.send"] else label(writing)) }
        TextButton(
            {
                writing = Writing.NONE
                problem = null
            },
            Modifier.heightIn(min = 48.dp),
        ) { Text(texts["common:action.cancel"]) }
    }
}
