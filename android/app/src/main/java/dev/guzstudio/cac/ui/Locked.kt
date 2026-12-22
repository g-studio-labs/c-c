package dev.guzstudio.cac.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp

@Composable
internal fun LockedScreen(retry: () -> Unit, signInAgain: () -> Unit) {
    val texts = LocalTexts.current
    Column(
        Modifier.fillMaxSize().padding(24.dp),
        Arrangement.spacedBy(16.dp, Alignment.CenterVertically),
        Alignment.CenterHorizontally,
    ) {
        Text(texts["common:misc.sessionUnreadable"], textAlign = TextAlign.Center)
        PrimaryButton(texts["nav:updater.retry"], onClick = retry)
        TextButton(onClick = signInAgain) { Text(texts["common:misc.signInAgain"]) }
    }
}
