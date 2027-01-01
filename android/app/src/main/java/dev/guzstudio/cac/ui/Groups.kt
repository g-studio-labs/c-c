package dev.guzstudio.cac.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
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
import androidx.compose.material3.Button
import androidx.compose.material3.Checkbox
import androidx.compose.material3.Icon
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.guzstudio.cac.R
import dev.guzstudio.cac.core.CacCore
import dev.guzstudio.cac.core.CacException
import dev.guzstudio.cac.core.errorPhrase
import dev.guzstudio.cac.core.groupNameLimit
import dev.guzstudio.cac.data.CoreRepository
import dev.guzstudio.cac.data.GroupChange
import dev.guzstudio.cac.data.GroupTask
import dev.guzstudio.cac.data.UnsaidGroup
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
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

/**
 * The server's ways of saying that one is not in that group. Not any 404: a
 * server from before the groups, or a proxy, answers one without a code.
 */
internal fun saysNotInGroup(error: CacException) =
    error is CacException.Server && (error.code == "not-in-group" || (error.status.toInt() == 404 && error.code == "not-found"))

/** What became of a conversation that is not in the list. */
internal enum class Missing { CLOSED, THERE, ELSEWHERE, UNREACHED }

/** By how asking who is in it failed, or `null` if it did not. */
internal fun missing(error: CacException?) = when {
    error == null -> Missing.THERE
    saysNotInGroup(error) -> Missing.CLOSED
    // `not-a-group`, or a server that does not know them.
    error is CacException.Server && error.status.toInt() in 400..499 -> Missing.ELSEWHERE
    else -> Missing.UNREACHED
}

internal suspend fun askForMissing(core: CacCore, conversationId: String): Missing = missing(
    try {
        core.loadGroup(conversationId)
        null
    } catch (error: CacException) {
        error
    },
)

/** The conversation of a notice's link, if it is a direct one. */
internal fun directOf(link: String): String? = Regex("/dm\\?(?:[^#]*&)?c=([\\w-]+)(?:[&#].*)?").matchEntire(link)?.groupValues?.get(1)

/** What was being done when it failed: away from its button, the reason alone does not say it. */
internal fun changeKey(change: GroupChange) = when (change) {
    GroupChange.ADD -> "chat:groupAddPeople"
    GroupChange.REMOVE -> "chat:groupRemove"
    GroupChange.RENAME -> "chat:groupRename"
    GroupChange.LEAVE -> "chat:groupLeave"
}

/** Where the list of people says what failed: above them, or [instead] of them. */
internal data class PeopleProblems(val above: String?, val instead: String?)

/** Each failure once. With [renaming], the question of the new name says the one of the change. */
internal fun peopleProblems(loading: String?, change: String?, hasPeople: Boolean, renaming: Boolean) = PeopleProblems(
    above = change?.takeUnless { renaming } ?: loading?.takeIf { hasPeople },
    instead = loading?.takeUnless { hasPeople },
)

internal fun changeProblem(texts: Texts, task: GroupTask?): String? = task?.error?.let {
    "${listOfNotNull(texts[changeKey(task.change)], task.who).joinToString(": ")}. ${errorPhrase(texts.locale, it, "chat:groupActionFailed")}"
}

/** TalkBack says it when it appears. */
internal fun Modifier.announced() = semantics { liveRegion = LiveRegionMode.Polite }

/** What failed in a group after its sheet or its conversation was left, said wherever the person went in [org]. */
@Composable
internal fun GroupNotice(repository: CoreRepository, visit: ULong, org: String, reading: Route?) {
    val texts = LocalTexts.current
    val navigator = LocalNavigator.current
    val all by repository.groups.work.collectAsStateWithLifecycle()
    when (val unsaid = all.of(visit).unsaid(org, (reading as? Route.Conversation)?.id)) {
        null -> Unit
        is UnsaidGroup.Creating -> {
            val why = unsaid.group.error?.let { errorPhrase(texts.locale, it, "chat:groupActionFailed") }.orEmpty()
            Notice("${texts["chat:groupNew"]}: ${unsaid.group.name.trim()}. $why", texts["work:board.filter.clear"], Modifier.announced()) { repository.groups.forgetNew(org) }
        }
        is UnsaidGroup.Changing -> Notice(
            changeProblem(texts, unsaid.task).orEmpty(),
            texts["work:board.filter.clear"],
            Modifier.announced(),
            action = texts["notifications:quick.open"],
            onAction = { navigator.open(Route.Conversation("dm", unsaid.conversationId)) },
        ) { repository.groups.forget(unsaid.conversationId) }
    }
}

