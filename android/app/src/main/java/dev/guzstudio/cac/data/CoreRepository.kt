package dev.guzstudio.cac.data

import android.content.Context
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.ProcessLifecycleOwner
import dev.guzstudio.cac.BuildConfig
import dev.guzstudio.cac.calls.LiveKitCallEngine
import dev.guzstudio.cac.core.CacCore
import dev.guzstudio.cac.core.CacException
import dev.guzstudio.cac.core.Changed
import dev.guzstudio.cac.core.CoreListener
import dev.guzstudio.cac.core.MobileConfig
import dev.guzstudio.cac.core.TaskView
import dev.guzstudio.cac.core.connectionNeedsNotice
import dev.guzstudio.cac.core.forgetStoredSession
import dev.guzstudio.cac.core.text
import dev.guzstudio.cac.core.Workspace as CoreWorkspace
import dev.guzstudio.cac.ui.sharedFiles
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.flowOn
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.cac_core.ConnectionState
import uniffi.cac_core.Gate
import uniffi.cac_core.Locale
import uniffi.cac_core.MyWorkState
import uniffi.cac_core.OrgsState
import uniffi.cac_core.ServerEvent
import uniffi.cac_core.Session
import uniffi.cac_core.TreeState

/**
 * The one core of the process and its state as flows. It outlives every
 * screen: a rotation finds all of this where it was.
 */
class CoreRepository(context: Context) {
    private val application = context.applicationContext
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
    private val started = CompletableDeferred<CacCore>()
    private val notices = MutableStateFlow(0L)
    private val current = MutableStateFlow<CoreWorkspace?>(null)
    private val opened = MutableStateFlow<ULong?>(null)
    private val locked = MutableStateFlow(false)
    private val retries = Channel<Unit>(Channel.CONFLATED)

    val stage: StateFlow<Stage> = combine(current, opened, locked) { now, opened, locked ->
        if (locked) Stage.Locked else now?.let { stageOf(it, opened) } ?: Stage.Starting
    }
        .stateIn(scope, SharingStarted.Eagerly, Stage.Starting)

    /** The «no connection» notice. */
    val disconnected: StateFlow<Boolean> = current.map { now -> now != null && connectionNeedsNotice(now.connection) }
        .stateIn(scope, SharingStarted.Eagerly, false)

    suspend fun core(): CacCore = started.await()

    /** The core, once it has started: screens only exist after that. */
    @OptIn(ExperimentalCoroutinesApi::class)
    val coreNow: CacCore? get() = if (started.isCompleted) started.getCompleted() else null

    val calls = LiveKitCallEngine(application, { coreNow?.callEngineEvent(it) }, { coreNow?.callRoomMetadata(it) })

    /** A number that goes up with every notice of the core: what was read is read again. */
    val ticks: StateFlow<Long> get() = notices

    /** The open task, read again on every notice of the core. */
    fun task(locale: Locale): Flow<TaskView> = notices.map { core().taskView(locale) }.flowOn(Dispatchers.Default)

    /** For what must outlive the screen that asked for it. */
    fun launch(action: suspend CacCore.() -> Unit) {
        scope.launch { core().action() }
    }

    /** From [Stage.Locked]: try to read the saved session again. */
    fun retryStart() {
        retries.trySend(Unit)
    }

    /** From [Stage.Locked], only when the person asks: the unreadable session is deleted and they sign in. */
    fun signInAgain() {
        scope.launch(Dispatchers.IO) {
            try {
                forgetStoredSession(KeystoreStorage(application))
            } catch (_: CacException.Storage) {
                // Sigue sin poderse: la pantalla se queda como está.
            }
            retries.trySend(Unit)
        }
    }

    /** A session that cannot be read is not «signed out»: it waits, untouched. */
    private suspend fun openCore(): CacCore {
        while (true) {
            try {
                val core = CacCore(MobileConfig(BuildConfig.CAC_URL, BuildConfig.ALLOW_PLAIN_HTTP), KeystoreStorage(application), listener)
                locked.value = false
                return core
            } catch (_: CacException.Storage) {
                locked.value = true
                retries.receive()
            }
        }
    }

    /** For a screen of someone already in, where the core has long started. */
    @OptIn(ExperimentalCoroutinesApi::class)
    fun coreNow(): CacCore = started.getCompleted()

    /** Grows with every notice of the core: a screen that paints something of its own reads it again. */
    val changes: StateFlow<Long> = notices.asStateFlow()

    /**
     * Runs on the process, not on a screen: what is being sent finishes and is
     * seen although whoever tapped is gone. [work] handles its own failures.
     */
    fun act(work: suspend (CacCore) -> Unit): Job = scope.launch {
        try {
            work(core())
        } finally {
            notices.update { it + 1 }
        }
    }

    val groups = GroupActions(this)

    /** With the app in view and someone in, the workspace is open; in the background the stream stops. */
    private suspend fun followTheApp(core: CacCore) {
        val visible = ProcessLifecycleOwner.get().lifecycle.currentStateFlow.map { it.isAtLeast(Lifecycle.State.STARTED) }
        // By visit: the session also «changes» on every renewed token.
        val visit = current.map { now -> now?.takeIf { it.gate == Gate.OPEN }?.visit }
        combine(visible, visit) { isVisible, visit -> isVisible to visit }.distinctUntilChanged().collectLatest { (isVisible, visit) ->
            when {
                visit == null -> Unit
                isVisible -> {
                    core.openWorkspace()
                    opened.value = visit
                }
                else -> core.stopStream()
            }
        }
    }

    /** Files handed to other apps belong to who downloaded them: gone when they leave, and at the next start. */
    private suspend fun forgetFiles() {
        current.map { it?.visit }.distinctUntilChanged().collect { withContext(Dispatchers.IO) { sharedFiles(application).deleteRecursively() } }
    }

    /**
     * The core's notices, which arrive on its threads and can overtake each
     * other. What they carry is not used: a notice only says «read again», and
     * one coroutine reads everything at once.
     */
    private val listener = object : CoreListener {
        private fun changed() = notices.update { it + 1 }
        override fun sessionChanged(session: Session?) = changed()
        override fun orgsChanged(state: OrgsState) = changed()
        override fun treeChanged(state: TreeState) = changed()
        override fun myWorkChanged(state: MyWorkState) = changed()
        override fun connectionChanged(state: ConnectionState) = changed()
        override fun changed(what: Changed) = changed()
        override fun serverEvent(event: ServerEvent) = Unit
    }

    init {
        // Off the main thread: it loads the library and reads the Keystore.
        scope.launch(Dispatchers.IO) {
            val core = openCore()
            // Parses the catalogs here and not in the first frame.
            text(Locale.EN, "common:misc.signIn")
            core.setCallEngine(calls)
            started.complete(core)
            launch { notices.collect { current.value = core.workspace() } }
            launch { forgetFiles() }
            followTheApp(core)
        }
    }
}
