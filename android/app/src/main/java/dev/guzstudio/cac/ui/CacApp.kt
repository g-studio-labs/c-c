package dev.guzstudio.cac.ui

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Surface
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.guzstudio.cac.core.pickLocale
import dev.guzstudio.cac.data.CoreRepository
import dev.guzstudio.cac.data.Stage
import dev.guzstudio.cac.data.stateKey

@Composable
fun CacApp(repository: CoreRepository) {
    CacTheme {
        Surface(Modifier.fillMaxSize()) {
            val stage by repository.stage.collectAsStateWithLifecycle()
            val context = LocalContext.current
            val configuration = LocalConfiguration.current
            if (stage == Stage.Starting) return@Surface Waiting()
            val preferred = (stage as? Stage.Inside)?.session?.locale
            val texts = remember(configuration, preferred) {
                Texts(context, pickLocale(preferred, configuration.locales[0]?.toLanguageTag()))
            }
            CompositionLocalProvider(LocalTexts provides texts) {
                when (val now = stage) {
                    Stage.Starting -> Unit
                    Stage.Locked -> LockedScreen(repository::retryStart, repository::signInAgain)
                    Stage.SignIn -> SignInScreen(repository)
                    Stage.NewPassword -> NewPasswordScreen(repository)
                    // What the screens remember is of this visit, saved state included.
                    is Stage.Inside -> key(stateKey(now)) { WorkspaceScreen(repository, now) }
                }
            }
        }
    }
}

@Composable
private fun Waiting() {
    Box(Modifier.fillMaxSize(), Alignment.Center) { CircularProgressIndicator() }
}
