package dev.guzstudio.cac.ui

import android.content.Context
import android.net.Uri
import android.provider.OpenableColumns
import java.io.ByteArrayOutputStream
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/**
 * The bytes of what was picked, and its name; `null` if its provider cannot
 * give it. One byte over the limit is enough for the core to say no, so no more
 * than that is ever held in memory.
 */
internal suspend fun readPicked(context: Context, uri: Uri, limit: Long): Pair<String, ByteArray>? = withContext(Dispatchers.IO) {
    runCatching {
        val name = context.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { row ->
            if (row.moveToFirst()) row.getString(0) else null
        } ?: uri.lastPathSegment ?: "file"
        val bytes = ByteArrayOutputStream()
        context.contentResolver.openInputStream(uri)!!.use { input ->
            val buffer = ByteArray(64 * 1024)
            while (bytes.size() <= limit) {
                val count = input.read(buffer)
                if (count < 0) break
                bytes.write(buffer, 0, count)
            }
        }
        name to bytes.toByteArray()
    }.getOrNull()
}
