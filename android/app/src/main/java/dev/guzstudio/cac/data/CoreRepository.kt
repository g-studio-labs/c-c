package dev.guzstudio.cac.data

import android.content.Context
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.ProcessLifecycleOwner
import dev.guzstudio.cac.BuildConfig
import dev.guzstudio.cac.core.CacCore
import dev.guzstudio.cac.core.CoreListener
import dev.guzstudio.cac.core.MobileConfig
import dev.guzstudio.cac.core.connectionNeedsNotice
import dev.guzstudio.cac.core.text
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import uniffi.cac_core.ConnectionState
import uniffi.cac_core.Gate
import uniffi.cac_core.Locale
import uniffi.cac_core.MyWorkState
import uniffi.cac_core.OrgsState
import uniffi.cac_core.ServerEvent
import uniffi.cac_core.Session
import uniffi.cac_core.TreeState

/** Who is signed in and how far they get. `null` while the core starts. */
data class Access(val gate: Gate, val session: Session?)

/**
 * The one core of the process and its state as flows. It outlives every
 * screen: a rotation finds all of this where it was.
 */
class CoreRepository(context: Context) {
    private val application = context.applicationContext
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
    private val started = CompletableDeferred<CacCore>()

    private val sessionMirror = Mirror { Access(it.gate(), it.session()) }
    private val orgsMirror = Mirror { it.orgs() }
    private val myWorkMirror = Mirror { it.myWork() }
    private val treeMirror = Mirror { it.tree() }
    private val disconnectedMirror = Mirror { connectionNeedsNotice(it.connection()) }
    private val _opened = MutableStateFlow<String?>(null)

    val access: StateFlow<Access?> = sessionMirror.state
    val orgs: StateFlow<OrgsState?> = orgsMirror.state
    val myWork: StateFlow<MyWorkState?> = myWorkMirror.state
    val tree: StateFlow<TreeState?> = treeMirror.state

    /** The «no connection» notice. */
    val disconnected: StateFlow<Boolean?> = disconnectedMirror.state

    /** Whose workspace has been loaded once. Until it is this person's, what the flows hold may be the previous one's. */
    val opened: StateFlow<String?> = _opened.asStateFlow()

    suspend fun core(): CacCore = started.await()

    /** With the app in view and someone in, the workspace is open; in the background the stream stops. */
    private suspend fun followTheApp(core: CacCore) {
        val visible = ProcessLifecycleOwner.get().lifecycle.currentStateFlow.map { it.isAtLeast(Lifecycle.State.STARTED) }
        // By id: the session also «changes» on every renewed token.
        val person = access.map { access -> access?.takeIf { it.gate == Gate.OPEN }?.session?.id }
        combine(visible, person) { isVisible, id -> isVisible to id }.distinctUntilChanged().collectLatest { (isVisible, id) ->
            when {
                id == null -> _opened.value = null
                isVisible -> {
                    core.openWorkspace()
                    _opened.value = id
                }
                else -> core.stopStream()
            }
        }
    }

    /**
     * The core's notices, which arrive on its threads.
     *
     * The state they carry is not used: two threads can deliver theirs in the
     * wrong order, and painting the older one last leaves a list «loading» for
     * good. A notice only says «read again», and one coroutine per flow reads.
     */
    private val listener = object : CoreListener {
        override fun sessionChanged(session: Session?) = sessionMirror.changed()
        override fun orgsChanged(state: OrgsState) = orgsMirror.changed()
        override fun treeChanged(state: TreeState) = treeMirror.changed()
        override fun myWorkChanged(state: MyWorkState) = myWorkMirror.changed()
        override fun connectionChanged(state: ConnectionState) = disconnectedMirror.changed()
        override fun serverEvent(event: ServerEvent) = Unit
    }

    init {
        // Off the main thread: it loads the library and reads the Keystore.
        scope.launch(Dispatchers.IO) {
            val core = CacCore(MobileConfig(BuildConfig.CAC_URL, BuildConfig.ALLOW_PLAIN_HTTP), KeystoreStorage(application), listener)
            // Parses the catalogs here and not in the first frame.
            text(Locale.EN, "common:misc.signIn")
            started.complete(core)
            for (mirror in listOf(orgsMirror, myWorkMirror, treeMirror, disconnectedMirror, sessionMirror)) {
                launch { mirror.follow(core) }
            }
            followTheApp(core)
        }
    }
}

/** One piece of the core's state as a flow; `null` until the core is up. */
private class Mirror<T : Any>(private val read: (CacCore) -> T) {
    private val notices = MutableStateFlow(0L)
    private val current = MutableStateFlow<T?>(null)
    val state: StateFlow<T?> = current.asStateFlow()

    fun changed() = notices.update { it + 1 }

    suspend fun follow(core: CacCore): Nothing = notices.collect { current.value = read(core) }
}
