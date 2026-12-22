package dev.guzstudio.cac.ui

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.net.Uri
import android.provider.OpenableColumns
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.IconButtonDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.OffsetMapping
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.input.TransformedText
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.guzstudio.cac.R
import dev.guzstudio.cac.core.CacCore
import dev.guzstudio.cac.core.CacException
import dev.guzstudio.cac.core.ComposerChip
import dev.guzstudio.cac.core.ThreadRow
import dev.guzstudio.cac.core.ThreadView
import dev.guzstudio.cac.core.reactionEmojis
import dev.guzstudio.cac.data.CoreRepository
import dev.guzstudio.cac.data.Stage
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import uniffi.cac_core.Conversation
import uniffi.cac_core.Question

/** A mention or a file is stored as markdown and read as its name. */
private class Chips(private val chips: List<ComposerChip>, private val tone: androidx.compose.ui.graphics.Color) : VisualTransformation {
    override fun filter(text: AnnotatedString): TransformedText {
        val valid = chips.filter { it.end.toInt() <= text.length }
        val shown = buildAnnotatedString {
            var at = 0
            for (chip in valid) {
                append(text.text.substring(at, chip.start.toInt()))
                withStyle(SpanStyle(color = tone, fontWeight = FontWeight.Medium)) { append(chip.label) }
                at = chip.end.toInt()
            }
            append(text.text.substring(at))
        }
        val mapping = object : OffsetMapping {
            override fun originalToTransformed(offset: Int): Int {
                var shift = 0
                for (chip in valid) {
                    val start = chip.start.toInt()
                    val end = chip.end.toInt()
                    if (offset <= start) break
                    if (offset < end) return start + shift + chip.label.length
                    shift += chip.label.length - (end - start)
                }
                return offset + shift
            }

            override fun transformedToOriginal(offset: Int): Int {
                var shift = 0
                for (chip in valid) {
                    val start = chip.start.toInt() + shift
                    if (offset <= start) break
                    if (offset < start + chip.label.length) return chip.end.toInt()
                    shift += chip.label.length - (chip.end.toInt() - chip.start.toInt())
                }
                return offset - shift
            }
        }
        return TransformedText(shown, mapping)
    }
}

private fun nameOf(context: Context, uri: Uri): String =
    context.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { if (it.moveToFirst()) it.getString(0) else null }
        ?: uri.lastPathSegment ?: "file"