private fun Person.shown() = name?.takeIf(String::isNotBlank) ?: username

@Composable
private fun Problem(text: String) {
    Text(text, Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 6.dp).announced(), MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodyMedium)
}

/** What the list of who to choose says when it shows nobody. */
internal enum class NoPeople { LOADING, NO_MATCH, FAILED, NOBODY }

/**
 * [loaded] is `null` until the core answers. [anybody] is whether there would
 * be somebody without what is being searched: then it is the search that hides
 * them, even if this last reading failed.
 */
internal fun noPeople(shown: Boolean, loaded: Boolean?, anybody: Boolean) = when {
    shown -> null
    loaded == null -> NoPeople.LOADING
    anybody -> NoPeople.NO_MATCH
    !loaded -> NoPeople.FAILED
    else -> NoPeople.NOBODY
}

internal class PeopleLoad(val loaded: Boolean?, val retry: () -> Unit)

/** Reads who is in the organization when it appears, and again with [PeopleLoad.retry]. */
@Composable
internal fun rememberPeopleLoad(repository: CoreRepository): PeopleLoad {
    var attempt by remember { mutableIntStateOf(0) }
    var loaded by remember { mutableStateOf<Boolean?>(null) }
    LaunchedEffect(attempt) {
        loaded = null
        loaded = repository.core().loadPeople()
    }
    return PeopleLoad(loaded) { attempt++ }
}

internal fun LazyListScope.noPeople(texts: Texts, why: NoPeople?, nobody: String, retry: () -> Unit) {
    when (why) {
        null -> Unit
        NoPeople.LOADING -> skeleton(texts)
        NoPeople.NO_MATCH -> message(texts["work:board.filter.noMatch"])
        NoPeople.FAILED -> nobodyToShow(texts["chat:peopleFailed"], texts["chat:retry"], retry)
        NoPeople.NOBODY -> message(nobody)
    }
}

