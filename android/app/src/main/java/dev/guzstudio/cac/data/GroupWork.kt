package dev.guzstudio.cac.data

import dev.guzstudio.cac.core.CacCore
import dev.guzstudio.cac.core.CacException
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import uniffi.cac_core.Conversation

enum class GroupChange { ADD, REMOVE, RENAME, LEAVE }

/** A change asked for in a group, and how it went. [who] was to be taken out. */
data class GroupTask(val change: GroupChange, val who: String? = null, val done: Boolean = false, val error: CacException? = null) {
    val running get() = !done && error == null
}

/** A group being created. What was written stays, in case it fails with its form closed. */
data class NewGroup(val name: String, val people: Map<String, String>, val made: Conversation? = null, val error: CacException? = null) {
    val running get() = made == null && error == null
}

/** A failure that nothing in front is saying. */
sealed interface UnsaidGroup {
    data class Creating(val group: NewGroup) : UnsaidGroup

    data class Changing(val conversationId: String, val task: GroupTask) : UnsaidGroup
}

/**
 * What one visit has asked of its groups. It is kept here and not in a screen:
 * the core finishes what it was asked although the screen that asked is gone.
 */
data class GroupWork(
    val visit: ULong? = null,
    val creating: NewGroup? = null,
    val changes: Map<String, GroupTask> = emptyMap(),
    /** The form of a new group is in front and says how it goes. */
    val formOpen: Boolean = false,
) {
    /** What there is for that visit: never what another person asked for. */
    fun of(visit: ULong) = if (this.visit == visit) this else GroupWork(visit)

    /** `null` if there is one being created already. */
    fun create(visit: ULong, name: String, people: Map<String, String>): GroupWork? {
        val now = of(visit)
        return if (now.creating?.running == true) null else now.copy(creating = NewGroup(name, people))
    }

    fun created(visit: ULong, made: Conversation?, error: CacException?) =
        if (this.visit != visit || creating == null) this else copy(creating = creating.copy(made = made, error = error))

    /** `null` if something is being changed in that group already. */
    fun change(visit: ULong, id: String, change: GroupChange, who: String?): GroupWork? {
        val now = of(visit)
        return if (now.changes[id]?.running == true) null else now.copy(changes = now.changes + (id to GroupTask(change, who)))
    }

    fun changed(visit: ULong, id: String, error: CacException?): GroupWork {
        val task = changes[id]
        return if (this.visit != visit || task == null) this else copy(changes = changes + (id to task.copy(done = error == null, error = error)))
    }

    /** Said or acted on. What is still running stays, and a group left until its screen is [closed]. */
    fun forget(id: String) = if (changes[id]?.running == true || leaving(id)) this else closed(id)

    fun closed(id: String) = copy(changes = changes - id)

    fun forgetNew() = if (creating?.running == true) this else copy(creating = null)

    fun leaving(id: String) = changes[id]?.let { it.change == GroupChange.LEAVE && it.error == null } == true

    /** The groups already left, whose screens have to go. */
    val left: List<String> get() = changes.filterValues { it.change == GroupChange.LEAVE && it.done }.keys.toList()

    /** [reading]: the conversation in front, which says its own. */
    fun unsaid(reading: String?): UnsaidGroup? {
        changes.entries.firstOrNull { (id, task) -> task.error != null && id != reading }?.let { (id, task) -> return UnsaidGroup.Changing(id, task) }
        return creating?.takeIf { it.error != null && !formOpen }?.let(UnsaidGroup::Creating)
    }
}

/** Creates and changes groups on the process: see [GroupWork]. */
class GroupActions(private val repository: CoreRepository) {
    private val state = MutableStateFlow(GroupWork())
    val work: StateFlow<GroupWork> = state.asStateFlow()

    /** [people]: the name of each, by id. */
    fun create(visit: ULong, name: String, people: Map<String, String>) {
        if (!begin { it.create(visit, name, people) }) return
        repository.act { core ->
            var made: Conversation? = null
            val error = failure { made = core.createGroup(name, people.keys.toList()) }
            state.update { it.created(visit, made, error) }
        }
    }

    fun change(visit: ULong, id: String, change: GroupChange, who: String? = null, work: suspend (CacCore) -> Unit) {
        if (!begin { it.change(visit, id, change, who) }) return
        repository.act { core ->
            val error = failure { work(core) }
            state.update { it.changed(visit, id, error) }
        }
    }

    fun forget(id: String) = state.update { it.forget(id) }

    fun closed(id: String) = state.update { it.closed(id) }

    fun forgetNew() = state.update { it.forgetNew() }

    fun formOpen(visit: ULong, open: Boolean) = state.update { it.of(visit).copy(formOpen = open) }

    private fun begin(next: (GroupWork) -> GroupWork?): Boolean {
        while (true) {
            val now = state.value
            if (state.compareAndSet(now, next(now) ?: return false)) return true
        }
    }

    private suspend fun failure(work: suspend () -> Unit): CacException? = try {
        work()
        null
    } catch (error: CacException) {
        error
    }
}
