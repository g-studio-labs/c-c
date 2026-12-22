package dev.guzstudio.cac.ui

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.graphics.BitmapFactory
import android.net.Uri
import android.webkit.MimeTypeMap
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.rememberTransformableState
import androidx.compose.foundation.gestures.transformable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.core.content.FileProvider
import dev.guzstudio.cac.core.safeFileName
import dev.guzstudio.cac.R
import dev.guzstudio.cac.data.CoreRepository
import java.io.File
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** The longest side a picture is decoded to: a phone photo whole would not fit in memory. */
private const val DECODE_SIDE = 1600

private fun decode(bytes: ByteArray): ImageBitmap? {
    val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
    var sample = 1
    while (maxOf(bounds.outWidth, bounds.outHeight) / sample > DECODE_SIDE) sample *= 2
    return BitmapFactory.decodeByteArray(bytes, 0, bytes.size, BitmapFactory.Options().apply { inSampleSize = sample })?.asImageBitmap()
}

/** The pictures already downloaded for the screen that holds it. */
internal class Pictures(private val repository: CoreRepository) {
    private val loaded = mutableStateMapOf<String, ImageBitmap>()

    fun known(id: String): ImageBitmap? = loaded[id]

    suspend fun load(id: String): ImageBitmap? = loaded[id] ?: runCatching {
        val bytes = repository.core().taskFile(id)
        withContext(Dispatchers.Default) { decode(bytes) }
    }.getOrNull()?.also { loaded[id] = it }
}

/** A file of the open task painted as a picture; [full] takes the width of the text. */
@Composable
internal fun TaskPicture(pictures: Pictures, id: String, name: String, onOpen: () -> Unit, modifier: Modifier = Modifier, full: Boolean = true) {
    val texts = LocalTexts.current
    var failed by remember(id) { mutableStateOf(false) }
    val picture by produceState(pictures.known(id), id) {
        value = pictures.load(id)
        failed = value == null
    }
    val shape = ControlShape
    val frame = modifier.clip(shape).border(1.dp, MaterialTheme.colorScheme.outlineVariant, shape).clickable(onClickLabel = name, role = Role.Image, onClick = onOpen)
    val now = picture
    if (now == null) {
        Box(if (full) frame.fillMaxWidth().height(120.dp) else frame.size(104.dp), Alignment.Center) {
            if (failed) Text(texts.resource(R.string.image_failed), Modifier.padding(8.dp), MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.bodySmall)
            else CircularProgressIndicator(Modifier.size(24.dp), strokeWidth = 2.dp)
        }
    } else if (full) {
        Image(now, name, frame.fillMaxWidth().heightIn(max = 320.dp), contentScale = ContentScale.Fit)
    } else {
        Image(now, name, frame.size(104.dp), contentScale = ContentScale.Crop)
    }
}

/** A picture on the whole screen, to pinch and drag. */
@Composable
internal fun PictureViewer(pictures: Pictures, id: String, onClose: () -> Unit) {
    val texts = LocalTexts.current
    Dialog(onClose, DialogProperties(usePlatformDefaultWidth = false, decorFitsSystemWindows = false)) {
        var zoom by remember { mutableFloatStateOf(1f) }
        var moved by remember { mutableStateOf(Offset.Zero) }
        val gestures = rememberTransformableState { scale, pan, _ ->
            zoom = (zoom * scale).coerceIn(1f, 6f)
            moved = if (zoom == 1f) Offset.Zero else moved + pan
        }
        val picture by produceState(pictures.known(id), id) { value = pictures.load(id) }
        Box(Modifier.fillMaxSize().background(Color.Black).transformable(gestures), Alignment.Center) {
            picture?.let {
                Image(it, null, Modifier.fillMaxSize().graphicsLayer(scaleX = zoom, scaleY = zoom, translationX = moved.x, translationY = moved.y), contentScale = ContentScale.Fit)
            }
            IconButton(onClose, Modifier.align(Alignment.TopEnd).statusBarsPadding().padding(8.dp).background(Color.Black.copy(alpha = 0.5f), ControlShape)) {
                Icon(painterResource(R.drawable.ic_close), texts["common:action.close"], tint = Color.White)
            }
        }
    }
}

/** A file that is not a picture, as a card. */
@Composable
internal fun FileCard(name: String, detail: String?, onOpen: () -> Unit, modifier: Modifier = Modifier, trailing: (@Composable () -> Unit)? = null) {
    val quiet = MaterialTheme.colorScheme.onSurfaceVariant
    Row(
        modifier.fillMaxWidth().clip(ControlShape).background(LocalPalette.current.card).border(1.dp, MaterialTheme.colorScheme.outlineVariant, ControlShape)
            .clickable(role = Role.Button, onClick = onOpen).heightIn(min = 56.dp).padding(start = 12.dp, end = if (trailing == null) 12.dp else 0.dp),
        Arrangement.spacedBy(12.dp),
        Alignment.CenterVertically,
    ) {
        Icon(painterResource(R.drawable.ic_file), null, Modifier.size(22.dp), quiet)
        androidx.compose.foundation.layout.Column(Modifier.weight(1f).padding(vertical = 8.dp)) {
            Text(name, style = MaterialTheme.typography.bodyMedium, maxLines = 1, overflow = TextOverflow.MiddleEllipsis)
            detail?.let { Text(it, style = MaterialTheme.typography.bodySmall, color = quiet) }
        }
        trailing?.invoke()
    }
}

/** Where files handed to other apps are written; emptied when someone leaves. */
internal fun sharedFiles(context: Context): File = File(context.cacheDir, "shared")

/** Downloads a file of the open task and hands it to whatever app opens it. False: it could not be opened. */
internal suspend fun openTaskFile(context: Context, repository: CoreRepository, id: String, name: String): Boolean =
    openDownloaded(context, id, name) { repository.core().taskFile(id) }

/** The same for any file the server hands over; `folder` keeps two files of one name apart. */
internal suspend fun openDownloaded(context: Context, folder: String, name: String, load: suspend () -> ByteArray): Boolean {
    val uri = runCatching {
        val bytes = load()
        withContext(Dispatchers.IO) {
            val file = File(File(sharedFiles(context), safeFileName(folder)).apply { mkdirs() }, safeFileName(name))
            file.writeBytes(bytes)
            FileProvider.getUriForFile(context, "${context.packageName}.files", file)
        }
    }.getOrNull() ?: return false
    val type = MimeTypeMap.getSingleton().getMimeTypeFromExtension(name.substringAfterLast('.', "").lowercase()) ?: "application/octet-stream"
    return start(context, Intent(Intent.ACTION_VIEW).setDataAndType(uri, type).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION))
}

/** Only addresses of the web: a text must not start anything else in the phone. */
internal fun openInBrowser(context: Context, url: String): Boolean {
    val address = Uri.parse(url)
    if (address.scheme?.lowercase() !in setOf("http", "https", "mailto")) return false
    return start(context, Intent(Intent.ACTION_VIEW, address))
}

private fun start(context: Context, intent: Intent): Boolean = try {
    context.startActivity(intent)
    true
} catch (_: ActivityNotFoundException) {
    false
}
