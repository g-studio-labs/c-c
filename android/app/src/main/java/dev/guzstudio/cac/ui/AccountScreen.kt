package dev.guzstudio.cac.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Switch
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
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import dev.guzstudio.cac.core.CacException
import uniffi.cac_core.PrefRow
import dev.guzstudio.cac.core.TokenRow
import dev.guzstudio.cac.core.checkNewPassword
import dev.guzstudio.cac.core.errorPhrase
import dev.guzstudio.cac.data.CoreRepository
import dev.guzstudio.cac.data.Stage
import kotlinx.coroutines.launch
import uniffi.cac_core.FormCheck
import uniffi.cac_core.PasswordChanged
import uniffi.cac_core.PrefKey

/** One's own account: profile, password, language and what notifies. */
@Composable
internal fun AccountScreen(repository: CoreRepository, stage: Stage.Inside, onBack: () -> Unit) {
    val texts = LocalTexts.current
    Column(Modifier.fillMaxSize()) {
        DocBar(texts["nav:profile.title"], onBack)
        Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(start = 16.dp, end = 16.dp, bottom = 32.dp), Arrangement.spacedBy(12.dp)) {
            Profile(repository, stage)
            HorizontalDivider()
            Section(texts["common:admin.changePassword"])
            PasswordForm(repository)
            HorizontalDivider()
            Language(repository, stage.session.locale.orEmpty())
            HorizontalDivider()
            Notifications(repository)
            HorizontalDivider()
            Tokens(repository)
        }
    }
}

/** One's own tokens, to look at: they are made and revoked from the desktop. */
@Composable
private fun Tokens(repository: CoreRepository) {
    val texts = LocalTexts.current
    var rows by remember { mutableStateOf<List<TokenRow>?>(null) }
    var failure by remember { mutableStateOf<String?>(null) }
    var attempt by remember { mutableIntStateOf(0) }
    LaunchedEffect(texts.locale, attempt) {
        try {
            rows = repository.core().personalTokens(texts.locale)
            failure = null
        } catch (error: CacException) {
            failure = errorPhrase(texts.locale, error, "common:misc.errSave")
        }
    }
    Section(texts["common:admin.connectClaude"])
    Hint(texts["common:admin.connectLead"])
    failure?.let {
        Hint(it, true)
        TextButton({ attempt++ }) { Text(texts["nav:updater.retry"]) }
    }
    if (rows?.isEmpty() == true) Hint(texts["common:admin.noTokens"])
    rows?.forEach { token ->
        Column {
            Text("${token.name} · ${token.preview}…", style = MaterialTheme.typography.bodyMedium)
            Hint(token.scopes)
            Hint(token.dates)
        }
    }
}

@Composable
private fun Section(title: String) =
    Text(title, Modifier.padding(top = 4.dp).semantics { heading() }, style = MaterialTheme.typography.titleSmall)

@Composable
private fun Hint(text: String, error: Boolean = false) = Text(
    text,
    style = MaterialTheme.typography.bodySmall,
    color = if (error) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurfaceVariant,
)

@Composable
private fun Profile(repository: CoreRepository, stage: Stage.Inside) {
    val texts = LocalTexts.current
    val scope = rememberCoroutineScope()
    val session = stage.session
    var name by rememberSaveable { mutableStateOf(session.name.orEmpty()) }
    var email by rememberSaveable { mutableStateOf(session.email.orEmpty()) }
    // What happened, not the sentence: after a change of language it has to be said again.
    var saved by rememberSaveable { mutableStateOf(false) }
    var failure by rememberSaveable { mutableStateOf<String?>(null) }
    var busy by remember { mutableStateOf(false) }

    Field(name, { name = it; saved = false; failure = null }, label = texts["nav:profile.name"], placeholder = texts["nav:profile.namePlaceholder"], keyboard = KeyboardOptions(capitalization = KeyboardCapitalization.Words))
    Hint(texts["nav:profile.nameHelp"])
    Field(email, { email = it; saved = false; failure = null }, label = texts["nav:profile.email"], keyboard = KeyboardOptions(keyboardType = KeyboardType.Email))
    Hint(texts["nav:profile.emailHelp"])
    Field(session.username, {}, label = texts["nav:profile.username"], enabled = false)
    Hint(texts["nav:profile.usernameHelp"])
    failure?.let { Hint(it, true) }
    if (saved) Hint(texts["nav:profile.saved"])
    val changed = name.trim() != session.name.orEmpty() || email.trim() != session.email.orEmpty()
    PrimaryButton(texts[if (busy) "nav:profile.saving" else "nav:profile.save"], enabled = changed && !busy) {
        busy = true
        scope.launch {
            try {
                repository.core().updateProfile(name, email)
                saved = true
                failure = null
            } catch (error: CacException) {
                saved = false
                failure = errorPhrase(texts.locale, error, "nav:profile.errSave")
            } finally {
                busy = false
            }
        }
    }
}

