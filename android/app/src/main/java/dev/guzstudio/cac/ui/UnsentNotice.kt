package dev.guzstudio.cac.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import dev.guzstudio.cac.R
import dev.guzstudio.cac.data.CoreRepository

/**
 * A comment that did not arrive, said wherever the person went. Not on the task
 * itself ([reading]), which says it next to the box. Closing it hides it here;
 * the task keeps saying it.
 */
@Composable
internal fun UnsentNotice(repository: CoreRepository, reading: String?) {
    val texts = LocalTexts.current
    val navigator = LocalNavigator.current
    val tick = repository.ticks()
    val unsent by produceState(emptyList<String>(), tick) { value = repository.core().unsentComments() }
    var closed by rememberSaveable { mutableStateOf(emptyList<String>()) }
    // Sent again, it is news again.
    val hidden = closed.filter { it in unsent }
    if (hidden != closed) closed = hidden
    val task = unsent.firstOrNull { it != reading && it !in hidden } ?: return
    val error = MaterialTheme.colorScheme.error
    Row(
        Modifier.fillMaxWidth().background(MaterialTheme.colorScheme.errorContainer).padding(start = 16.dp).semantics { liveRegion = LiveRegionMode.Polite },
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(texts["common:last.couldNotSend"], Modifier.weight(1f), error, style = MaterialTheme.typography.bodyMedium)
        TextButton({ navigator.open(Route.Task(task)) }) { Text(texts["work:requests.openTask"]) }
        IconButton({ closed = hidden + task }) { Icon(painterResource(R.drawable.ic_close), texts["work:board.filter.clear"], Modifier.size(18.dp), error) }
    }
}
