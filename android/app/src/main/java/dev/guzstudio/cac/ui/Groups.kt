package dev.guzstudio.cac.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Checkbox
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.guzstudio.cac.R
import dev.guzstudio.cac.core.CacException
import dev.guzstudio.cac.core.errorPhrase
import dev.guzstudio.cac.core.groupNameLimit
import dev.guzstudio.cac.data.CoreRepository
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.cac_core.Conversation
import uniffi.cac_core.GroupMemberRow
import uniffi.cac_core.GroupSheet
import uniffi.cac_core.Person
import uniffi.cac_core.Question

/** `GROUP_PEOPLE_MAX` of the core, which the façade does not export. */
internal const val GROUP_PEOPLE_MAX = 100

/**
 * Whether the server could take this group, so that it is worth asking who will
 * see it. Otherwise the core is called right away and answers with the phrase.
 */
internal fun groupIsAskable(name: String, people: Int, nameLimit: Int): Boolean {
    val trimmed = name.trim()
    return trimmed.isNotEmpty() && trimmed.codePointCount(0, trimmed.length) <= nameLimit && people in 1..GROUP_PEOPLE_MAX
}

/** The server's ways of saying that one is not in that group. */
internal fun saysNotInGroup(error: CacException) = error is CacException.Server && (error.status.toInt() == 404 || error.code == "not-in-group")

private fun Person.shown() = name?.takeIf(String::isNotBlank) ?: username

@Composable
private fun Problem(text: String) {
    Text(text, Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 6.dp), MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodyMedium)
}

