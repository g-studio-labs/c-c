package dev.guzstudio.cac.ui

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import androidx.compose.foundation.clickable
import androidx.compose.foundation.relocation.BringIntoViewRequester
import androidx.compose.foundation.relocation.bringIntoViewRequester
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.RadioButton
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
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import uniffi.cac_core.AccountNotice
import dev.guzstudio.cac.core.CacCore
import dev.guzstudio.cac.core.CacException
import dev.guzstudio.cac.core.OrgIntegrationRow
import dev.guzstudio.cac.core.OrgInviteRow
import dev.guzstudio.cac.core.OrgMemberRow
import dev.guzstudio.cac.core.OrgRole
import dev.guzstudio.cac.core.OrgView
import dev.guzstudio.cac.core.errorPhrase
import dev.guzstudio.cac.core.isValidEmail
import dev.guzstudio.cac.core.memberChangePhrase
import dev.guzstudio.cac.core.orgViewWithout
import dev.guzstudio.cac.core.roleChangeLabel
import dev.guzstudio.cac.data.CoreRepository
import kotlinx.coroutines.launch
import uniffi.cac_core.AddOutcome
import uniffi.cac_core.PersonHit
import uniffi.cac_core.Question

/** What the last action left to say, under the thing it was done to. */
private data class Said(val at: String, val text: String, val failed: Boolean = false)

private class OrgActions(
    val said: Said?,
    val busy: Boolean,
    /** `done` is what to say once it went through; `gone` is the row it took with it. */
    val run: (at: String, fallback: String, gone: String?, done: suspend CacCore.() -> String) -> Unit,
)

/** The organization one looks at: its people, who to invite, and the invitations to oneself. */
@Composable
internal fun OrgScreen(repository: CoreRepository, onBack: () -> Unit) {
    val texts = LocalTexts.current
    val scope = rememberCoroutineScope()
    var view by remember { mutableStateOf<OrgView?>(null) }
    var query by rememberSaveable { mutableStateOf("") }
    var reload by remember { mutableIntStateOf(0) }
    var said by remember { mutableStateOf<Said?>(null) }
    var busy by remember { mutableStateOf(false) }
    var question by remember { mutableStateOf<Pair<Question, () -> Unit>?>(null) }
    var link by remember { mutableStateOf<AccountNotice.ShowLink?>(null) }

    LaunchedEffect(query, reload, texts.locale, repository.ticks()) {
        val read = repository.core().orgView(query, texts.locale)
        // A re-read that fails keeps what was on screen and only says why.
        view = view?.takeIf { read.problem != null && it.loaded && it.name == read.name }?.copy(problem = read.problem) ?: read
    }
    val actions = OrgActions(said, busy) { at, fallback, gone, done ->
        busy = true
        said = null
        scope.launch {
            said = try {
                Said(at, repository.core().done()).also {
                    gone?.let { id -> view = view?.let { orgViewWithout(it, id) } }
                    reload++
                }
            } catch (error: CacException) {
                Said(at, memberChangePhrase(texts.locale, error, fallback), true)
            } finally {
                busy = false
            }
        }
    }
    val cancel = texts["common:action.cancel"]
    fun ask(title: String, body: String, confirm: String, yes: () -> Unit) {
        question = Question(title, body, null, confirm, cancel) to yes
    }
    question?.let { (asked, yes) -> AskDialog(asked) { answer -> question = null; if (answer) yes() } }

    Column(Modifier.fillMaxSize()) {
        DocBar(view?.name?.ifEmpty { null } ?: texts["nav:rail.organization"], onBack)
        val now = view
        if (now == null) {
            CircularProgressIndicator(Modifier.align(Alignment.CenterHorizontally).padding(32.dp))
            return@Column
        }
        Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(start = 16.dp, end = 16.dp, bottom = 32.dp), Arrangement.spacedBy(12.dp)) {
            if (now.summary.isNotEmpty()) Note(now.summary)
            now.problem?.let {
                Note(it, failed = true)
                TextButton({ reload++ }) { Text(texts["nav:updater.retry"]) }
            }
            if (!now.loaded) return@Column
            Received(now.received, actions)

            OrgHeading(texts["org:tab.members"])
            Field(query, { query = it }, placeholder = texts["org:searchMember"])
            Notice(actions, "members")
            now.members.forEach { member -> Member(member, now, actions, ::ask) { link = it } }

            if (now.canManage) {
                HorizontalDivider()
                Invite(repository, now.name, now.roles, actions)
                HorizontalDivider()
                Create(now.roles, actions) { link = it }
                link?.let { Link(it) }
                HorizontalDivider()
                Sent(now.sent, actions, ::ask)
                HorizontalDivider()
                Integrations(now.integrations)
            }
        }
    }
}

