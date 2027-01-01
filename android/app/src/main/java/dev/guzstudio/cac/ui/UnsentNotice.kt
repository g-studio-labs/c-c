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
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import dev.guzstudio.cac.R
import dev.guzstudio.cac.core.LinkTarget
import dev.guzstudio.cac.data.CoreRepository
import kotlinx.coroutines.launch
import uniffi.cac_core.Conversation
import uniffi.cac_core.ThreadLink

/** The address of a conversation inside cac. */
internal fun linkTo(conversation: Conversation) = when (conversation) {
    is Conversation.Channel -> "/chat?space=${conversation.spaceId}"
    is Conversation.Direct -> "/dm?c=${conversation.conversationId}"
}

/**
 * Puts that conversation in front, changing first to its organization if it is
 * of another one: [follow] finds out which. `false` if it did not get there.
 * [front] goes first because it needs no network, which may be why it was not sent.
 */
internal suspend fun reach(conversation: Conversation, front: (Conversation) -> Boolean, follow: suspend (String) -> LinkTarget) =
    front(conversation) || follow(linkTo(conversation)).link is ThreadLink.Place

/**
 * A comment or a message that did not arrive, said wherever the person went.
 * Not where it was written ([reading]), which says it next to the box. Closing
 * it hides it here; that place keeps saying it.
 */
@Composable
internal fun UnsentNotice(repository: CoreRepository, reading: Route?) {
    val texts = LocalTexts.current
    val navigator = LocalNavigator.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val tick = repository.ticks()
    val unsent by produceState(emptyList<Triple<Route, String, String>>(), tick) {
        val core = repository.core()
        value = core.unsentComments().map { Triple(Route.Task(it), "work:requests.openTask", "common:last.couldNotSend") } +
            // A message still listed may have arrived: the composer says the same.
            core.unsentMessages().map { Triple(routeTo(it), "notifications:quick.open", "common:last.sentUnknown") }
    }
    var closed by rememberSaveable { mutableStateOf(emptyList<String>()) }
    // Sent again, it is news again.
    val hidden = closed.filter { key -> unsent.any { it.first.toString() == key } }
    if (hidden != closed) closed = hidden
    val (place, open, said) = unsent.firstOrNull { it.first != reading && it.first.toString() !in hidden } ?: return
    val error = MaterialTheme.colorScheme.error
    Row(
        Modifier.fillMaxWidth().background(MaterialTheme.colorScheme.errorContainer).padding(start = 16.dp).semantics { liveRegion = LiveRegionMode.Polite },
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(texts[said], Modifier.weight(1f), error, style = MaterialTheme.typography.bodyMedium)
        TextButton({
            if (place !is Route.Conversation) return@TextButton navigator.open(place)
            scope.launch {
                val core = repository.core()
                if (reach(conversationOf(place), core::frontConversation, core::followMessageLink)) navigator.open(place) else notHere(context, texts)
            }
        }) { Text(texts[open]) }
        IconButton({ closed = hidden + place.toString() }) { Icon(painterResource(R.drawable.ic_close), texts["work:board.filter.clear"], Modifier.size(18.dp), error) }
    }
}
