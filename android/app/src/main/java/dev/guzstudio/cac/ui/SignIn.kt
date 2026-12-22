package dev.guzstudio.cac.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.autofill.ContentType
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentType
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import androidx.lifecycle.viewmodel.compose.viewModel
import dev.guzstudio.cac.R
import dev.guzstudio.cac.core.CacException
import dev.guzstudio.cac.core.checkSignIn
import dev.guzstudio.cac.core.errorPhrase
import dev.guzstudio.cac.data.CoreRepository
import kotlinx.coroutines.launch
import uniffi.cac_core.FormCheck

/** Here and not in saved state: that one is written to disk, and a password is not. */
class SignInModel : ViewModel() {
    var username by mutableStateOf("")
    var password by mutableStateOf("")
    var working by mutableStateOf(false)
        private set
    var problem by mutableStateOf<String?>(null)
        private set

    fun submit(repository: CoreRepository, texts: Texts) {
        if (working) return
        when (val check = checkSignIn(username, password)) {
            FormCheck.Incomplete -> return
            is FormCheck.Problem -> {
                problem = texts[check.key]
                return
            }
            FormCheck.Ready -> Unit
        }
        working = true
        problem = null
        viewModelScope.launch {
            try {
                repository.core().login(username.trim(), password)
            } catch (error: CacException) {
                problem = errorPhrase(texts.locale, error, "common:misc.authFailed")
            } finally {
                // Not only when it went well: with a session that could not be
                // stored the person is in too, and this form outlives them.
                if (repository.core().session() != null) empty()
                working = false
            }
        }
    }

    private fun empty() {
        username = ""
        password = ""
        problem = null
    }
}

@Composable
fun SignInScreen(repository: CoreRepository, model: SignInModel = viewModel()) {
    val texts = LocalTexts.current
    val submit = { model.submit(repository, texts) }
    FormColumn {
        Text("cac", style = MaterialTheme.typography.displaySmall, color = MaterialTheme.colorScheme.primary)
        Text(
            texts.resource(R.string.sign_in_lead),
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            textAlign = TextAlign.Center,
        )
        OutlinedTextField(
            value = model.username,
            onValueChange = { model.username = it },
            label = { Text(texts["common:misc.username"]) },
            singleLine = true,
            enabled = !model.working,
            keyboardOptions = KeyboardOptions(autoCorrectEnabled = false, keyboardType = KeyboardType.Email, imeAction = ImeAction.Next),
            modifier = Modifier.fillMaxWidth().testTag("username").semantics { contentType = ContentType.Username },
        )
        OutlinedTextField(
            value = model.password,
            onValueChange = { model.password = it },
            label = { Text(texts["common:misc.password"]) },
            singleLine = true,
            enabled = !model.working,
            visualTransformation = PasswordVisualTransformation(),
            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password, imeAction = ImeAction.Go),
            keyboardActions = KeyboardActions(onGo = { submit() }),
            modifier = Modifier.fillMaxWidth().testTag("password").semantics { contentType = ContentType.Password },
        )
        model.problem?.let {
            Text(it, color = MaterialTheme.colorScheme.error, modifier = Modifier.fillMaxWidth().semantics { liveRegion = LiveRegionMode.Polite })
        }
        Button(onClick = submit, enabled = !model.working, modifier = Modifier.fillMaxWidth()) {
            Text(texts[if (model.working) "common:misc.signingIn" else "common:misc.signIn"])
        }
    }
}

/** The core does not let anyone in with a password someone else set. Changing it here comes with the profile. */
@Composable
fun NewPasswordScreen(repository: CoreRepository) {
    val texts = LocalTexts.current
    val scope = rememberCoroutineScope()
    FormColumn {
        Text(texts.resource(R.string.new_password_title), style = MaterialTheme.typography.headlineSmall, textAlign = TextAlign.Center)
        Text(texts.resource(R.string.new_password_lead), color = MaterialTheme.colorScheme.onSurfaceVariant, textAlign = TextAlign.Center)
        Button(
            onClick = {
                scope.launch {
                    try {
                        repository.core().me()
                    } catch (_: CacException) {
                        // Still the same session: this screen stays.
                    }
                }
            },
            modifier = Modifier.fillMaxWidth(),
        ) { Text(texts.resource(R.string.new_password_check)) }
        TextButton(onClick = { scope.launch { repository.core().logout() } }) { Text(texts["nav:account.logOut"]) }
    }
}

@Composable
private fun FormColumn(content: @Composable () -> Unit) {
    Column(
        Modifier.fillMaxSize().safeDrawingPadding().imePadding().verticalScroll(rememberScrollState()).padding(24.dp),
        verticalArrangement = Arrangement.Center,
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Column(
            Modifier.widthIn(max = 420.dp),
            verticalArrangement = Arrangement.spacedBy(16.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) { content() }
    }
}
