package dev.guzstudio.cac

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import dev.guzstudio.cac.data.KeystoreStorage
import java.io.File
import java.security.UnrecoverableKeyException
import java.util.UUID
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class KeystoreStorageTest {
    private val directory = File(InstrumentationRegistry.getInstrumentation().targetContext.noBackupFilesDir, "test-${UUID.randomUUID()}")
    private fun storage() = KeystoreStorage(directory, alias = "cac-test")

    @After
    fun clean() {
        directory.deleteRecursively()
    }

    /** Catches: a value that does not survive closing the app, and one written in the clear. */
    @Test
    fun aValueComesBackAndIsNotReadableOnDisk() {
        assertNull(storage().get("session"))
        storage().set("session", "refresh-secret-ñ")
        assertEquals("refresh-secret-ñ", storage().get("session"))
        val files = directory.listFiles()!!
        assertEquals(1, files.size)
        assertFalse(String(files[0].readBytes(), Charsets.ISO_8859_1).contains("refresh-secret"))
    }

    /** Catches: signing out and leaving the token behind. */
    @Test
    fun removingLeavesNothing() {
        storage().set("session", "value")
        storage().remove("session")
        assertNull(storage().get("session"))
        assertTrue(directory.listFiles()!!.isEmpty())
    }

    /** Catches: a damaged file closing the app at every start. */
    @Test
    fun aDamagedValueIsForgotten() {
        for (damage in listOf<(ByteArray) -> ByteArray>({ it.copyOf(4) }, { it.apply { this[size - 1] = (this[size - 1] + 1).toByte() } })) {
            storage().set("session", "value")
            val file = directory.listFiles()!!.single()
            file.writeBytes(damage(file.readBytes()))
            assertNull(storage().get("session"))
        }
    }

    /** Catches: a key that fails to load blocking every session from then on, and one dropped because the Keystore was busy once. */
    @Test
    fun anUnreadableKeyIsReplacedAndABusyOneIsNot() {
        storage().set("session", "before")
        var failures = 1
        val shaky = KeystoreStorage(directory, "cac-test") { store, name ->
            if (failures > 0) { failures -= 1; throw UnrecoverableKeyException("on purpose") }
            store.getKey(name, null)
        }
        assertEquals("before", shaky.get("session"))

        failures = 2
        assertNull(shaky.get("session"))
        shaky.set("session", "after")
        assertEquals("after", storage().get("session"))
    }

    /** Catches: losing the session when Android 8 to 10 died between keeping the old copy and writing the new one. */
    @Test
    fun theCopyOfAnInterruptedWriteIsRead() {
        storage().set("session", "value")
        val file = directory.listFiles()!!.single()
        assertTrue(file.renameTo(File(file.path + ".bak")))
        assertEquals("value", storage().get("session"))
    }
}
