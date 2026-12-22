package dev.guzstudio.cac.ui

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.compose.ui.window.DialogWindowProvider
import androidx.core.view.WindowCompat
import dev.guzstudio.cac.core.CacCore
import dev.guzstudio.cac.core.CacException
import dev.guzstudio.cac.core.errorPhrase
import kotlinx.coroutines.launch

/**
 * The title or the description of the task, over the whole screen: a phone
 * with its keyboard up has no room to edit it in its place, as the web does.
 *
 * [current] is what the task says now. If it stopped saying what it said when
 * this opened, nothing is saved: it would erase what someone else wrote. A save
 * that fails leaves the text here.
 */
@Composable
internal fun TextEditor(heading: String, current: String, lines: Boolean, save: suspend (String) -> Unit, onClose: () -> Unit) {
    val texts = LocalTexts.current
    val scope = rememberCoroutineScope()
    val opened = rememberSaveable { current }
    var field by rememberSaveable(stateSaver = TextFieldValue.Saver) { mutableStateOf(TextFieldValue(current, TextRange(current.length))) }
    var problem by rememberSaveable { mutableStateOf<String?>(null) }
    var saving by remember { mutableStateOf(false) }
    var leaving by rememberSaveable { mutableStateOf(false) }
    val focus = remember { FocusRequester() }
    val changed = field.text != opened

    fun leave() {
        if (changed) leaving = true else onClose()
    }

    fun send() {
        if (current != opened && current != field.text) {
            problem = texts["work:docs.conflictKept"]
            return
        }
        saving = true
        problem = null
        scope.launch {
            try {
                save(field.text)
                onClose()
            } catch (error: CacException) {
                problem = errorPhrase(texts.locale, error, "common:misc.errSave")
                saving = false
            }
        }
    }

    Dialog(::leave, DialogProperties(usePlatformDefaultWidth = false, decorFitsSystemWindows = false)) {
        // A dialog is its own window: without this the clock is white on a light screen.
        val view = LocalView.current
        val light = MaterialTheme.colorScheme.background.luminance() > 0.5f
        SideEffect {
            val window = (view.parent as? DialogWindowProvider)?.window ?: return@SideEffect
            WindowCompat.getInsetsController(window, view).isAppearanceLightStatusBars = light
        }
        Surface(Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.background) {
            Column(Modifier.statusBarsPadding().navigationBarsPadding().imePadding()) {
                Row(Modifier.fillMaxWidth().padding(horizontal = 4.dp), verticalAlignment = Alignment.CenterVertically) {
                    TextButton(::leave) { Text(texts["work:task.cancel"]) }
                    Text(heading, Modifier.weight(1f).padding(horizontal = 8.dp), style = MaterialTheme.typography.titleMedium)
                    TextButton(::send, enabled = changed && !saving && (lines || field.text.isNotBlank())) { Text(texts["work:task.save"]) }
                }
                HorizontalDivider()
                problem?.let {
                    Text(it, Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp), MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodyMedium)
                }
                OutlinedTextField(
                    field,
                    { field = it },
                    Modifier.fillMaxWidth().then(if (lines) Modifier.weight(1f) else Modifier).padding(16.dp).focusRequester(focus).testTag("editor"),
                    readOnly = saving,
                    textStyle = MaterialTheme.typography.bodyLarge,
                )
            }
        }
        LaunchedEffect(Unit) { focus.requestFocus() }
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
