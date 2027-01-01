package dev.guzstudio.cac.ui

import android.graphics.BitmapFactory
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.detectTransformGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.systemBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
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
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import dev.guzstudio.cac.R
import dev.guzstudio.cac.core.CacException
import dev.guzstudio.cac.core.ThreadRow
import dev.guzstudio.cac.core.errorPhrase
import dev.guzstudio.cac.data.CoreRepository
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import uniffi.cac_core.BodyFile
import uniffi.cac_core.ThreadPicture
import uniffi.cac_core.ThreadQuote

/** What can be done on a message. */
internal class MessageActions(
    val link: (String) -> Unit,
    val file: (BodyFile) -> Unit,
    val picture: (String) -> Unit,
    val react: (String, String, Boolean) -> Unit,
    val more: (String) -> Unit,
)

/** One message in its bubble: one's own on the right, everybody else's on the left. cac's notices and what was withdrawn go plain. Held, it offers what can be done. */
@OptIn(ExperimentalFoundationApi::class, ExperimentalLayoutApi::class)
@Composable
internal fun Message(repository: CoreRepository, row: ThreadRow, pictures: MutableMap<String, ImageBitmap>, actions: MessageActions, onQuote: (String) -> Unit) {
    val texts = LocalTexts.current
    val colours = MaterialTheme.colorScheme
    val quiet = colours.onSurfaceVariant
    val line = row.line
    line.eventText?.let { said ->
        // What cac says of a group: nobody's message, nothing to hold.
        Text(said, Modifier.fillMaxWidth().padding(horizontal = 32.dp, vertical = 8.dp), quiet, style = MaterialTheme.typography.bodySmall, textAlign = TextAlign.Center)
        return
    }
    val side = if (line.mine) Alignment.End else Alignment.Start
    val tombstone = line.tombstone
    val held = if (tombstone != null || line.system) Modifier else Modifier.combinedClickable(
        onClick = {},
        onLongClickLabel = texts["chat:messageActions"],
        onLongClick = { actions.more(line.id) },
    )
    Column(
        Modifier.fillMaxWidth().then(held).padding(start = if (line.mine) 48.dp else 16.dp, end = if (line.mine || line.system) 16.dp else 48.dp, top = if (line.grouped) 2.dp else 10.dp, bottom = 2.dp),
        Arrangement.spacedBy(4.dp),
        side,
    ) {
        if (!line.grouped) {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                val time: @Composable () -> Unit = {
                    if (line.edited) Text(texts["common:feedback.edited"], style = MaterialTheme.typography.labelSmall, color = quiet)
                    Text(row.sentAt?.let { phoneTime(it) } ?: line.time, style = MaterialTheme.typography.bodySmall, color = quiet)
                }
                if (line.mine) time()
                val agent = line.agentName
                Text(agent ?: line.author, style = MaterialTheme.typography.titleSmall, color = if (line.mine) colours.primary else colours.onSurface, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f, fill = false))
                if (agent != null || line.viaAgent) Icon(painterResource(R.drawable.ic_bot), texts["common:feedback.viaAgent"], Modifier.size(14.dp), quiet)
                // The web says whose agent it is on hover, which a phone has not.
                if (agent != null) Text(texts["work:task.agentOf"].replace("{{name}}", line.agentOwner), style = MaterialTheme.typography.bodySmall, color = quiet, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f, fill = false))
                if (!line.mine) time()
            }
        }
        val bubble = if (tombstone != null || line.system) {
            Modifier
        } else {
            val (fill, edge) = if (line.mine) colours.primaryContainer to colours.primary.copy(alpha = 0.3f) else colours.surfaceContainerLow to colours.outlineVariant
            Modifier.clip(CardShape).background(fill).border(1.dp, edge, CardShape).padding(horizontal = 12.dp, vertical = 8.dp)
        }
        Column(bubble, Arrangement.spacedBy(8.dp)) {
            if (tombstone != null) {
                Text(tombstone, style = MaterialTheme.typography.bodyMedium, color = quiet, fontStyle = FontStyle.Italic)
            } else {
                // What is tappable inside a message still opens its actions when held.
                val hold = { actions.more(line.id) }
                line.quote?.let { Quote(it, hold) { onQuote(it.id) } }
                // Holding a message offers its actions, not a selection: copying is one of them.
                if (row.body.text.isNotBlank()) Prose(row.body.text, actions.link, selectable = false)
                for (picture in row.body.pictures) Thumbnail(repository, picture, pictures, hold) { actions.picture(picture.path) }
                for (file in row.body.files) FileCard(file, hold) { actions.file(file) }
            }
        }
        if (line.reactions.isNotEmpty()) {
            FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp, side)) {
                for (reaction in line.reactions) {
                    // The pill is small like the web's; what is tapped is not.
                    Box(
                        Modifier.heightIn(min = 48.dp).widthIn(min = 48.dp).clickable(role = Role.Button, onClickLabel = reaction.names.joinToString()) { actions.react(line.id, reaction.emoji, !reaction.mine) }.semantics { selected = reaction.mine },
                        Alignment.Center,
                    ) {
                        Text(
                            "${reaction.emoji} ${reaction.count}",
                            Modifier.background(if (reaction.mine) colours.primaryContainer else colours.surfaceVariant, CircleShape)
                                .border(1.dp, if (reaction.mine) colours.primary else colours.outlineVariant, CircleShape)
                                .padding(horizontal = 12.dp, vertical = 4.dp),
                            style = MaterialTheme.typography.labelLarge,
                        )
                    }
                }
            }
        }
        line.ticks?.let { Ticks(it) }
    }
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun Quote(quote: ThreadQuote, onHold: () -> Unit, onClick: () -> Unit) {
    val texts = LocalTexts.current
    val colours = MaterialTheme.colorScheme
    Column(
        Modifier.clip(ControlShape).background(colours.surfaceVariant).combinedClickable(role = Role.Button, onLongClick = onHold, onClick = onClick).heightIn(min = 48.dp).padding(horizontal = 10.dp, vertical = 6.dp),
        Arrangement.Center,
    ) {
        Text(quote.author, style = MaterialTheme.typography.labelMedium, color = colours.primary, maxLines = 1)
        Text(
            if (quote.gone) texts["chat:quoteGone"] else quote.text,
            style = MaterialTheme.typography.bodySmall,
            color = colours.onSurfaceVariant,
            fontStyle = if (quote.gone) FontStyle.Italic else null,
            maxLines = 2,
            overflow = TextOverflow.Ellipsis,
        )
    }
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun FileCard(file: BodyFile, onHold: () -> Unit, onClick: () -> Unit) {
    val colours = MaterialTheme.colorScheme
    Row(
        Modifier.clip(CardShape).background(LocalPalette.current.card).border(1.dp, colours.outlineVariant, CardShape).combinedClickable(role = Role.Button, onLongClick = onHold, onClick = onClick).heightIn(min = 56.dp).padding(horizontal = 12.dp),
        Arrangement.spacedBy(10.dp),
        Alignment.CenterVertically,
    ) {
        Icon(painterResource(R.drawable.ic_file), null, Modifier.size(22.dp), colours.primary)
        Column {
            Text(file.name, style = MaterialTheme.typography.labelLarge, maxLines = 1, overflow = TextOverflow.MiddleEllipsis)
            val kind = file.name.substringAfterLast('.', "").uppercase()
            if (kind.isNotEmpty()) Text(kind, style = MaterialTheme.typography.bodySmall, color = colours.onSurfaceVariant)
        }
    }
}

/** Down to a size a phone can hold: a photo of 50 MP does not fit in a bitmap. */
private fun decode(bytes: ByteArray): ImageBitmap? {
    val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
    var sample = 1
    while (maxOf(bounds.outWidth, bounds.outHeight) / sample > 2048) sample *= 2
    return BitmapFactory.decodeByteArray(bytes, 0, bytes.size, BitmapFactory.Options().apply { inSampleSize = sample })?.asImageBitmap()
}

/** What to say instead of a file the server will not give to this person. */
internal fun isUnavailable(error: CacException?) = error is CacException.Server && error.code == "attachment-unavailable"

private fun unavailablePhrase(texts: Texts, error: CacException?) = error?.takeIf(::isUnavailable)?.let { errorPhrase(texts.locale, it, null) }

/** The picture at [path], fetched once for this conversation. `null` while it comes; [failed] if it will not. */
@Composable
private fun picture(repository: CoreRepository, path: String, cache: MutableMap<String, ImageBitmap>, failed: (CacException?) -> Unit): ImageBitmap? {
    LaunchedEffect(path) {
        if (path !in cache) {
            var refused: CacException? = null
            val got = try {
                val bytes = repository.core().messagePicture(path).bytes
                withContext(Dispatchers.Default) { decode(bytes) }
            } catch (error: CacException) {
                refused = error
                null
            }
            if (got == null) failed(refused) else cache[path] = got
        }
    }
    return cache[path]
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun Thumbnail(repository: CoreRepository, file: BodyFile, cache: MutableMap<String, ImageBitmap>, onHold: () -> Unit, onClick: () -> Unit) {
    var failed by remember(file.path) { mutableStateOf(false) }
    var unavailable by remember(file.path) { mutableStateOf<String?>(null) }
    val texts = LocalTexts.current
    val image = picture(repository, file.path, cache) {
        unavailable = unavailablePhrase(texts, it)
        failed = true
    }
    val said = unavailable
    when {
        said != null -> Row(Modifier.padding(vertical = 4.dp).semantics(mergeDescendants = true) {}, Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
            Icon(painterResource(R.drawable.ic_doc_image_off), null, Modifier.size(20.dp), MaterialTheme.colorScheme.onSurfaceVariant)
            Column {
                Text(said, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                Text(file.name, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1, overflow = TextOverflow.MiddleEllipsis)
            }
        }
        failed -> FileCard(file, onHold, onClick)
        image == null -> Box(Modifier.size(200.dp, 140.dp).background(MaterialTheme.colorScheme.surfaceVariant, ControlShape), Alignment.Center) {
            CircularProgressIndicator(Modifier.size(24.dp), strokeWidth = 2.dp)
        }
        else -> Image(
            image,
            file.name,
            Modifier.widthIn(max = 280.dp).heightIn(min = 48.dp, max = 240.dp).clip(ControlShape).combinedClickable(role = Role.Image, onLongClick = onHold, onClick = onClick),
            contentScale = ContentScale.Fit,
        )
    }
}

/** The pictures of the conversation, full screen: swipe between them, pinch or double tap to look closer. */
@Composable
internal fun PictureViewer(repository: CoreRepository, all: List<ThreadPicture>, start: String, cache: MutableMap<String, ImageBitmap>, onDismiss: () -> Unit) {
    val texts = LocalTexts.current
    val first = all.indexOfFirst { it.path == start }
    if (first < 0) {
        LaunchedEffect(Unit) { onDismiss() }
        return
    }
    val pager = rememberPagerState(first) { all.size }
    var zoomed by remember { mutableStateOf(false) }
    Dialog(onDismiss, DialogProperties(usePlatformDefaultWidth = false, decorFitsSystemWindows = false)) {
        Column(Modifier.fillMaxSize().background(Color.Black).systemBarsPadding()) {
            val now = all[pager.currentPage]
            Row(Modifier.fillMaxWidth().heightIn(min = 56.dp).padding(horizontal = 4.dp), verticalAlignment = Alignment.CenterVertically) {
                IconButton(onDismiss) { Icon(painterResource(R.drawable.ic_close), texts["work:board.filter.clear"], Modifier.size(22.dp), Color.White) }
                Column(Modifier.weight(1f)) {
                    Text(now.name, color = Color.White, style = MaterialTheme.typography.labelLarge, maxLines = 1, overflow = TextOverflow.MiddleEllipsis)
                    Text(now.author, color = Color.White.copy(alpha = 0.7f), style = MaterialTheme.typography.bodySmall, maxLines = 1)
                }
                Text(
                    texts["chat:pictureOf"].replace("{{n}}", "${pager.currentPage + 1}").replace("{{total}}", "${all.size}"),
                    Modifier.padding(end = 12.dp),
                    Color.White,
                    style = MaterialTheme.typography.bodySmall,
                )
            }
            HorizontalPager(pager, Modifier.fillMaxWidth().weight(1f), userScrollEnabled = !zoomed, key = { all[it].path }) { page ->
                Zoomable(repository, all[page], cache) { zoomed = it }
            }
        }
    }
}

@Composable
private fun Zoomable(repository: CoreRepository, picture: ThreadPicture, cache: MutableMap<String, ImageBitmap>, onZoom: (Boolean) -> Unit) {
    var scale by remember { mutableFloatStateOf(1f) }
    var moved by remember { mutableStateOf(Offset.Zero) }
    var failed by remember { mutableStateOf(false) }
    var unavailable by remember { mutableStateOf<String?>(null) }
    val texts = LocalTexts.current
    val image = picture(repository, picture.path, cache) {
        unavailable = unavailablePhrase(texts, it)
        failed = true
    }
    fun zoom(to: Float, by: Offset) {
        scale = to.coerceIn(1f, 6f)
        moved = if (scale == 1f) Offset.Zero else moved + by
        onZoom(scale > 1f)
    }
    Box(
        Modifier.fillMaxSize()
            .pointerInput(Unit) { detectTapGestures(onDoubleTap = { zoom(if (scale > 1f) 1f else 2.5f, Offset.Zero) }) }
            // Only once zoomed in: before that a drag belongs to the pager.
            .then(if (scale > 1f) Modifier.pointerInput(Unit) { detectTransformGestures { _, pan, by, _ -> zoom(scale * by, pan) } } else Modifier),
        Alignment.Center,
    ) {
        when {
            unavailable != null -> Text(unavailable.orEmpty(), Modifier.padding(24.dp), Color.White, textAlign = TextAlign.Center)
            failed -> Icon(painterResource(R.drawable.ic_image), picture.name, Modifier.size(48.dp), Color.White.copy(alpha = 0.6f))
            image == null -> CircularProgressIndicator(color = Color.White)
            else -> Image(image, picture.name, Modifier.fillMaxSize().graphicsLayer(scaleX = scale, scaleY = scale, translationX = moved.x, translationY = moved.y), contentScale = ContentScale.Fit)
        }
    }
}
