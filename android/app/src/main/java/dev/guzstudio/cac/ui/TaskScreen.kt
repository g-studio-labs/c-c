package dev.guzstudio.cac.ui

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.unit.dp
import dev.guzstudio.cac.R
import dev.guzstudio.cac.data.CoreRepository
import dev.guzstudio.cac.data.Stage

/** The detail of a task; it arrives in the next commit. */
@Composable
fun TaskScreen(repository: CoreRepository, stage: Stage.Ready, written: String) {
    val navigator = LocalNavigator.current
    Column(Modifier.fillMaxSize()) {
        IconButton(navigator::back, Modifier.padding(4.dp)) {
            Icon(painterResource(R.drawable.ic_back), LocalTexts.current.resource(R.string.back), Modifier.size(22.dp))
        }
    }
}
