package dev.guzstudio.cac.ui

import dev.guzstudio.cac.repository
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.platform.LocalContext
import androidx.compose.runtime.produceState
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.unit.dp
import dev.guzstudio.cac.core.CacCore
import dev.guzstudio.cac.core.CacException
import dev.guzstudio.cac.core.errorPhrase
import kotlinx.coroutines.launch

/**
 * The title or the description of the task, over the whole screen: a phone
 * with its keyboard up has no room to edit it in its place, as the web does.
 *
 * [save] writes only if the task still says what it said when this opened; else
 * it answers what it says now, and saving over it is asked about first, as in
 * the documents. A save that fails leaves the text here.
 */
@Composable
internal fun TextEditor(heading: String, current: String, lines: Boolean, save: suspend (base: String, text: String) -> String?, onClose: () -> Unit) {
    val texts = LocalTexts.current
    val scope = rememberCoroutineScope()
    val opened = rememberSaveable { current }
    var field by rememberSaveable(stateSaver = TextFieldValue.Saver) { mutableStateOf(TextFieldValue(current, TextRange(current.length))) }
    var problem by rememberSaveable { mutableStateOf<String?>(null) }
    var saving by remember { mutableStateOf(false) }
    var leaving by rememberSaveable { mutableStateOf(false) }
    // What someone else saved meanwhile.
    var theirs by rememberSaveable { mutableStateOf<String?>(null) }
    var seeing by rememberSaveable { mutableStateOf(false) }
    var overwriting by rememberSaveable { mutableStateOf(false) }
    val focus = remember { FocusRequester() }
    // A mention reads as @name, as in the comment box.
    val repository = LocalContext.current.repository
    val core by produceState<CacCore?>(null) { value = repository.core() }
    val chips = remember(core, field.text) { core?.composerChips(field.text).orEmpty() }
    val changed = field.text != opened

    fun leave() {
        if (changed) leaving = true else onClose()
    }

    fun send(base: String) {
        saving = true
        problem = null
        scope.launch {
            try {
                val found = save(base, field.text)
                if (found == null) onClose() else theirs = found
            } catch (error: CacException) {
                problem = errorPhrase(texts.locale, error, "common:misc.errSave")
            }
            saving = false
        }
    }

    // With something of someone else's in the way, saving is one of the choices below.
    FullScreen(
        heading = heading,
        action = texts["work:task.save"],
        enabled = theirs == null && changed && !saving && (lines || field.text.isNotBlank()),
        onCancel = ::leave,
        onAction = { send(opened) },
    ) {
        problem?.let {
            Text(it, Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp), MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodyMedium)
        }
        if (theirs != null) {
            Column(Modifier.fillMaxWidth().background(MaterialTheme.colorScheme.errorContainer).padding(start = 16.dp, end = 16.dp, top = 10.dp)) {
                Text(texts["work:docs.conflictKept"], style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.error)
                TextButton({ seeing = !seeing }) { Text(texts[if (seeing) "work:docs.seeMine" else "work:docs.seeTheirs"]) }
                TextButton({ overwriting = true }, enabled = !saving) { Text(texts["work:docs.overwrite"]) }
            }
        }
        OutlinedTextField(
            if (seeing) TextFieldValue(theirs.orEmpty()) else field,
            { typed -> if (!seeing) field = core?.afterTyping(field, typed) ?: typed },
            Modifier.fillMaxWidth().then(if (lines) Modifier.weight(1f) else Modifier).padding(16.dp).focusRequester(focus).testTag("editor"),
            readOnly = saving || seeing,
            textStyle = MaterialTheme.typography.bodyLarge,
        )
        LaunchedEffect(Unit) { focus.requestFocus() }
    }

    if (overwriting) {
        AlertDialog(
            onDismissRequest = { overwriting = false },
            title = { Text(texts["work:docs.overwriteTitle"]) },
            confirmButton = {
                TextButton({
                    val base = theirs.orEmpty()
                    overwriting = false
                    theirs = null
                    seeing = false
                    send(base)
                }) { Text(texts["work:docs.overwrite"]) }
            },
            dismissButton = { TextButton({ overwriting = false }) { Text(texts["work:docs.keepEditing"]) } },
        )
    }

    if (leaving) {
        AlertDialog(
            onDismissRequest = { leaving = false },
            title = { Text(texts["work:docs.discardTitle"]) },
            text = { Text(texts["work:docs.discardWhy"]) },
            confirmButton = { TextButton(onClose) { Text(texts["work:docs.discard"]) } },
            dismissButton = { TextButton({ leaving = false }) { Text(texts["work:docs.keepEditing"]) } },
        )
    }
}
