package dev.guzstudio.cac.ui

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Surface
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.guzstudio.cac.core.pickLocale
import dev.guzstudio.cac.data.CoreRepository
import uniffi.cac_core.Gate

@Composable
fun CacApp(repository: CoreRepository) {
    CacTheme {
        Surface(Modifier.fillMaxSize()) {
            val access by repository.access.collectAsStateWithLifecycle()
            val current = access
            if (current == null) {
                Box(Modifier.fillMaxSize(), Alignment.Center) { CircularProgressIndicator() }
                return@Surface
            }
            val context = LocalContext.current
            val configuration = LocalConfiguration.current
            val preferred = current.session?.locale
            val texts = remember(configuration, preferred) {
                Texts(context, pickLocale(preferred, configuration.locales[0]?.toLanguageTag()))
            }
            CompositionLocalProvider(LocalTexts provides texts) {
                when (current.gate) {
                    Gate.SIGN_IN -> SignInScreen(repository)
                    Gate.NEW_PASSWORD -> NewPasswordScreen(repository)
                    Gate.OPEN -> current.session?.let { WorkspaceScreen(repository, it) }
                }
            }
        }
    }
}