/**
 * The three fields of a new password, also the whole of the screen that does
 * not let anyone in until theirs is their own. What is typed is never saved.
 */
@Composable
internal fun PasswordForm(repository: CoreRepository) {
    val texts = LocalTexts.current
    val scope = rememberCoroutineScope()
    var current by remember { mutableStateOf("") }
    var next by remember { mutableStateOf("") }
    var confirm by remember { mutableStateOf("") }
    var said by remember { mutableStateOf<String?>(null) }
    var failed by remember { mutableStateOf(false) }
    var busy by remember { mutableStateOf(false) }
    val check = remember(current, next, confirm) { checkNewPassword(current, next, confirm) }
    val secret = KeyboardOptions(keyboardType = KeyboardType.Password)

    Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
        Field(current, { current = it; said = null }, label = texts["common:admin.currentPassword"], hidden = true, keyboard = secret)
        Field(next, { next = it; said = null }, label = texts["common:admin.newPassword"], placeholder = texts["common:admin.min8chars"], hidden = true, keyboard = secret)
        Field(confirm, { confirm = it; said = null }, label = texts["common:admin.confirmNewPassword"], hidden = true, keyboard = secret)
        (check as? FormCheck.Problem)?.let { Hint(texts[it.key], true) }
        said?.let { Hint(it, failed) }
        PrimaryButton(texts["common:admin.changePassword"], enabled = check is FormCheck.Ready && !busy) {
            busy = true
            scope.launch {
                try {
                    val outcome = repository.core().changePassword(current, next)
                    said = texts[if (outcome == PasswordChanged.DONE) "common:admin.passwordChanged" else "common:admin.passwordChangedNotStored"]
                    failed = false
                    current = ""
                    next = ""
                    confirm = ""
                } catch (error: CacException) {
                    said = errorPhrase(texts.locale, error, "common:account.changeFailed")
                    failed = true
                } finally {
                    busy = false
                }
            }
        }
    }
}

@Composable
private fun Language(repository: CoreRepository, chosen: String) {
    val texts = LocalTexts.current
    val scope = rememberCoroutineScope()
    var problem by remember { mutableStateOf<String?>(null) }
    Section(texts["common:language.label"])
    Column(Modifier.selectableGroup()) {
        for ((tag, key) in listOf("" to "common:language.system", "en" to "common:language.en", "es" to "common:language.es")) {
            Row(
                Modifier.fillMaxWidth().selectable(chosen == tag, role = Role.RadioButton) {
                    scope.launch {
                        problem = try {
                            repository.core().setLanguage(tag)
                            null
                        } catch (error: CacException) {
                            errorPhrase(texts.locale, error, "common:misc.errSave")
                        }
                    }
                }.heightIn(min = 48.dp),
                Arrangement.spacedBy(12.dp),
                Alignment.CenterVertically,
            ) {
                RadioButton(chosen == tag, null)
                Text(texts[key], style = MaterialTheme.typography.bodyMedium)
            }
        }
    }
    problem?.let { Hint(it, true) }
}

@Composable
private fun Notifications(repository: CoreRepository) {
    val texts = LocalTexts.current
    val scope = rememberCoroutineScope()
    var rows by remember { mutableStateOf<List<PrefRow>?>(null) }
    // Said under the switch that failed: the top of the section is off the screen by then.
    var problem by remember { mutableStateOf<Pair<PrefKey, String>?>(null) }
    var attempt by remember { mutableStateOf(0) }
    LaunchedEffect(texts.locale, attempt) { rows = repository.core().notificationPrefs(texts.locale) }

    Section(texts["notifications:prefs.title"])
    val now = rows ?: return
    if (now.isEmpty()) {
        androidx.compose.material3.TextButton({ attempt++ }, Modifier.heightIn(min = 48.dp)) { Text(texts["nav:updater.retry"]) }
    }
    for (row in now) {
        Row(
            Modifier.fillMaxWidth().toggleable(row.on, role = Role.Switch) {
                scope.launch {
                    problem = try {
                        rows = repository.core().toggleNotification(row.key, texts.locale)
                        null
                    } catch (error: CacException) {
                        row.key to errorPhrase(texts.locale, error, "common:misc.errSave")
                    }
                }
            }.heightIn(min = 56.dp),
            Arrangement.spacedBy(12.dp),
            Alignment.CenterVertically,
        ) {
            Column(Modifier.weight(1f).padding(vertical = 4.dp)) {
                Text(row.label, style = MaterialTheme.typography.bodyMedium)
                Hint(row.hint)
                problem?.takeIf { it.first == row.key }?.let { Hint(it.second, true) }
            }
            Switch(row.on, null)
        }
    }
}