/** The report projects, to look at: they are wired and paused from the desktop. */
@Composable
private fun Integrations(integrations: List<OrgIntegrationRow>) {
    val texts = LocalTexts.current
    OrgHeading(texts["org:reportProjects"])
    if (integrations.isEmpty()) Note(texts["org:nothingWired"])
    integrations.forEach { project ->
        Column {
            Text(project.name, style = MaterialTheme.typography.bodyMedium)
            Note("${project.status} · ${project.limits}")
        }
    }
}

@Composable
private fun OrgHeading(title: String) =
    Text(title, Modifier.padding(top = 4.dp).semantics { heading() }, style = MaterialTheme.typography.titleSmall)

@Composable
private fun Note(text: String, failed: Boolean = false) = Text(
    text,
    style = MaterialTheme.typography.bodySmall,
    color = if (failed) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurfaceVariant,
)

@Composable
private fun Notice(actions: OrgActions, at: String) {
    actions.said?.takeIf { it.at == at && it.text.isNotEmpty() }?.let { Note(it.text, it.failed) }
}

@Composable
private fun Roles(roles: List<OrgRole>, chosen: String, enabled: Boolean, choose: (String) -> Unit) {
    Column {
        roles.forEach { role ->
            Row(
                Modifier.fillMaxWidth().clickable(enabled, role = Role.RadioButton) { choose(role.role) }.heightIn(min = 48.dp),
                Arrangement.spacedBy(12.dp),
                Alignment.CenterVertically,
            ) {
                RadioButton(role.role == chosen, null, enabled = enabled)
                Text(role.label, style = MaterialTheme.typography.bodyMedium)
            }
        }
    }
}

@Composable
private fun Received(received: List<OrgInviteRow>, actions: OrgActions) {
    val texts = LocalTexts.current
    Notice(actions, "received")
    if (received.isEmpty()) return
    OrgHeading(texts["common:misc.invitations"])
    received.forEach { invitation ->
        Column {
            Text(invitation.who, style = MaterialTheme.typography.bodyMedium)
            Note(listOf(invitation.invitedBy, invitation.roleLabel, invitation.deadline).filter { it.isNotEmpty() }.joinToString(" · "))
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                val joined = texts["common:last.joinedOrg"].replace("{{name}}", invitation.who)
                val signOut = texts["common:misc.signOutToFinish"]
                TextButton({
                    actions.run("received", "common:misc.errAccept", invitation.id) { if (acceptInvitation(invitation.id)) joined else signOut }
                }, enabled = !actions.busy && !invitation.expired) { Text(texts["org:accept"]) }
                TextButton({
                    actions.run("received", "common:misc.errDecline", invitation.id) { declineInvitation(invitation.id); "" }
                }, enabled = !actions.busy) { Text(texts["org:decline"]) }
            }
        }
    }
    HorizontalDivider()
}

