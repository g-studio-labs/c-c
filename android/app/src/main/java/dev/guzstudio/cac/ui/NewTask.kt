package dev.guzstudio.cac.ui

import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.unit.dp
import dev.guzstudio.cac.R
import dev.guzstudio.cac.repository
import dev.guzstudio.cac.core.CacException
import dev.guzstudio.cac.core.errorPhrase
import java.time.LocalDate
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle
import kotlinx.coroutines.launch
import uniffi.cac_core.Choice
import uniffi.cac_core.Destinations
import uniffi.cac_core.TaskDraft

private enum class Asking { LIST, PRIORITY, DUE, ASSIGNEE, DISCARD }

/**
 * A new task over the whole screen: a title and a list, and the rest only if
 * wanted. [title] and [description] come filled when it is born from something
 * already written. [onCreated] gets the id of what was made.
 */
@Composable
internal fun NewTaskScreen(title: String = "", description: String = "", onClose: () -> Unit, onCreated: (String) -> Unit) {
    val texts = LocalTexts.current
    val repository = LocalContext.current.repository
    val scope = rememberCoroutineScope()
    var named by rememberSaveable { mutableStateOf(title) }
    var about by rememberSaveable { mutableStateOf(description) }
    var list by rememberSaveable { mutableStateOf("") }
    var priority by rememberSaveable { mutableStateOf("normal") }
    var due by rememberSaveable { mutableStateOf<String?>(null) }
    var assignee by rememberSaveable { mutableStateOf<String?>(null) }
    var internal by rememberSaveable { mutableStateOf(false) }
    var asking by rememberSaveable { mutableStateOf<Asking?>(null) }
    var problem by rememberSaveable { mutableStateOf<String?>(null) }
    var creating by remember { mutableStateOf(false) }
    val focus = remember { FocusRequester() }

    // The tree can still be on its way.
    val tick = repository.ticks()
    val destinations by produceState<Destinations?>(null, tick) { value = repository.core().taskDestinations() }
    val people by produceState(emptyList<Choice>()) { value = repository.core().peopleToAssign() }
    // The list shown is the list kept: a tree that arrives reordered must not
    // move the task, and who sees it, under the person's thumb.
    LaunchedEffect(destinations) {
        if (list.isEmpty()) list = destinations?.options?.firstOrNull()?.listId.orEmpty()
    }
    val destination = destinations?.let { it.options.firstOrNull { option -> option.listId == list } ?: it.options.firstOrNull() }
    val ready = named.isNotBlank() && destination != null && !creating

    fun leave() {
        if (named != title || about != description) asking = Asking.DISCARD else onClose()
    }

    fun create() {
        val at = destination ?: return
        if (!ready) return
        creating = true
        problem = null
        val draft = TaskDraft(
            listId = at.listId, title = named, description = about, priority = priority, dueDay = due,
            assigneeId = assignee, `internal` = at.client && internal, statusId = null,
        )
        scope.launch {
            try {
                onCreated(repository.core().createTask(draft))
            } catch (error: CacException) {
                problem = errorPhrase(texts.locale, error, "work:board.errCreate")
                creating = false
            }
        }
    }

    FullScreen(
        heading = texts["work:myWork.newTask"],
        action = texts["work:task.create"],
        enabled = ready,
        busy = creating,
        onCancel = ::leave,
        onAction = ::create,
    ) {
        problem?.let {
            Text(it, Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp), MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodyMedium)
        }
        Column(Modifier.verticalScroll(rememberScrollState())) {
            OutlinedTextField(
                named,
                { named = it.replace('\n', ' ') },
                Modifier.fillMaxWidth().padding(16.dp).focusRequester(focus).testTag("new-title"),
                placeholder = { Text(texts["work:board.whatNeedsDoing"]) },
                textStyle = MaterialTheme.typography.titleMedium,
                keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Sentences),
            )
            LaunchedEffect(Unit) { focus.requestFocus() }
            val fixed = destinations?.fixed == true
            Property(R.drawable.ic_folder, texts["work:board.whereItGoes"], if (fixed) null else ({ asking = Asking.LIST })) {
                Value(destination?.label ?: "…")
            }
            // What the client will see is asked next to the list that makes it so,
            // with both answers on screen: nothing to discover before creating.
            if (destination?.client == true) ClientVisibility(internal) { internal = it }
            Property(R.drawable.ic_flag, texts["work:board.priority"], { asking = Asking.PRIORITY }) { Value(texts["work:taskPriority.$priority"]) }
            Property(R.drawable.ic_calendar, texts["work:board.dueDate"], { asking = Asking.DUE }) {
                Value(due?.let { LocalDate.parse(it).format(DateTimeFormatter.ofLocalizedDate(FormatStyle.MEDIUM)) } ?: "—")
            }
            Property(R.drawable.ic_users, texts["work:board.assignee"], { asking = Asking.ASSIGNEE }) {
                Value(people.firstOrNull { it.id == assignee }?.name ?: texts["work:board.nobodyYet"])
            }
            HorizontalDivider()
            OutlinedTextField(
                about,
                { about = it },
                Modifier.fillMaxWidth().padding(16.dp).testTag("new-description"),
                placeholder = { Text(texts["work:task.description"]) },
                textStyle = MaterialTheme.typography.bodyLarge,
                minLines = 4,
            )
        }
    }

    fun close() {
        asking = null
    }
    when (asking) {
        null -> {}
        Asking.LIST -> Sheet(::close) {
            Column(Modifier.verticalScroll(rememberScrollState()).padding(bottom = 24.dp)) {
                Heading(texts["work:board.whereItGoes"])
                for (option in destinations?.options.orEmpty()) Pick(option.label, option.listId == destination?.listId) { list = option.listId; close() }
            }
        }
        Asking.PRIORITY -> Sheet(::close) {
            Column(Modifier.verticalScroll(rememberScrollState()).padding(bottom = 24.dp)) {
                Heading(texts["work:board.priority"])
                for (option in Priorities) Pick(texts["work:taskPriority.$option"], option == priority) { priority = option; close() }
            }
        }
        Asking.ASSIGNEE -> Sheet(::close) {
            Column(Modifier.verticalScroll(rememberScrollState()).padding(bottom = 24.dp)) {
                Heading(texts["work:board.assignee"])
                Pick(texts["work:board.nobodyYet"], assignee == null) { assignee = null; close() }
                for (person in people) Pick(person.name, person.id == assignee) { assignee = person.id; close() }
            }
        }
        Asking.DUE -> DueDialog(due, ::close) { due = it; close() }
        Asking.DISCARD -> AlertDialog(
            onDismissRequest = ::close,
            title = { Text(texts["work:docs.discardTitle"]) },
            text = { Text(texts["work:docs.discardWhy"]) },
            confirmButton = { TextButton(onClose) { Text(texts["work:docs.discard"]) } },
            dismissButton = { TextButton(::close) { Text(texts["work:docs.keepEditing"]) } },
        )
    }
}

@Composable
private fun Value(text: String) = Text(text, style = MaterialTheme.typography.bodyMedium)

@Composable
private fun ClientVisibility(internal: Boolean, choose: (Boolean) -> Unit) {
    val texts = LocalTexts.current
    Column(
        Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 8.dp)
            .border(1.dp, MaterialTheme.colorScheme.primary, ControlShape).padding(vertical = 8.dp),
    ) {
        Text(texts["work:board.clientSeesTitle"], Modifier.padding(horizontal = 16.dp, vertical = 4.dp), style = MaterialTheme.typography.titleSmall)
        Pick(texts["work:board.clientSeesIt"], !internal) { choose(false) }
        Pick(texts["work:board.internalOnly"], internal) { choose(true) }
        Text(
            texts["work:board.clientSeesBody"],
            Modifier.padding(horizontal = 16.dp, vertical = 4.dp),
            MaterialTheme.colorScheme.onSurfaceVariant,
            style = MaterialTheme.typography.bodySmall,
        )
    }
}
