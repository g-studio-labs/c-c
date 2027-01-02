package dev.guzstudio.cac.ui

import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.material3.TextButton
import android.content.Context
import android.net.Uri
import android.provider.OpenableColumns
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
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
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.IconButtonDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.ui.unit.dp
import dev.guzstudio.cac.R
import dev.guzstudio.cac.core.CacException
import dev.guzstudio.cac.core.commentReachesNoOne
import dev.guzstudio.cac.core.errorPhrase
import dev.guzstudio.cac.core.maxAttachmentBytes
import dev.guzstudio.cac.core.CacCore
import dev.guzstudio.cac.core.ComposerChip
import dev.guzstudio.cac.data.CoreRepository
import java.io.ByteArrayOutputStream
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.cac_core.MentionPerson
import uniffi.cac_core.TaskSheet

/** The bytes of what was picked, and its name. One byte over the limit is enough for the core to say no. */
private suspend fun read(context: Context, uri: Uri, limit: Long): Pair<String, ByteArray>? = withContext(Dispatchers.IO) {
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

/**
 * The comment box, fixed under the task: on the web it is in the middle of the
 * page, and on a phone that is several screens of scrolling away.
 *
 * The core keeps what is written for [owner], with who will read it, and sends
 * it: nothing of it is the screen's to remember, so leaving can neither change
 * who reads it nor send it twice.
 */
@Composable
internal fun TaskComposer(repository: CoreRepository, owner: String, taskId: String, sheet: TaskSheet, tell: (String) -> Unit) {
    val texts = LocalTexts.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    // The core is there: the task on screen came from it.
    val core by produceState<CacCore?>(null) { value = repository.core() }
    var field by remember(taskId) { mutableStateOf(TextFieldValue()) }
    var internal by remember(taskId) { mutableStateOf(false) }
    var sending by remember(taskId) { mutableStateOf(false) }
    var uploading by remember(taskId) { mutableStateOf(emptyList<String>()) }
    var failed by remember(taskId) { mutableStateOf(false) }
    var unconfirmed by remember(taskId) { mutableStateOf(false) }
    var attaching by rememberSaveable { mutableStateOf(false) }
    val reallyInternal = sheet.clientReads && internal

    // Also when the core changed it: sent, or a file cited.
    val tick = repository.ticks()
    LaunchedEffect(core, taskId, tick) {
        val kept = core?.commentDraft(taskId)
        val text = kept?.text.orEmpty()
        if (text != field.text) field = TextFieldValue(text, TextRange(text.length))
        sending = kept?.sending == true
        uploading = kept?.uploading.orEmpty()
        failed = kept?.failed == true
        unconfirmed = kept?.unconfirmed == true
        // Reading only: a notice can come when the person has already left.
        if (kept != null) internal = kept.internal
    }

    fun write(next: TextFieldValue) {
        val changed = next.text != field.text
        field = next
        if (changed) core?.keepCommentDraft(owner, taskId, next.text, internal)
    }

    val offered by produceState(emptyList<MentionPerson>(), field.text, field.selection, reallyInternal) {
        value = if (field.selection.collapsed) repository.core().taskMentions(field.text, field.selection.start.toUInt(), reallyInternal) else emptyList()
    }
    val chips = remember(core, field.text) { core?.composerChips(field.text) ?: emptyList<ComposerChip>() }

    fun upload(uri: Uri?) {
        if (uri == null) return
        scope.launch {
            var name = ""
            try {
                val picked = read(context, uri, maxAttachmentBytes().toLong())
                if (picked == null) {
                    tell(texts["work:task.errOpenFile"])
                    return@launch
                }
                name = picked.first
                repository.core().attachToComment(taskId, picked.first, picked.second, internal)
            } catch (error: CacException) {
                tell(errorPhrase(texts.locale, error, "common:editor.errAttach").replace("{{name}}", name))
            }
        }
    }

    val photo = rememberLauncherForActivityResult(ActivityResultContracts.PickVisualMedia(), ::upload)
    val file = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument(), ::upload)
    val ready = field.text.isNotBlank() && !sending && uploading.isEmpty()

    fun send() {
        if (!ready) return
        sending = true
        scope.launch {
            try {
                repository.core().sendCommentDraft(taskId)
            } catch (error: CacException) {
                // Si pudo llegar, lo dice la caja: un segundo aviso de «no se pudo» la desmentiría.
                if (repository.core().commentDraft(taskId)?.unconfirmed != true) tell(errorPhrase(texts.locale, error, "work:task.errComment"))
                sending = false
            }
        }
    }

    val colours = MaterialTheme.colorScheme
    val quiet = colours.onSurfaceVariant
    Column(Modifier.fillMaxWidth()) {
        HorizontalDivider()
        // Why it cannot be sent yet, and what became of what was sent.
        uploading.firstOrNull()?.let {
            Text(
                texts["chat:uploading"].replace("{{name}}", it),
                Modifier.padding(horizontal = 16.dp, vertical = 6.dp),
                quiet,
                style = MaterialTheme.typography.bodySmall,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
        if (failed && !sending) {
            Row(Modifier.fillMaxWidth().background(colours.errorContainer).padding(start = 16.dp, end = 8.dp).semantics { liveRegion = LiveRegionMode.Polite }, verticalAlignment = Alignment.CenterVertically) {
                Text(texts[if (unconfirmed) "common:last.sentUnknown" else "common:last.couldNotSend"], Modifier.weight(1f), colours.error, style = MaterialTheme.typography.bodyMedium)
                TextButton(::send, enabled = ready) { Text(texts["chat:retry"]) }
            }
        }
        if (offered.isNotEmpty()) {
            Column(Modifier.heightIn(max = 196.dp).verticalScroll(rememberScrollState())) {
                offered.forEach { person ->
                    Row(
                        Modifier.fillMaxWidth().clickable(role = Role.Button) {
                            scope.launch {
                                repository.core().mentionIn(field.text, field.selection.start.toUInt(), person)?.let {
                                    write(TextFieldValue(it.text, TextRange(it.cursor.toInt())))
                                }
                            }
                        }.heightIn(min = 48.dp).padding(horizontal = 16.dp),
                        Arrangement.spacedBy(8.dp),
                        Alignment.CenterVertically,
                    ) {
                        Text(person.name, style = MaterialTheme.typography.bodyMedium)
                        Text("@${person.username}", style = MaterialTheme.typography.bodySmall, color = quiet)
                    }
                }
            }
            HorizontalDivider()
        }
        if (commentReachesNoOne(sheet.clientReads, sheet.noReporter, internal) && field.text.isNotEmpty()) {
            val warning = LocalPalette.current.warning
            Text(
                texts["common:crash.noReporter"],
                Modifier.fillMaxWidth().background(warning.copy(alpha = 0.12f)).padding(horizontal = 16.dp, vertical = 6.dp),
                style = MaterialTheme.typography.bodySmall,
            )
        }
        Row(Modifier.fillMaxWidth().padding(horizontal = 4.dp, vertical = 6.dp), verticalAlignment = Alignment.Bottom) {
            IconButton({ attaching = true }, enabled = uploading.isEmpty() && !sending) {
                if (uploading.isNotEmpty()) CircularProgressIndicator(Modifier.size(20.dp), strokeWidth = 2.dp)
                else Icon(painterResource(R.drawable.ic_paperclip), texts["common:editor.attachFile"], Modifier.size(22.dp), quiet)
            }
            // Short so that it fits in a line; who reads is said by the button below.
            val placeholder = texts["common:feedback.commentPlaceholder"]
            BasicTextField(
                value = field,
                readOnly = sending || core == null,
                onValueChange = { typed -> write(core?.afterTyping(field, typed) ?: typed) },
                visualTransformation = Chips(chips, colours.primary),
                modifier = Modifier.weight(1f).testTag("comment").semantics { contentDescription = placeholder },
                textStyle = MaterialTheme.typography.bodyLarge.copy(color = colours.onSurface),
                cursorBrush = SolidColor(colours.primary),
                keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Sentences),
                maxLines = 6,
            ) { inner ->
                androidx.compose.foundation.layout.Box(
                    Modifier.heightIn(min = 48.dp).border(1.dp, colours.outline, ControlShape).padding(horizontal = 12.dp, vertical = 12.dp),
                    Alignment.CenterStart,
                ) {
                    if (field.text.isEmpty()) Text(placeholder, style = MaterialTheme.typography.bodyMedium, color = quiet, maxLines = 1)
                    inner()
                }
            }
            if (!sheet.clientReads) {
                IconButton(::send, enabled = ready, colors = IconButtonDefaults.iconButtonColors(contentColor = colours.primary)) {
                    if (sending) CircularProgressIndicator(Modifier.size(20.dp), strokeWidth = 2.dp)
                    else Icon(painterResource(R.drawable.ic_send), texts["work:task.comment"], Modifier.size(22.dp))
                }
            }
        }
        // Where the client reads, the button says who gets it.
        if (sheet.clientReads) {
            Row(Modifier.fillMaxWidth().padding(start = 8.dp, end = 8.dp, bottom = 8.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
                Row(
                    Modifier.weight(1f).toggleable(internal, enabled = !sending && core != null, role = Role.Switch) {
                        internal = it
                        core?.keepCommentDraft(owner, taskId, field.text, it)
                    }.heightIn(min = 48.dp).padding(start = 8.dp),
                    Arrangement.spacedBy(8.dp),
                    Alignment.CenterVertically,
                ) {
                    Switch(internal, null)
                    Text(texts["work:task.internalNote"], style = MaterialTheme.typography.labelMedium)
                }
                Button(::send, Modifier.weight(1.4f).heightIn(min = 48.dp), ready, ControlShape) {
                    Text(
                        if (internal) texts["work:task.commentInternally"] else "${texts["work:task.comment"]} · ${texts["work:task.theClientReads"]}",
                        textAlign = TextAlign.Center,
                        style = MaterialTheme.typography.labelMedium,
                    )
                }
            }
        }
    }

    if (attaching) {
        Sheet(onDismiss = { attaching = false }) {
            ActionRow(R.drawable.ic_image, texts.resource(R.string.attach_photo)) {
                attaching = false
                photo.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageAndVideo))
            }
            ActionRow(R.drawable.ic_file, texts.resource(R.string.attach_file)) {
                attaching = false
                file.launch(arrayOf("*/*"))
            }
            androidx.compose.foundation.layout.Spacer(Modifier.size(24.dp))
        }
    }
}

/** A line of a sheet that does something. */
@Composable
internal fun ActionRow(icon: Int, name: String, onClick: () -> Unit) {
    Row(
        Modifier.fillMaxWidth().padding(horizontal = 8.dp).clickable(role = Role.Button, onClick = onClick).heightIn(min = 48.dp).padding(horizontal = 10.dp),
        Arrangement.spacedBy(12.dp),
        Alignment.CenterVertically,
    ) {
        Icon(painterResource(icon), null, Modifier.size(20.dp), MaterialTheme.colorScheme.onSurfaceVariant)
        Text(name, style = MaterialTheme.typography.bodyMedium)
    }
}
