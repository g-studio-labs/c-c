package dev.guzstudio.cac

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import dev.guzstudio.cac.data.KeystoreStorage
import java.io.File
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
}
