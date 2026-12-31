package dev.guzstudio.cac.ui

import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.Saver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import java.io.Serializable
import kotlinx.coroutines.delay

/**
 * A screen over the tabs: it takes the whole window, the tab bar included.
 * A new one is another subclass here and another branch where [NavigationHost]
 * is used; its values must be serializable, since the stack survives rotation
 * and the process being killed.
 */
sealed interface Route : Serializable {
    /** The detail of a task, by id or by the ref people write (`proteus-12`). */
    data class Task(val id: String) : Route

    /** «All my work», folded by space. [search]: with the keyboard on the search field. */
    data class AllWork(val search: Boolean = false) : Route

    /** «Mi PC»: the conversation with the sessions of the person's computer. */
    data object MyPc : Route

    /** The voice rooms one can join. */
    data object Calls : Route

    /** The call one is in. */
    data object Call : Route

    /** A channel (`space`) or a direct conversation (`dm`). */
    data class Conversation(val kind: String, val id: String) : Route

    /** One's own account. */
    data object Account : Route {
        private fun readResolve(): Any = Account
    }

    /** The organization one looks at: people and invitations. */
    data object Org : Route {
        private fun readResolve(): Any = Org
    }

    /** The personal notes: their tree, or the one that is open in the core. */
    data object Notes : Route {
        private fun readResolve(): Any = Notes
    }

    /** The bell. */
    data object Inbox : Route {
        private fun readResolve(): Any = Inbox
    }

    /** What agents are waiting for from a person. */
    data object Requests : Route {
        private fun readResolve(): Any = Requests
    }

    /** The documentation: its tree, or the document that is open in the core. */
    data object Docs : Route {
        private fun readResolve(): Any = Docs
    }
}

/** The one way to move between screens. */
@Stable
class Navigator(initial: List<Route>) {
    var stack by mutableStateOf(initial)
        private set

    fun open(route: Route) {
        if (stack.lastOrNull() != route) stack = stack + route
    }

    fun back() {
        stack = stack.dropLast(1)
    }

    /** What was there is gone (a deleted task): leave it, wherever it is in the stack. */
    fun close(route: Route) {
        stack = stack - route
    }
}

val LocalNavigator = staticCompositionLocalOf<Navigator> { error("no navigator provided") }

@Composable
fun rememberNavigator(): Navigator =
    rememberSaveable(saver = Saver<Navigator, ArrayList<Route>>(save = { ArrayList(it.stack) }, restore = { Navigator(it) })) { Navigator(emptyList()) }

/**
 * [home] is the tabs; [screen] paints a route on top. What each level remembers
 * (the scroll of a list, a field) is kept while something covers it, and
 * dropped when it is left.
 */
@Composable
fun NavigationHost(navigator: Navigator, home: @Composable () -> Unit, modifier: Modifier = Modifier, screen: @Composable (Route) -> Unit) {
    val saved = rememberSaveableStateHolder()
    BackHandler(navigator.stack.isNotEmpty(), navigator::back)
    AnimatedContent(
        targetState = navigator.stack,
        modifier = modifier,
        contentKey = { levelKey(it) },
        transitionSpec = {
            val deeper = targetState.size > initialState.size
            val side = if (deeper) 1 else -1
            (slideInHorizontally(tween(220)) { side * it / 4 } + fadeIn(tween(220)) togetherWith
                slideOutHorizontally(tween(220)) { -side * it / 4 } + fadeOut(tween(120))).apply { targetContentZIndex = if (deeper) 1f else -1f }
        },
        label = "route",
    ) { stack ->
        val key = levelKey(stack)
        saved.SaveableStateProvider(key) {
            Box(Modifier.fillMaxSize().background(MaterialTheme.colorScheme.background)) {
                val top = stack.lastOrNull()
                if (top == null) home() else screen(top)
            }
        }
    }
    // Leaving a level forgets it: the next time it is opened, it starts over.
    Forget(navigator.stack, saved::removeState)
}

private fun levelKey(stack: List<Route>): String = "${stack.size}:${stack.lastOrNull() ?: "home"}"

@Composable
private fun Forget(stack: List<Route>, remove: (Any) -> Unit) {
    var before by remember { mutableStateOf(stack) }
    LaunchedEffect(stack) {
        if (stack.size < before.size) {
            // After the way out has been drawn.
            delay(300)
            (stack.size + 1..before.size).forEach { remove(levelKey(before.subList(0, it))) }
        }
        before = stack
    }
}
