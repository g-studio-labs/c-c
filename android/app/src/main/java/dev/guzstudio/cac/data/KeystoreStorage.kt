package dev.guzstudio.cac.data

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyPermanentlyInvalidatedException
import android.security.keystore.KeyProperties
import android.util.AtomicFile
import android.util.Base64
import dev.guzstudio.cac.core.HostException
import dev.guzstudio.cac.core.SecureStorage
import java.io.File
import java.io.FileNotFoundException
import java.security.Key
import java.security.KeyStore
import java.security.UnrecoverableKeyException
import javax.crypto.AEADBadTagException
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * What the core remembers between starts, the session's tokens included: one
 * file per key, encrypted with a key that never leaves the Keystore.
 *
 * The files live in `noBackupFilesDir`: a backup restored on another phone
 * would bring a refresh token already spent, and the server takes that for theft.
 */
class KeystoreStorage(
    private val directory: File,
    private val alias: String = "cac-core",
    private val readKey: (KeyStore, String) -> Key? = { store, name -> store.getKey(name, null) },
) : SecureStorage {
    constructor(context: Context) : this(File(context.noBackupFilesDir, "core"))

    private val keyStore = KeyStore.getInstance(PROVIDER).apply { load(null) }

    @Synchronized
    override fun get(key: String): String? = guarded {
        val file = file(key)
        // Asking `exists` first would miss the `.bak` that Android 8 to 10
        // leave when they die halfway through a write; `readFully` restores it.
        val bytes = try {
            file.readFully()
        } catch (_: FileNotFoundException) {
            return@guarded null
        }
        try {
            val cipher = Cipher.getInstance(TRANSFORMATION)
            cipher.init(Cipher.DECRYPT_MODE, secret(), GCMParameterSpec(TAG_BITS, bytes, 0, IV_BYTES))
            cipher.updateAAD(key.toByteArray())
            String(cipher.doFinal(bytes, IV_BYTES, bytes.size - IV_BYTES))
        } catch (_: AEADBadTagException) {
            forget(file)
        } catch (_: KeyPermanentlyInvalidatedException) {
            forget(file)
        } catch (_: IllegalArgumentException) {
            forget(file)
        }
    }

    /** `finishWrite` syncs to disk before renaming: when this returns, the value survives a crash. */
    @Synchronized
    override fun set(key: String, value: String) = guarded {
        val cipher = Cipher.getInstance(TRANSFORMATION)
        try {
            cipher.init(Cipher.ENCRYPT_MODE, secret())
        } catch (_: KeyPermanentlyInvalidatedException) {
            keyStore.deleteEntry(alias)
            cipher.init(Cipher.ENCRYPT_MODE, secret())
        }
        cipher.updateAAD(key.toByteArray())
        val sealed = cipher.iv + cipher.doFinal(value.toByteArray())
        directory.mkdirs()
        val file = file(key)
        val stream = file.startWrite()
        try {
            stream.write(sealed)
            file.finishWrite(stream)
        } catch (error: Exception) {
            file.failWrite(stream)
            throw error
        }
    }

    @Synchronized
    override fun remove(key: String) = guarded { file(key).delete() }

    /** Unreadable for good: whoever was signed in signs in again. */
    private fun forget(file: AtomicFile): String? {
        file.delete()
        return null
    }

    private fun file(key: String) =
        AtomicFile(File(directory, Base64.encodeToString(key.toByteArray(), Base64.URL_SAFE or Base64.NO_WRAP or Base64.NO_PADDING)))

    /**
     * A key that cannot be read any more is replaced. What it sealed is lost
     * and that person signs in again, once: with the broken key in place no
     * session could be stored, and it would be on every start.
     */
    private fun secret(): SecretKey {
        val held = try {
            readKey(keyStore, alias)
        } catch (_: UnrecoverableKeyException) {
            // The Keystore says the same when it was only busy: ask twice.
            try {
                readKey(keyStore, alias)
            } catch (_: UnrecoverableKeyException) {
                keyStore.deleteEntry(alias)
                null
            }
        }
        (held as SecretKey?)?.let { return it }
        val spec = KeyGenParameterSpec.Builder(alias, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
            .setKeySize(256)
            .build()
        return KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, PROVIDER).run {
            init(spec)
            generateKey()
        }
    }

    /** Only the kind of failure goes out: its text could end up on a screen. */
    private inline fun <T> guarded(work: () -> T): T = try {
        work()
    } catch (error: Exception) {
        throw HostException.Failed(error.javaClass.simpleName)
    }

    private companion object {
        const val PROVIDER = "AndroidKeyStore"
        const val TRANSFORMATION = "AES/GCM/NoPadding"
        const val TAG_BITS = 128
        const val IV_BYTES = 12
    }
}
