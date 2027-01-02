package dev.guzstudio.cac

import androidx.test.ext.junit.runners.AndroidJUnit4
import dev.guzstudio.cac.core.CacCore
import dev.guzstudio.cac.core.CacException
import dev.guzstudio.cac.core.Changed
import dev.guzstudio.cac.core.CoreListener
import dev.guzstudio.cac.core.MobileConfig
import dev.guzstudio.cac.core.SecureStorage
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import uniffi.cac_core.ConnectionState
import uniffi.cac_core.Gate
import uniffi.cac_core.MyWorkState
import uniffi.cac_core.OrgsState
import uniffi.cac_core.ServerEvent
import uniffi.cac_core.Session
import uniffi.cac_core.TreeState
import uniffi.cac_core.WorkLens

/** The real crossing, Kotlin exceptions included: the Rust tests can only imitate it. */
@RunWith(AndroidJUnit4::class)
class ThrowingListenerTest {
    private class Memory(session: String?) : SecureStorage {
        private val values = java.util.concurrent.ConcurrentHashMap<String, String>().apply { session?.let { put("session", it) } }
        override fun get(key: String): String? = values[key]
        override fun set(key: String, value: String) { values[key] = value }
        override fun remove(key: String) { values.remove(key) }
    }

    private class Throwing(private val heard: CountDownLatch) : CoreListener {
        private fun fail(): Nothing { heard.countDown(); throw IllegalStateException("on purpose") }
        override fun sessionChanged(session: Session?) = fail()
        override fun orgsChanged(state: OrgsState) = fail()
        override fun treeChanged(state: TreeState) = fail()
        override fun myWorkChanged(state: MyWorkState) = fail()
        override fun connectionChanged(state: ConnectionState) = fail()
        override fun changed(what: Changed) = fail()
        override fun serverEvent(event: ServerEvent) = fail()
    }

    private val nowhere = MobileConfig("http://127.0.0.1:9", allowPlainHttp = true)
    private val held = """{"session":{"id":"u1","username":"ana"},"accessToken":"a","refreshToken":"r"}"""

    /** From a thread without a runtime, with everything the core says answered by an exception. */
    @Test
    fun theCoreGoesOnWhenTheListenerThrows() = runBlocking {
        val heard = CountDownLatch(6)
        val core = CacCore(nowhere, Memory(held), Throwing(heard))
        core.startStream()
        core.showLens(WorkLens.WATCHING)
        assertTrue(heard.await(20, TimeUnit.SECONDS))
        assertEquals(WorkLens.WATCHING, core.myWork().lens)
        core.logout()
        assertEquals(Gate.SIGN_IN, core.gate())
        core.close()
    }

    @Test
    fun aStoreThatThrowsIsNobodySignedIn() {
        val broken = object : SecureStorage {
            override fun get(key: String): String? = error("locked")
            override fun set(key: String, value: String) = error("locked")
            override fun remove(key: String) = error("locked")
        }
        CacCore(nowhere, broken, Throwing(CountDownLatch(1))).use { assertEquals(Gate.SIGN_IN, it.gate()) }
    }

    @Test
    fun aFailureArrivesAsAnExceptionWithItsKind() = runBlocking {
        val core = CacCore(nowhere, Memory(null), Throwing(CountDownLatch(1)))
        val error = runCatching { core.login("ana", "password-1") }.exceptionOrNull()
        assertTrue("$error", error is CacException.Network)
        core.close()
    }
}
