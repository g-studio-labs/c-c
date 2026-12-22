package dev.guzstudio.cac.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.autofill.ContentType
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentType
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import androidx.lifecycle.viewmodel.compose.viewModel
import dev.guzstudio.cac.BuildConfig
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
    val browser = LocalUriHandler.current
    var visible by remember { mutableStateOf(false) }
    val submit = { model.submit(repository, texts) }
    FormCard {
        Brand()
        // Sin escribir la contraseña: el QR que enseña la computadora.
        PcSignIn(repository) {
            Text(texts.resource(R.string.sign_in_lead), style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
            Field(
                label = texts["common:misc.username"],
                value = model.username,
                onChange = { model.username = it },
                enabled = !model.working,
                keyboard = KeyboardOptions(autoCorrectEnabled = false, keyboardType = KeyboardType.Email, imeAction = ImeAction.Next),
                modifier = Modifier.testTag("username").semantics { contentType = ContentType.Username },
            )
            Column {
                Field(
                    label = texts["common:misc.password"],
                    value = model.password,
                    onChange = { model.password = it },
                    enabled = !model.working,
                    hidden = !visible,
                    keyboard = KeyboardOptions(autoCorrectEnabled = false, keyboardType = KeyboardType.Password, imeAction = ImeAction.Go),
                    actions = KeyboardActions(onGo = { submit() }),
                    modifier = Modifier.testTag("password").semantics { contentType = ContentType.Password },
                ) {
                    IconButton(onClick = { visible = !visible }) {
                        Icon(
                            painterResource(if (visible) R.drawable.ic_eye_off else R.drawable.ic_eye),
                            texts[if (visible) "common:misc.hidePassword" else "common:misc.showPassword"],
                            Modifier.size(20.dp),
                            MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                }
                // The link by mail is asked for on the web, whose form is one tap away.
                TextButton(onClick = { browser.openUri("${BuildConfig.CAC_URL}/app/login") }, contentPadding = PaddingValues(0.dp)) {
                    Text(texts["common:account.forgot"], style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
            }
            model.problem?.let {
                Text(
                    it,
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.error,
                    modifier = Modifier.fillMaxWidth().background(MaterialTheme.colorScheme.errorContainer, ControlShape)
                        .padding(horizontal = 12.dp, vertical = 10.dp).semantics { liveRegion = LiveRegionMode.Polite },
                )
            }
            PrimaryButton(texts[if (model.working) "common:misc.signingIn" else "common:misc.signIn"], enabled = !model.working, onClick = submit)
        }
    }
}

/** The core does not let anyone in with a password someone else set. Changing it here comes with the profile. */
@Composable
fun NewPasswordScreen(repository: CoreRepository) {
    val texts = LocalTexts.current
    val scope = rememberCoroutineScope()
    FormCard {
        Text(texts.resource(R.string.new_password_title), style = MaterialTheme.typography.titleLarge)
        Text(texts.resource(R.string.new_password_lead), style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
        PrimaryButton(texts.resource(R.string.new_password_check)) {
            scope.launch {
                try {
                    repository.core().me()
                } catch (_: CacException) {
                    // Still the same session: this screen stays.
                }
            }
        }
        TextButton(onClick = { scope.launch { repository.core().logout() } }, modifier = Modifier.fillMaxWidth()) { Text(texts["nav:account.logOut"]) }
    }
}

/** The card of the web's sign-in, over the plain background. */
@Composable
private fun FormCard(content: @Composable () -> Unit) {
    Column(
        Modifier.fillMaxSize().safeDrawingPadding().imePadding().verticalScroll(rememberScrollState()).padding(16.dp),
        verticalArrangement = Arrangement.Center,
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Column(
            Modifier.widthIn(max = 400.dp).background(MaterialTheme.colorScheme.surfaceContainerLow, CardShape)
                .border(1.dp, MaterialTheme.colorScheme.outlineVariant, CardShape).padding(20.dp),
            verticalArrangement = Arrangement.spacedBy(16.dp),
        ) { content() }
    }
}