@Composable
private fun Member(
    member: OrgMemberRow,
    view: OrgView,
    actions: OrgActions,
    ask: (String, String, String, () -> Unit) -> Unit,
    showLink: (AccountNotice.ShowLink) -> Unit,
) {
    val texts = LocalTexts.current
    var open by rememberSaveable(member.userId) { mutableStateOf(false) }
    val editable = view.canManage && !member.me
    Column(Modifier.fillMaxWidth()) {
        Row(
            Modifier.fillMaxWidth().clickable(editable, role = Role.Button) { open = !open }.heightIn(min = 56.dp),
            Arrangement.spacedBy(12.dp),
            Alignment.CenterVertically,
        ) {
            Column(Modifier.weight(1f)) {
                Text(member.name, style = MaterialTheme.typography.bodyMedium)
                if (member.detail.isNotEmpty()) Note(member.detail)
            }
            Note(member.roleLabel)
        }
        Notice(actions, member.userId)
        if (!open || !editable) return@Column
        var chosen by rememberSaveable(member.role) { mutableStateOf(member.role) }
        Roles(view.roles, chosen, !actions.busy) { chosen = it }
        if (chosen != member.role) {
            PrimaryButton(roleChangeLabel(member.name, chosen, texts.locale), enabled = !actions.busy) {
                actions.run(member.userId, "org:errRole", null) { setOrgRole(member.userId, chosen); "" }
            }
        }
        if (member.setupPending) {
            TextButton({
                actions.run(member.userId, "org:errResend", null) {
                    when (val out = resendOrgAccountLink(member.userId, member.name, member.email, texts.locale)) {
                        is AccountNotice.Said -> out.text
                        is AccountNotice.ShowLink -> "".also { showLink(out) }
                    }
                }
            }, enabled = !actions.busy) { Text(texts["common:account.resend"]) }
        }
        val title = texts["org:removeTitle"].replace("{{who}}", member.name)
        val body = texts["org:removeBody"].replace("{{org}}", view.name)
        val confirm = texts["org:remove"]
        val removed = texts["org:memberRemoved"].replace("{{who}}", member.name)
        TextButton({
            ask(title, body, confirm) { actions.run("members", "org:errRemove", member.userId) { removeOrgMember(member.userId); removed } }
        }, enabled = !actions.busy) { Text(confirm, color = MaterialTheme.colorScheme.error) }
    }
}

