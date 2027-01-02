package dev.guzstudio.cac.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.isImeVisible
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.guzstudio.cac.core.CacCore
import dev.guzstudio.cac.core.DocEditView
import dev.guzstudio.cac.data.CoreRepository
import uniffi.cac_core.Question
import kotlinx.coroutines.launch

/**
 * Writing a tab or a page. The draft is the core's: leaving asks, a failed save
 * keeps the text, and someone else's save is shown instead of written over.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun DocEditor(repository: CoreRepository, edit: DocEditView, name: String) {
    val texts = LocalTexts.current
    val scope = rememberCoroutineScope()
    fun act(what: suspend CacCore.() -> Unit) {
        scope.launch { repository.core().what() }
    }
    // The fields keep their own text and cursor; each keystroke is told to the core.
    var title by remember(edit.session) { mutableStateOf(edit.title) }
    var body by remember(edit.session) { mutableStateOf(edit.body) }
    BackHandler { act { cancelDocEdit() } }

    Column(Modifier.fillMaxSize()) {
        DocBar(edit.heading ?: title.ifBlank { name }, { act { cancelDocEdit() } }) {
            Button(
                { act { saveDoc() } },
                Modifier.padding(end = 8.dp).heightIn(min = 48.dp),
                enabled = edit.canSave,
                shape = ControlShape,
            ) { Text(texts["work:docs.save"]) }
        }
        val small = MaterialTheme.typography.bodySmall
        edit.status?.let { Text(it, Modifier.padding(horizontal = 16.dp), MaterialTheme.colorScheme.onSurfaceVariant, style = small) }
        edit.error?.let {
            Text(it, Modifier.fillMaxWidth().background(MaterialTheme.colorScheme.errorContainer).padding(horizontal = 16.dp, vertical = 10.dp), MaterialTheme.colorScheme.error, style = small)
        }
        edit.conflict?.let { conflict ->
            // With the keyboard up the notice would leave no room to write: one line that opens on a tap.
            var opened by remember(edit.session, conflict) { mutableStateOf(false) }
            val folded = WindowInsets.isImeVisible && !opened
            val frame = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = if (folded) 2.dp else 8.dp).border(1.dp, LocalPalette.current.warning, CardShape)
            if (folded) {
                Box(frame.clickable(role = Role.Button) { opened = true }.heightIn(min = 48.dp).padding(horizontal = 12.dp), Alignment.CenterStart) {
                    Text(conflict, style = small, maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
            } else {
                Column(frame.padding(12.dp)) {
                    Text(conflict, style = small)
                    FlowRow(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                        TextButton({ act { showDocTheirs(!edit.showingTheirs) } }) { Text(texts[if (edit.showingTheirs) "work:docs.seeMine" else "work:docs.seeTheirs"]) }
                        TextButton({ act { askDocLoadTheirs() } }) { Text(texts["work:docs.discardAndReload"]) }
                        TextButton({ act { askDocOverwrite() } }) { Text(texts["work:docs.overwrite"]) }
                    }
                }
            }
        }
        val reading = edit.previewing || edit.showingTheirs
        Row(Modifier.padding(horizontal = 6.dp).selectableGroup()) {
            Mode(texts["work:docs.write"], !reading) {
                act {
                    showDocTheirs(false)
                    showDocPreview(false)
                }
            }
            Mode(texts["work:docs.preview"], edit.previewing && !edit.showingTheirs) {
                act {
                    showDocTheirs(false)
                    showDocPreview(true)
                }
            }
        }

        if (reading) {
            Column(Modifier.weight(1f).fillMaxWidth().verticalScroll(rememberScrollState()).padding(16.dp), Arrangement.spacedBy(8.dp)) {
                val theirs = edit.theirs
                if (edit.showingTheirs && theirs != null) {
                    Text(texts["work:docs.theirsLabel"], style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    Prose(theirs, {}, image = { url, alt -> DocImage(repository, url, alt) })
                } else {
                    // Links of a draft are not followed: it is being looked at.
                    Prose(body, {}, image = { url, alt -> DocImage(repository, url, alt) })
                }
            }
        } else {
            if (edit.hasTitle) {
                Box(Modifier.padding(horizontal = 16.dp, vertical = 4.dp)) {
                    Field(
                        title,
                        {
                            title = it
                            act { draftDocTitle(edit.session, it) }
                        },
                        placeholder = texts["work:docs.pageTitle"],
                        keyboard = KeyboardOptions(capitalization = KeyboardCapitalization.Sentences),
                    )
                }
            }
            BodyBox(
                body,
                {
                    body = it
                    act { draftDocBody(edit.session, it) }
                },
                Modifier.weight(1f),
            )
        }
    }

    edit.question?.let { question -> AskDialog(question) { yes -> act { answerDocQuestion(yes) } } }
}

@Composable
internal fun Mode(label: String, selected: Boolean, onClick: () -> Unit) {
    val primary = MaterialTheme.colorScheme.primary
    Box(
        Modifier.selectable(selected, role = Role.Tab, onClick = onClick).heightIn(min = 48.dp)
            .drawBehind { if (selected) drawRect(primary, Offset(0f, size.height - 2.dp.toPx()), Size(size.width, 2.dp.toPx())) }
            .padding(horizontal = 10.dp),
        Alignment.Center,
    ) {
        Text(label, style = MaterialTheme.typography.labelLarge, color = if (selected) MaterialTheme.colorScheme.onSurface else MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

/** The box the markdown is written in. */
@Composable
internal fun BodyBox(text: String, onChange: (String) -> Unit, modifier: Modifier = Modifier) {
    val colours = MaterialTheme.colorScheme
    val hint = LocalTexts.current["work:docs.placeholder"]
    BasicTextField(
        text,
        onChange,
        modifier.fillMaxWidth().semantics { contentDescription = hint },
        textStyle = MaterialTheme.typography.bodyLarge.copy(color = colours.onSurface),
        cursorBrush = SolidColor(colours.primary),
        keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Sentences),
    ) { field ->
        Box(Modifier.fillMaxSize().padding(horizontal = 16.dp, vertical = 10.dp)) {
            if (text.isEmpty()) Text(hint, style = MaterialTheme.typography.bodyLarge, color = colours.onSurfaceVariant)
            field()
        }
    }
}

/** A question of the core before something is lost. The confirming button is the one that loses it. */
@Composable
internal fun AskDialog(question: Question, onAnswer: (Boolean) -> Unit) {
    AlertDialog(
        { onAnswer(false) },
        confirmButton = { TextButton({ onAnswer(true) }) { Text(question.confirm, color = MaterialTheme.colorScheme.error) } },
        dismissButton = { TextButton({ onAnswer(false) }) { Text(question.cancel) } },
        title = { Text(question.title, style = MaterialTheme.typography.titleMedium) },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState()), Arrangement.spacedBy(8.dp)) {
                Text(question.body, style = MaterialTheme.typography.bodyMedium)
                question.warning?.let { Text(it, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.error) }
            }
        },
        shape = CardShape,
        containerColor = MaterialTheme.colorScheme.surfaceContainer,
    )
}