/** The people who can be ticked, and what to say when there is nobody. */
private fun LazyListScope.choices(people: List<Person>, picked: Map<String, String>, enabled: Boolean, onPick: (Person, Boolean) -> Unit) {
    items(people, key = { it.id }) { person ->
        val on = person.id in picked
        Row(
            Modifier.fillMaxWidth().toggleable(on, enabled = enabled, role = Role.Checkbox) { onPick(person, it) }.heightIn(min = 52.dp).padding(horizontal = 18.dp, vertical = 8.dp),
            Arrangement.spacedBy(12.dp),
            Alignment.CenterVertically,
        ) {
            Column(Modifier.weight(1f)) {
                Text(person.shown(), style = MaterialTheme.typography.bodyMedium)
                Text("@${person.username}", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
            Checkbox(on, onCheckedChange = null, enabled = enabled)
        }
    }
}

@Composable
private fun Chosen(picked: Map<String, String>) {
    if (picked.isEmpty()) return
    Text(
        LocalTexts.current.resource(R.string.group_chosen).format(picked.values.joinToString()),
        Modifier.padding(horizontal = 16.dp, vertical = 4.dp),
        style = MaterialTheme.typography.bodySmall,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
    )
}

/** A question whose text scrolls: with large text a list of names does not fit. */
@Composable
private fun Confirm(title: String, confirm: String, cancel: String, onDismiss: () -> Unit, onConfirm: () -> Unit, busy: Boolean = false, content: @Composable ColumnScope.() -> Unit) {
    AlertDialog(
        onDismiss,
        confirmButton = { TextButton(onConfirm, Modifier.heightIn(min = 48.dp), enabled = !busy) { Text(confirm) } },
        dismissButton = { TextButton(onDismiss, Modifier.heightIn(min = 48.dp)) { Text(cancel) } },
        title = { Text(title, style = MaterialTheme.typography.titleMedium) },
        text = { Column(Modifier.verticalScroll(rememberScrollState()), Arrangement.spacedBy(8.dp), content = content) },
        shape = CardShape,
        containerColor = MaterialTheme.colorScheme.surfaceContainer,
    )
}

/** «New group»: a name, who, and who will see it before it exists. */
@Composable
internal fun NewGroupSheet(repository: CoreRepository, onDismiss: () -> Unit, onOpen: (Conversation) -> Unit) {
    val texts = LocalTexts.current
    val scope = rememberCoroutineScope()
    val changes by repository.changes.collectAsStateWithLifecycle()
    var name by rememberSaveable { mutableStateOf("") }
    var query by remember { mutableStateOf("") }
    var picked by rememberSaveable { mutableStateOf(emptyMap<String, String>()) }
    var problem by remember { mutableStateOf<String?>(null) }
    var asking by remember { mutableStateOf(false) }
    var creating by remember { mutableStateOf(false) }
    var attempt by remember { mutableIntStateOf(0) }
    var loaded by remember { mutableStateOf(false) }
    LaunchedEffect(attempt) {
        loaded = false
        repository.core().loadPeople()
        loaded = true
    }
    val people = remember(query, changes, loaded) { repository.coreNow().people(query) }

    fun create() {
        problem = null
        creating = true
        scope.launch {
            try {
                onOpen(repository.core().createGroup(name, picked.keys.toList()))
            } catch (error: CacException) {
                problem = errorPhrase(texts.locale, error, "chat:groupActionFailed")
            } finally {
                creating = false
            }
        }
    }

    Sheet(onDismiss) {
        Column(Modifier.fillMaxHeight(0.9f)) {
            LazyColumn(Modifier.weight(1f).testTag("new-group")) {
                item(key = "title") { SheetTitle(texts["chat:groupNew"]) }
                item(key = "name") { Column(Modifier.padding(horizontal = 16.dp, vertical = 4.dp)) { Field(name, { name = it; problem = null }, Modifier.testTag("group-name"), placeholder = texts["chat:groupName"]) } }
                item(key = "search") { Column(Modifier.padding(horizontal = 16.dp, vertical = 4.dp)) { Field(query, { query = it }, Modifier.testTag("people-search"), placeholder = texts["nav:comms.filter"], icon = R.drawable.ic_search) } }
                item(key = "chosen") { Chosen(picked) }
                choices(people, picked, !creating) { person, on -> problem = null; picked = if (on) picked + (person.id to person.shown()) else picked - person.id }
                when {
                    !loaded -> skeleton(texts)
                    people.isNotEmpty() -> Unit
                    query.isNotBlank() -> message(texts["work:board.filter.noMatch"])
                    else -> message(texts["common:misc.nobodyElse"], texts["chat:retry"]) { attempt++ }
                }
            }
            problem?.let { Problem(it) }
            PrimaryButton(texts["chat:groupCreate"], Modifier.padding(horizontal = 16.dp, vertical = 8.dp), enabled = !creating) {
                // What is missing is said by the core, which asks the server nothing.
                if (groupIsAskable(name, picked.size, groupNameLimit().toInt())) asking = true else create()
            }
        }
    }

    if (asking) {
        Confirm(
            texts.resource(R.string.group_confirm_title).format(name.trim()),
            confirm = texts["chat:groupCreate"],
            cancel = texts["chat:cancel"],
            onDismiss = { asking = false },
            onConfirm = {
                asking = false
                create()
            },
        ) {
            Text(texts.resource(R.string.group_confirm_who).format(picked.values.joinToString()), style = MaterialTheme.typography.bodyMedium)
            Text(texts.resource(R.string.group_confirm_later), style = MaterialTheme.typography.bodyMedium)
        }
    }
}

@Composable
private fun Action(icon: Int, label: String, danger: Boolean = false, enabled: Boolean, onClick: () -> Unit) {
    val tone = if (danger) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurface
    Row(
        Modifier.fillMaxWidth().clickable(enabled = enabled, role = Role.Button, onClick = onClick).heightIn(min = 52.dp).padding(horizontal = 18.dp, vertical = 8.dp),
        Arrangement.spacedBy(12.dp),
        Alignment.CenterVertically,
    ) {
        Icon(painterResource(icon), null, Modifier.size(20.dp), tone)
        Text(label, style = MaterialTheme.typography.bodyMedium, color = tone)
    }
}

@Composable
private fun Member(member: GroupMemberRow, enabled: Boolean, onRemove: () -> Unit) {
    val texts = LocalTexts.current
    val quiet = MaterialTheme.colorScheme.onSurfaceVariant
    Row(Modifier.fillMaxWidth().heightIn(min = 52.dp).padding(start = 18.dp, end = 8.dp, top = 6.dp, bottom = 6.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
        Column(Modifier.weight(1f).semantics(mergeDescendants = true) {}) {
            Text(member.name, style = MaterialTheme.typography.bodyMedium)
            Text("@${member.username}", style = MaterialTheme.typography.bodySmall, color = quiet)
            if (member.owner) Text(texts["chat:groupOwner"], style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.primary)
        }
        if (member.canRemove) {
            val said = "${texts["chat:groupRemove"]}: ${member.name}"
            TextButton(onRemove, Modifier.heightIn(min = 48.dp).semantics { contentDescription = said }, enabled = enabled) {
                Text(texts["chat:groupRemove"], color = MaterialTheme.colorScheme.error)
            }
        }
    }
}

/**
 * Who is in a group and what can be done with it. [onLeave] runs on the
 * process, so that it ends although this sheet goes away with the group.
 */
@Composable
internal fun GroupPeopleSheet(repository: CoreRepository, conversationId: String, onLeave: () -> Unit, problemLeaving: String?, onDismiss: () -> Unit) {
    val texts = LocalTexts.current
    val scope = rememberCoroutineScope()
    val changes by repository.changes.collectAsStateWithLifecycle()
    var sheet by remember { mutableStateOf<GroupSheet?>(null) }
    var problem by remember { mutableStateOf<String?>(null) }
    var busy by remember { mutableStateOf(false) }
    var attempt by remember { mutableIntStateOf(0) }
    var adding by remember { mutableStateOf(false) }
    var renaming by remember { mutableStateOf(false) }
    var question by remember { mutableStateOf<Pair<Question, () -> Unit>?>(null) }

    LaunchedEffect(attempt) {
        problem = null
        try {
            repository.core().loadGroup(conversationId)
        } catch (error: CacException) {
            problem = errorPhrase(texts.locale, error, "chat:groupPeopleFailed")
        }
    }
    LaunchedEffect(changes, attempt, busy, texts) {
        sheet = withContext(Dispatchers.Default) { repository.core().groupSheet(conversationId, texts.locale) }
    }

    fun change(done: () -> Unit = {}, work: suspend (dev.guzstudio.cac.core.CacCore) -> Unit) {
        problem = null
        busy = true
        scope.launch {
            try {
                work(repository.core())
                done()
            } catch (error: CacException) {
                problem = errorPhrase(texts.locale, error, "chat:groupActionFailed")
            } finally {
                busy = false
            }
        }
    }

    Sheet(onDismiss) {
        Column(Modifier.fillMaxHeight(0.9f)) {
            val now = sheet
            if (adding) {
                AddPeople(repository, conversationId, busy, problem, onBack = { adding = false; problem = null }) { ids ->
                    change(done = { adding = false }) { it.addToGroup(conversationId, ids) }
                }
            } else {
                LazyColumn(Modifier.weight(1f).testTag("group-sheet")) {
                    item(key = "title") {
                        Column(Modifier.padding(horizontal = 16.dp, vertical = 6.dp)) {
                            Text(now?.name.orEmpty(), Modifier.semantics { heading() }, style = MaterialTheme.typography.titleMedium)
                            now?.let { Text(it.countLabel, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant) }
                        }
                    }
                    // Above the people: at the bottom it would be out of sight.
                    (problemLeaving ?: problem)?.let { item(key = "problem") { Problem(it) } }
                    if (now == null) {
                        if (problem == null) skeleton(texts) else message(texts["chat:groupPeopleFailed"], texts["chat:retry"]) { attempt++ }
                    } else {
                        items(now.members, key = { it.userId }) { member ->
                            Member(member, !busy) {
                                question = repository.coreNow().removeFromGroupQuestion(conversationId, member.userId, texts.locale) to
                                    { change { it.removeFromGroup(conversationId, member.userId) } }
                            }
                        }
                        item(key = "add") { Action(R.drawable.ic_user_plus, texts["chat:groupAddPeople"], enabled = !busy) { problem = null; adding = true } }
                        item(key = "rename") { Action(R.drawable.ic_pencil, texts["chat:groupRename"], enabled = !busy) { problem = null; renaming = true } }
                        item(key = "leave") {
                            Action(R.drawable.ic_log_out, texts["chat:groupLeave"], danger = true, enabled = !busy) {
                                question = repository.coreNow().leaveGroupQuestion(conversationId, texts.locale) to onLeave
                            }
                        }
                    }
                }
            }
        }
    }

    question?.let { (asked, yes) ->
        AskDialog(asked) { confirmed ->
            question = null
            if (confirmed) yes()
        }
    }
    if (renaming) {
        var name by remember { mutableStateOf(sheet?.name.orEmpty()) }
        Confirm(
            texts["chat:groupRename"],
            confirm = texts["common:misc.save"],
            cancel = texts["chat:cancel"],
            onDismiss = { renaming = false; problem = null },
            onConfirm = { change(done = { renaming = false }) { it.renameGroup(conversationId, name) } },
            busy = busy,
        ) {
            Field(name, { name = it }, Modifier.testTag("group-rename"), placeholder = texts["chat:groupName"])
            problem?.let { Text(it, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodyMedium) }
        }
    }
}

@Composable
private fun ColumnScope.AddPeople(
    repository: CoreRepository,
    conversationId: String,
    busy: Boolean,
    problem: String?,
    onBack: () -> Unit,
    onAdd: (List<String>) -> Unit,
) {
    val texts = LocalTexts.current
    val changes by repository.changes.collectAsStateWithLifecycle()
    var query by remember { mutableStateOf("") }
    var picked by remember { mutableStateOf(emptyMap<String, String>()) }
    var attempt by remember { mutableIntStateOf(0) }
    var loaded by remember { mutableStateOf(false) }
    LaunchedEffect(attempt) {
        loaded = false
        repository.core().loadPeople()
        loaded = true
    }
    val people = remember(query, changes, loaded) { repository.coreNow().groupCandidates(conversationId, query) }

    LazyColumn(Modifier.weight(1f).testTag("group-add")) {
        item(key = "title") {
            Row(verticalAlignment = Alignment.CenterVertically) {
                IconButton48(R.drawable.ic_back, texts.resource(R.string.back), Modifier.padding(start = 4.dp), onClick = onBack)
                SheetTitle(texts["chat:groupAddPeople"])
            }
        }
        item(key = "search") { Column(Modifier.padding(horizontal = 16.dp, vertical = 4.dp)) { Field(query, { query = it }, Modifier.testTag("people-search"), placeholder = texts["nav:comms.filter"], icon = R.drawable.ic_search) } }
        item(key = "chosen") { Chosen(picked) }
        choices(people, picked, !busy) { person, on -> picked = if (on) picked + (person.id to person.shown()) else picked - person.id }
        when {
            !loaded -> skeleton(texts)
            people.isNotEmpty() -> Unit
            query.isNotBlank() -> message(texts["work:board.filter.noMatch"])
            else -> message(texts["common:misc.everyoneHere"], texts["chat:retry"]) { attempt++ }
        }
    }
    problem?.let { Problem(it) }
    // With nobody ticked the core says what is missing.
    PrimaryButton(texts["chat:groupAddPeople"], Modifier.padding(horizontal = 16.dp, vertical = 8.dp), enabled = !busy) { onAdd(picked.keys.toList()) }
}