@Composable
internal fun Composer(
    repository: CoreRepository,
    stage: Stage.Ready,
    conversation: Conversation,
    view: ThreadView,
    run: (String, suspend (CacCore) -> Unit) -> Unit,
) {
    val texts = LocalTexts.current
    val context = LocalContext.current
    val colours = MaterialTheme.colorScheme
    val core = remember { repository.coreNow() }
    val changes by repository.changes.collectAsStateWithLifecycle()
    fun at(text: String) = TextFieldValue(text, TextRange(text.length))
    var field by remember(conversation) { mutableStateOf(at(core.draft(conversation).text)) }
    var uploading by remember { mutableStateOf<String?>(null) }
    val focus = remember { FocusRequester() }

    // The core holds what is written: it empties it on sending, fills it when
    // editing or attaching, and gives it back after the session expired.
    LaunchedEffect(changes, view.draft) {
        val kept = core.draft(conversation).text
        if (kept != field.text) field = at(kept)
    }
    LaunchedEffect(view.draft.replyTo, view.draft.editing) {
        if (view.draft.replyTo != null || view.draft.editing != null) focus.requestFocus()
    }

    val pick = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris ->
        for (uri in uris) {
            run("common:editor.errAttachBody") { core ->
                val (name, bytes) = withContext(Dispatchers.IO) {
                    nameOf(context, uri) to context.contentResolver.openInputStream(uri)?.use { it.readBytes() }
                }
                if (bytes != null) {
                    uploading = name
                    try {
                        core.attachToDraft(conversation, name, bytes)
                    } finally {
                        uploading = null
                    }
                }
            }
        }
    }

    val offered = remember(field, view.mentionsAllowed) {
        if (view.mentionsAllowed && field.selection.collapsed) core.mentionOptions(conversation, field.text, field.selection.start.toUInt()) else emptyList()
    }
    val chips = remember(field.text) { core.composerChips(field.text) }

    var closed by remember(conversation) { mutableStateOf(false) }
    // A send in doubt has its own line, with «Retry»; only a refusal is said apart.
    fun send() = run("common:last.couldNotSend") {
        closed = false
        try {
            it.sendDraft(conversation)
        } catch (error: CacException) {
            if (!it.draft(conversation).unsent) throw error
        }
    }

    Column(Modifier.fillMaxWidth().background(colours.background)) {
        HorizontalDivider()
        if (offered.isNotEmpty()) {
            Column(Modifier.heightIn(max = 216.dp).verticalScroll(rememberScrollState())) {
                for (person in offered) {
                    Row(
                        Modifier.fillMaxWidth().clickable(role = Role.Button) {
                            core.insertMention(field.text, field.selection.start.toUInt(), person)?.let {
                                field = TextFieldValue(it.text, TextRange(it.cursor.toInt()))
                                core.writeDraft(conversation, it.text)
                            }
                        }.heightIn(min = 48.dp).padding(horizontal = 16.dp),
                        Arrangement.spacedBy(10.dp),
                        Alignment.CenterVertically,
                    ) {
                        Text(person.name, style = MaterialTheme.typography.bodyMedium, maxLines = 1)
                        Text("@${person.username}", style = MaterialTheme.typography.bodySmall, color = colours.onSurfaceVariant, maxLines = 1)
                    }
                }
            }
            HorizontalDivider()
        }
        if (view.draft.editing != null) {
            Above(texts["chat:edit"], null, texts["chat:cancel"]) { repository.act { it.cancelEdit(conversation) } }
        }
        view.replying?.let { target ->
            Above(texts["chat:replyingTo"].replace("{{name}}", target.author), target.text, texts["chat:cancelReply"]) { repository.act { it.draftReply(conversation, null) } }
        }
        uploading?.let {
            Row(Modifier.padding(horizontal = 16.dp, vertical = 8.dp), Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
                CircularProgressIndicator(Modifier.size(16.dp), strokeWidth = 2.dp)
                Text(texts["chat:uploading"].replace("{{name}}", it), style = MaterialTheme.typography.bodySmall, color = colours.onSurfaceVariant, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
        }
        if (view.draft.unsent && !view.sending && !closed) {
            Row(Modifier.fillMaxWidth().background(colours.errorContainer).padding(start = 16.dp, end = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(texts["common:last.couldNotSend"], Modifier.weight(1f), colours.error, style = MaterialTheme.typography.bodyMedium)
                TextButton({ send() }) { Text(texts["chat:retry"]) }
                IconButton({ closed = true }) { Icon(painterResource(R.drawable.ic_close), texts["work:board.filter.clear"], Modifier.size(18.dp), colours.error) }
            }
        }
        Row(Modifier.padding(horizontal = 4.dp, vertical = 6.dp), verticalAlignment = Alignment.Bottom) {
            IconButton({ pick.launch(arrayOf("*/*")) }, enabled = uploading == null) { Icon(painterResource(R.drawable.ic_paperclip), texts["common:editor.attachFile"], Modifier.size(22.dp)) }
            val placeholder = if (conversation is Conversation.Direct) texts["common:misc.messageTo"].replace("{{name}}", view.title?.title.orEmpty()) else texts["chat:composerPlaceholder"]
            BasicTextField(
                value = field,
                onValueChange = { typed ->
                    field = if (typed.text == field.text) {
                        typed
                    } else {
                        val kept = core.composerChange(field.text, typed.text, typed.selection.start.toUInt())
                        core.writeDraft(conversation, kept.text)
                        if (kept.text == typed.text) typed else TextFieldValue(kept.text, TextRange(kept.cursor.toInt()))
                    }
                },
                modifier = Modifier.weight(1f).focusRequester(focus).testTag("composer").semantics { contentDescription = placeholder },
                textStyle = MaterialTheme.typography.bodyLarge.copy(color = colours.onSurface),
                cursorBrush = SolidColor(colours.primary),
                keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Sentences),
                visualTransformation = Chips(chips, colours.primary),
                maxLines = 6,
            ) { inner ->
                androidx.compose.foundation.layout.Box(
                    Modifier.heightIn(min = 48.dp).border(1.dp, colours.outline, ControlShape).padding(horizontal = 12.dp, vertical = 12.dp),
                    Alignment.CenterStart,
                ) {
                    if (field.text.isEmpty()) Text(placeholder, style = MaterialTheme.typography.bodyLarge, color = colours.onSurfaceVariant)
                    inner()
                }
            }
            IconButton(
                { send() },
                enabled = field.text.isNotBlank() && !view.sending && uploading == null,
                colors = IconButtonDefaults.iconButtonColors(contentColor = colours.primary),
            ) {
                if (view.sending) CircularProgressIndicator(Modifier.size(20.dp), strokeWidth = 2.dp)
                else Icon(painterResource(if (view.draft.editing != null) R.drawable.ic_check else R.drawable.ic_send), texts[if (view.draft.editing != null) "chat:save" else "chat:send"], Modifier.size(22.dp))
            }
        }
    }
}

/** What the composer is doing besides writing: correcting or answering. */
@Composable
private fun Above(title: String, text: String?, close: String, onClose: () -> Unit) {
    Row(Modifier.fillMaxWidth().padding(start = 16.dp, end = 4.dp), verticalAlignment = Alignment.CenterVertically) {
        Column(Modifier.weight(1f)) {
            Text(title, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.primary, maxLines = 1)
            text?.takeIf(String::isNotBlank)?.let { Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1, overflow = TextOverflow.Ellipsis) }
        }
        IconButton(onClose) { Icon(painterResource(R.drawable.ic_close), close, Modifier.size(18.dp)) }
    }
}

