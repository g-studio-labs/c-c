package dev.guzstudio.cac.ui

import androidx.activity.compose.BackHandler
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.runtime.rememberCoroutineScope
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.guzstudio.cac.core.DocView
import dev.guzstudio.cac.data.CoreRepository
import dev.guzstudio.cac.data.Stage
import kotlinx.coroutines.launch

/** A number that changes with every notice of the core: what was read is read again. */
@Composable
internal fun CoreRepository.ticks(): Long {
    val tick by ticks.collectAsStateWithLifecycle()
    return tick
}

/** Documentation: the tree, or the document that is open. */
@Composable
internal fun DocsScreen(repository: CoreRepository, stage: Stage.Ready, onClose: () -> Unit) {
    val texts = LocalTexts.current
    val scope = rememberCoroutineScope()
    val tick = repository.ticks()
    val view by produceState<DocView?>(null, tick, texts.locale, stage.visit) {
        // One of another visit is of another person.
        value = repository.core().docView(texts.locale).takeIf { it.visit == stage.visit }
    }
    val open = view?.takeIf { it.target != null }

    fun back() {
        scope.launch {
            val core = repository.core()
            when {
                open == null -> onClose()
                open.onPage -> core.closeDocPage()
                else -> core.closeDoc()
            }
        }
    }
    BackHandler { back() }
    // Nobody tells that a document changed: it is asked again on coming back.
    LifecycleEventEffect(Lifecycle.Event.ON_RESUME) { scope.launch { repository.core().refreshDoc() } }

    if (open == null) DocsHome(repository, stage, ::back) else DocReader(repository, open, ::back)
}