/** `message`, for a failure: in red and said by TalkBack. */
private fun LazyListScope.nobodyToShow(problem: String, retry: String, onRetry: () -> Unit) = item(key = "message") {
    Column(Modifier.fillMaxWidth().padding(vertical = 48.dp), Arrangement.spacedBy(16.dp), Alignment.CenterHorizontally) {
        Problem(problem)
        Button(onRetry, shape = ControlShape) { Text(retry) }
    }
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

/** «New group» in [org], the one in front: a name, who, and who will see it before it exists. Whoever shows it opens the group once it is made. */
@Composable
internal fun NewGroupSheet(repository: CoreRepository, visit: ULong, org: String, onDismiss: () -> Unit) {
    val texts = LocalTexts.current
    val changes by repository.changes.collectAsStateWithLifecycle()
    val all by repository.groups.work.collectAsStateWithLifecycle()
    val sent = all.of(visit).creating[org]
    val creating = sent != null && sent.error == null
    // Closed while it was being created, it comes back as it was sent.
    var name by rememberSaveable { mutableStateOf(sent?.name.orEmpty()) }
    var query by remember { mutableStateOf("") }
    var picked by rememberSaveable { mutableStateOf(sent?.people.orEmpty()) }
    var asking by remember { mutableStateOf(false) }
    val load = rememberPeopleLoad(repository)
    val people = remember(query, changes, load.loaded) { repository.coreNow().people(query) }
    val anybody = remember(changes, load.loaded) { repository.coreNow().people("").isNotEmpty() }

    val problem = sent?.error?.let { errorPhrase(texts.locale, it, "chat:groupActionFailed") }

    DisposableEffect(visit, org) {
        repository.groups.formOpen(visit, org)
        onDispose { repository.groups.formOpen(visit, null) }
    }

    fun create() = repository.groups.create(visit, org, name, picked)
    // A failure seen here is not said again in the list; one still to come is.
    fun close() {
        repository.groups.forgetNew(org)
        onDismiss()
    }

    Sheet(::close) {
        Column(Modifier.fillMaxHeight(0.9f)) {
            Working(creating)
            LazyColumn(Modifier.weight(1f).testTag("new-group")) {
                item(key = "title") { SheetTitle(texts["chat:groupNew"]) }
                item(key = "name") { Column(Modifier.padding(horizontal = 16.dp, vertical = 4.dp)) { Field(name, { name = it; repository.groups.forgetNew(org) }, Modifier.testTag("group-name"), placeholder = texts["chat:groupName"], enabled = !creating) } }
                item(key = "search") { Column(Modifier.padding(horizontal = 16.dp, vertical = 4.dp)) { Field(query, { query = it }, Modifier.testTag("people-search"), placeholder = texts["nav:comms.filter"], icon = R.drawable.ic_search) } }
                item(key = "chosen") { Chosen(picked) }
                choices(people, picked, !creating) { person, on -> repository.groups.forgetNew(org); picked = if (on) picked + (person.id to person.shown()) else picked - person.id }
                noPeople(texts, noPeople(people.isNotEmpty(), load.loaded, anybody), texts["common:misc.nobodyElse"], load.retry)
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

/** While something sent is on its way. It keeps its place, so that nothing jumps. */
@Composable
private fun Working(on: Boolean) {
    Box(Modifier.fillMaxWidth().height(4.dp)) { if (on) LinearProgressIndicator(Modifier.fillMaxWidth()) }
}

/** Material's for what cannot be tapped. */
private fun Color.faded(enabled: Boolean) = if (enabled) this else copy(alpha = 0.38f)

@Composable
private fun Action(icon: Int, label: String, danger: Boolean = false, enabled: Boolean, onClick: () -> Unit) {
    val tone = (if (danger) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurface).faded(enabled)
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
                Text(texts["chat:groupRemove"], color = MaterialTheme.colorScheme.error.faded(enabled))
            }
        }
    }
}

/** Who is in a group and what can be done with it. What is asked here ends although the sheet closes: see `GroupWork`. */
@Composable
internal fun GroupPeopleSheet(repository: CoreRepository, visit: ULong, org: String, conversationId: String, onDismiss: () -> Unit) {
    val texts = LocalTexts.current
    val changes by repository.changes.collectAsStateWithLifecycle()
    val all by repository.groups.work.collectAsStateWithLifecycle()
    val task = all.of(visit).changes[conversationId]
    val busy = task?.running == true || all.of(visit).leaving(conversationId)
    val problem = changeProblem(texts, task)
    var sheet by remember { mutableStateOf<GroupSheet?>(null) }
    var loadProblem by remember { mutableStateOf<String?>(null) }
    var attempt by remember { mutableIntStateOf(0) }
    var adding by rememberSaveable { mutableStateOf(false) }
    var picked by rememberSaveable { mutableStateOf(emptyMap<String, String>()) }
    var renaming by rememberSaveable { mutableStateOf(false) }
    var newName by rememberSaveable(stateSaver = TextFieldValue.Saver) { mutableStateOf(TextFieldValue()) }
    var question by remember { mutableStateOf<Pair<Question, () -> Unit>?>(null) }

    fun forget() = repository.groups.forget(conversationId)
    fun change(change: GroupChange, who: String? = null, work: suspend (CacCore) -> Unit) = repository.groups.change(visit, org, conversationId, change, who, work)
    fun stopAdding() {
        adding = false
        picked = emptyMap()
        forget()
    }
    fun stopRenaming() {
        renaming = false
        forget()
    }
    // A failure seen here is not said again in the conversation; one still to come is.
    fun close() {
        forget()
        onDismiss()
    }

    // Having left is for the workspace, which closes the conversation.
    LaunchedEffect(task) {
        if (task?.done != true) return@LaunchedEffect
        when (task.change) {
            GroupChange.ADD -> stopAdding()
            GroupChange.RENAME -> stopRenaming()
            GroupChange.REMOVE -> forget()
            GroupChange.LEAVE -> Unit
        }
    }
    LaunchedEffect(attempt) {
        loadProblem = null
        try {
            repository.core().loadGroup(conversationId)
        } catch (error: CacException) {
            loadProblem = errorPhrase(texts.locale, error, "chat:groupPeopleFailed")
        }
    }
    LaunchedEffect(changes, attempt, busy, texts) {
        sheet = withContext(Dispatchers.Default) { repository.core().groupSheet(conversationId, texts.locale) }
    }

    Sheet(::close) {
        Column(Modifier.fillMaxHeight(0.9f)) {
            Working(busy)
            val now = sheet
            if (adding) {
                // Inside the sheet, whose window has its own way back.
                BackHandler(onBack = ::stopAdding)
                AddPeople(repository, conversationId, busy, problem, picked, { picked = it; forget() }, onBack = ::stopAdding) {
                    val ids = picked.keys.toList()
                    change(GroupChange.ADD) { it.addToGroup(conversationId, ids) }
                }
            } else {
                val problems = peopleProblems(loadProblem, problem, now != null, renaming)
                LazyColumn(Modifier.weight(1f).testTag("group-sheet")) {
                    item(key = "title") {
                        Column(Modifier.padding(horizontal = 16.dp, vertical = 6.dp)) {
                            Text(now?.name.orEmpty(), Modifier.semantics { heading() }, style = MaterialTheme.typography.titleMedium)
                            now?.let { Text(it.countLabel, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant) }
                        }
                    }
                    // Above the people: at the bottom it would be out of sight.
                    problems.above?.let { item(key = "problem") { Problem(it) } }
                    if (now == null) {
                        if (problems.instead == null) skeleton(texts) else nobodyToShow(problems.instead, texts["chat:retry"]) { attempt++ }
                    } else {
                        items(now.members, key = { it.userId }) { member ->
                            Member(member, !busy) {
                                question = repository.coreNow().removeFromGroupQuestion(conversationId, member.userId, texts.locale) to
                                    { change(GroupChange.REMOVE, member.name) { it.removeFromGroup(conversationId, member.userId) } }
                            }
                        }
                        item(key = "add") { Action(R.drawable.ic_user_plus, texts["chat:groupAddPeople"], enabled = !busy) { forget(); adding = true } }
                        item(key = "rename") { Action(R.drawable.ic_pencil, texts["chat:groupRename"], enabled = !busy) { forget(); newName = atEnd(now.name); renaming = true } }
                        item(key = "leave") {
                            Action(R.drawable.ic_log_out, texts["chat:groupLeave"], danger = true, enabled = !busy) {
                                question = repository.coreNow().leaveGroupQuestion(conversationId, texts.locale) to
                                    { change(GroupChange.LEAVE) { it.leaveGroup(conversationId) } }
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
        Confirm(
            texts["chat:groupRename"],
            confirm = texts["common:misc.save"],
            cancel = texts["chat:cancel"],
            onDismiss = ::stopRenaming,
            onConfirm = {
                val name = newName.text
                change(GroupChange.RENAME) { it.renameGroup(conversationId, name) }
            },
            busy = busy,
        ) {
            val focus = remember { FocusRequester() }
            LaunchedEffect(Unit) { focus.requestFocus() }
            // Moving the cursor is not writing: what failed is still said.
            Field(newName, { if (it.text != newName.text) forget(); newName = it }, Modifier.focusRequester(focus).testTag("group-rename"), placeholder = texts["chat:groupName"], enabled = !busy)
            problem?.let { Text(it, Modifier.announced(), MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodyMedium) }
        }
    }
}

@Composable
private fun ColumnScope.AddPeople(
    repository: CoreRepository,
    conversationId: String,
    busy: Boolean,
    problem: String?,
    picked: Map<String, String>,
    onPicked: (Map<String, String>) -> Unit,
    onBack: () -> Unit,
    onAdd: () -> Unit,
) {
    val texts = LocalTexts.current
    val changes by repository.changes.collectAsStateWithLifecycle()
    var query by remember { mutableStateOf("") }
    val load = rememberPeopleLoad(repository)
    val people = remember(query, changes, load.loaded) { repository.coreNow().groupCandidates(conversationId, query) }
    val anybody = remember(changes, load.loaded) { repository.coreNow().groupCandidates(conversationId, "").isNotEmpty() }

    LazyColumn(Modifier.weight(1f).testTag("group-add")) {
        item(key = "title") {
            Row(verticalAlignment = Alignment.CenterVertically) {
                IconButton48(R.drawable.ic_back, texts.resource(R.string.back), Modifier.padding(start = 4.dp), onClick = onBack)
                SheetTitle(texts["chat:groupAddPeople"])
            }
        }
        item(key = "search") { Column(Modifier.padding(horizontal = 16.dp, vertical = 4.dp)) { Field(query, { query = it }, Modifier.testTag("people-search"), placeholder = texts["nav:comms.filter"], icon = R.drawable.ic_search) } }
        item(key = "chosen") { Chosen(picked) }
        choices(people, picked, !busy) { person, on -> onPicked(if (on) picked + (person.id to person.shown()) else picked - person.id) }
        noPeople(texts, noPeople(people.isNotEmpty(), load.loaded, anybody), texts["common:misc.everyoneHere"], load.retry)
    }
    problem?.let { Problem(it) }
    // With nobody ticked the core says what is missing.
    PrimaryButton(texts["chat:groupAddPeople"], Modifier.padding(horizontal = 16.dp, vertical = 8.dp), enabled = !busy, onClick = onAdd)
}