/** What a long press offers. */
@Composable
internal fun MessageSheet(
    repository: CoreRepository,
    conversation: Conversation,
    row: ThreadRow,
    run: (String, suspend (CacCore) -> Unit) -> Unit,
    onDismiss: () -> Unit,
) {
    val texts = LocalTexts.current
    val context = LocalContext.current
    var question by remember { mutableStateOf<Question?>(null) }
    val line = row.line

    question?.let { asked ->
        AlertDialog(
            onDismissRequest = { question = null },
            title = { Text(asked.title) },
            text = { Text(listOfNotNull(asked.body, asked.warning).joinToString("\n\n")) },
            confirmButton = {
                TextButton({
                    onDismiss()
                    run("common:misc.errSave") { it.withdrawMessage(conversation, line.id) }
                }) { Text(asked.confirm, color = MaterialTheme.colorScheme.error) }
            },
            dismissButton = { TextButton({ question = null }) { Text(asked.cancel) } },
        )
        return
    }

    Sheet(onDismiss) {
        Column(Modifier.padding(bottom = 16.dp)) {
            Row(Modifier.fillMaxWidth().padding(horizontal = 8.dp), Arrangement.SpaceEvenly) {
                for (emoji in remember { reactionEmojis() }) {
                    val mine = line.reactions.any { it.emoji == emoji && it.mine }
                    IconButton({
                        onDismiss()
                        run("chat:reactFailed") { it.react(conversation, line.id, emoji, !mine) }
                    }) { Text(emoji, Modifier.background(if (mine) MaterialTheme.colorScheme.primaryContainer else androidx.compose.ui.graphics.Color.Transparent, ControlShape).padding(6.dp), style = MaterialTheme.typography.titleLarge) }
                }
            }
            HorizontalDivider(Modifier.padding(vertical = 6.dp))
            Action(R.drawable.ic_reply, texts["chat:reply"]) {
                onDismiss()
                repository.act { it.draftReply(conversation, line.id) }
            }
            Action(R.drawable.ic_copy, texts["common:devtools.copy"]) {
                onDismiss()
                context.getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText("cac", row.source))
            }
            if (line.canEdit) {
                Action(R.drawable.ic_pencil, texts["chat:edit"]) {
                    onDismiss()
                    repository.act { it.startEdit(conversation, line.id) }
                }
                Action(R.drawable.ic_trash, texts["chat:withdraw"], MaterialTheme.colorScheme.error) {
                    question = repository.coreNow().withdrawQuestion(conversation, texts.locale)
                }
            }
        }
    }
}

@Composable
private fun Action(icon: Int, name: String, tone: androidx.compose.ui.graphics.Color = MaterialTheme.colorScheme.onSurface, onClick: () -> Unit) {
    Row(
        Modifier.fillMaxWidth().clickable(role = Role.Button, onClick = onClick).heightIn(min = 52.dp).padding(horizontal = 20.dp),
        Arrangement.spacedBy(14.dp),
        Alignment.CenterVertically,
    ) {
        Icon(painterResource(icon), null, Modifier.size(20.dp), tone)
        Text(name, style = MaterialTheme.typography.bodyLarge, color = tone)
    }
}