/** Someone who already has an account, found by username. */
@Composable
private fun Invite(repository: CoreRepository, org: String, roles: List<OrgRole>, actions: OrgActions) {
    val texts = LocalTexts.current
    var typed by rememberSaveable { mutableStateOf("") }
    var role by rememberSaveable { mutableStateOf("member") }
    var picked by remember { mutableStateOf<PersonHit?>(null) }
    var hits by remember { mutableStateOf(emptyList<PersonHit>()) }
    var failure by remember { mutableStateOf<String?>(null) }
    var searched by remember { mutableStateOf("") }
    // The results appear under the field, which the keyboard leaves at the bottom of the screen.
    val results = remember { BringIntoViewRequester() }
    LaunchedEffect(hits, searched) { results.bringIntoView() }
    LaunchedEffect(typed) {
        failure = null
        hits = try {
            repository.core().searchPeople(typed.removePrefix("@"))
        } catch (error: CacException) {
            failure = errorPhrase(texts.locale, error, "org:errLoad")
            emptyList()
        }
        searched = typed
    }
    // Done with this person: the field is for the next one.
    LaunchedEffect(actions.said) {
        if (actions.said?.let { it.at == "invite" && !it.failed } == true) {
            picked = null
            typed = ""
        }
    }
    OrgHeading(texts["org:inviteSomeone"])
    Field(typed, { typed = it; picked = null }, placeholder = texts["org:searchByUsername"])
    failure?.let { Note(it, failed = true) }
    if (picked == null) {
        Column(Modifier.bringIntoViewRequester(results)) {
            hits.take(6).forEach { hit ->
                Row(Modifier.fillMaxWidth().clickable(role = Role.Button) { picked = hit; typed = hit.username }.heightIn(min = 48.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text("@${hit.username}", style = MaterialTheme.typography.bodyMedium)
                }
            }
            if (hits.isEmpty() && failure == null && searched.isNotBlank()) Note(texts["org:none"])
        }
    }
    Notice(actions, "invite")
    val person = picked ?: return
    Roles(roles, role, !actions.busy) { role = it }
    val added = texts["common:last.addedTo"].replace("{{who}}", person.username)
    val invited = texts["common:last.invitedTo"].replace("{{who}}", person.username)
    val instead = texts["org:inviteInstead"].replace("{{who}}", person.username)
    PrimaryButton(texts["org:sendInvitation"], enabled = !actions.busy) {
        actions.run("invite", "org:errInvite", null) { inviteOrgMember(person.id, role); invited.replace("{{org}}", org) }
    }
    TextButton({
        actions.run("invite", "org:errAddUser", null) {
            if (addOrgMember(person.id, role) == AddOutcome.ADDED) added.replace("{{org}}", org) else instead
        }
    }, enabled = !actions.busy) { Text(texts["org:addDirectly"]) }
}

/** A new account by email, or an invitation if the address already had one. */
@Composable
private fun Create(roles: List<OrgRole>, actions: OrgActions, showLink: (AccountNotice.ShowLink) -> Unit) {
    val texts = LocalTexts.current
    var name by rememberSaveable { mutableStateOf("") }
    var email by rememberSaveable { mutableStateOf("") }
    var role by rememberSaveable { mutableStateOf("member") }
    OrgHeading(texts["common:account.createTitle"])
    Note(texts["common:account.createLead"])
    Field(name, { name = it }, label = texts["common:account.name"])
    Field(email, { email = it }, label = texts["common:account.email"], keyboard = KeyboardOptions(keyboardType = KeyboardType.Email))
    Roles(roles, role, !actions.busy) { role = it }
    Notice(actions, "create")
    PrimaryButton(texts["common:account.create"], enabled = !actions.busy && name.isNotBlank() && isValidEmail(email)) {
        actions.run("create", "org:errInvite", null) {
            val out = createOrgAccount(name, email, role, texts.locale)
            name = ""
            email = ""
            when (out) {
                is AccountNotice.Said -> out.text
                is AccountNotice.ShowLink -> "".also { showLink(out) }
            }
        }
    }
}

/** The mail did not leave: the link to hand over by other means. */
@Composable
private fun Link(notice: AccountNotice.ShowLink) {
    val texts = LocalTexts.current
    val context = LocalContext.current
    var copied by remember(notice.link) { mutableStateOf(false) }
    OrgHeading(texts["common:account.linkTitle"])
    Note(notice.lead)
    Text(notice.link, style = MaterialTheme.typography.bodySmall)
    TextButton({
        val clipboard = context.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
        clipboard.setPrimaryClip(ClipData.newPlainText("cac", notice.link))
        copied = true
    }) { Text(texts[if (copied) "common:account.linkCopied" else "common:account.copyLink"]) }
}

@Composable
private fun Sent(sent: List<OrgInviteRow>, actions: OrgActions, ask: (String, String, String, () -> Unit) -> Unit) {
    val texts = LocalTexts.current
    OrgHeading(texts["org:pending"].replace("{{count}}", sent.size.toString()))
    Notice(actions, "sent")
    if (sent.isEmpty()) Note(texts["org:noPending"])
    sent.forEach { invitation ->
        Column {
            Text(invitation.who, style = MaterialTheme.typography.bodyMedium)
            Note(listOf(invitation.roleLabel, invitation.deadline).filter { it.isNotEmpty() }.joinToString(" · "), failed = invitation.expired)
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                val renewed = texts["common:last.inviteRenewed"].replace("{{who}}", invitation.who)
                val revoke = texts["org:revoke"]
                val title = texts["org:revokeTitle"].replace("{{who}}", invitation.who)
                val body = texts["org:revokeBody"]
                TextButton({
                    actions.run("sent", "org:errResend", null) { resendOrgInvitation(invitation.id); renewed }
                }, enabled = !actions.busy) { Text(texts["org:freshDays"]) }
                TextButton({
                    ask(title, body, revoke) { actions.run("sent", "org:errRevoke", invitation.id) { revokeOrgInvitation(invitation.id); "" } }
                }, enabled = !actions.busy) { Text(revoke, color = MaterialTheme.colorScheme.error) }
            }
        }
    }
}
