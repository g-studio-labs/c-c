package dev.guzstudio.cac.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Checkbox
import androidx.compose.material3.DatePicker
import androidx.compose.material3.DatePickerDialog
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberDatePickerState
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import dev.guzstudio.cac.R
import dev.guzstudio.cac.core.CacCore
import dev.guzstudio.cac.core.CacException
import dev.guzstudio.cac.core.errorPhrase
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneOffset
import uniffi.cac_core.Choice
import uniffi.cac_core.Locale
import uniffi.cac_core.TaskSheet

/** The property of the task being changed. */
internal enum class Editing { STATUS, PRIORITY, DUE, ASSIGNEES, TITLE, DESCRIPTION }

internal val Priorities = listOf("urgent", "high", "normal", "low", "none")

/**
 * The picker of [editing]. [change] sends a change to the core and says why if
 * it is refused; the sheet is painted again from what the core answers.
 */
@Composable
internal fun TaskEditor(
    editing: Editing,
    sheet: TaskSheet,
    assignees: List<Choice>,
    change: (refusal: ((Locale, CacException) -> String)?, suspend CacCore.() -> Unit) -> Unit,
    onDismiss: () -> Unit,
) {
    val texts = LocalTexts.current
    fun choose(what: suspend CacCore.() -> Unit) {
        onDismiss()
        change(null, what)
    }
    if (editing == Editing.DUE) {
        DueDialog(sheet.dueDay, onDismiss) { day -> choose { setTaskDue(day) } }
        return
    }
    Sheet(onDismiss) {
        Column(Modifier.verticalScroll(rememberScrollState()).padding(bottom = 24.dp)) {
            when (editing) {
                Editing.STATUS -> {
                    Heading(texts["work:task.moveToColumn"])
                    if (sheet.statusChoices.isEmpty()) Note(texts["work:task.loadingColumns"])
                    var core: CacCore? = null
                    for (choice in sheet.statusChoices) {
                        Pick(choice.name, choice.current, choice.allowed || choice.current, choice.reason.takeUnless { choice.allowed || choice.current }) {
                            if (choice.current) onDismiss()
                            else {
                                onDismiss()
                                change({ locale, error -> core!!.taskStatusError(locale, error, choice.id) }) {
                                    core = this
                                    setTaskStatus(choice.id)
                                }
                            }
                        }
                    }
                }
                Editing.PRIORITY -> {
                    Heading(texts["work:board.priority"])
                    for (priority in Priorities) {
                        Pick(texts["work:taskPriority.$priority"], priority == sheet.priority) { choose { setTaskPriority(priority) } }
                    }
                }
                Editing.ASSIGNEES -> {
                    Heading(texts["work:task.assignees"])
                    for (person in assignees) {
                        Row(
                            Modifier.fillMaxWidth().toggleable(person.chosen, role = Role.Checkbox) { change(null) { toggleTaskAssignee(person.id) } }
                                .heightIn(min = 48.dp).padding(horizontal = 18.dp),
                            Arrangement.spacedBy(12.dp),
                            Alignment.CenterVertically,
                        ) {
                            Text(person.name, Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium)
                            Checkbox(person.chosen, null)
                        }
                    }
                }
                Editing.DUE, Editing.TITLE, Editing.DESCRIPTION -> Unit
            }
        }
    }
}

@Composable
internal fun Heading(text: String) {
    Text(text, Modifier.padding(horizontal = 18.dp, vertical = 8.dp).semantics { heading() }, style = MaterialTheme.typography.titleMedium)
}

@Composable
private fun Note(text: String) {
    Text(text, Modifier.padding(horizontal = 18.dp, vertical = 12.dp), MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.bodyMedium)
}

/** One of several; one that cannot be taken says why. */
@Composable
internal fun Pick(name: String, chosen: Boolean, enabled: Boolean = true, reason: String? = null, onClick: () -> Unit) {
    val colours = MaterialTheme.colorScheme
    Row(
        Modifier.fillMaxWidth().clickable(enabled, role = Role.RadioButton, onClick = onClick).heightIn(min = 48.dp).padding(horizontal = 18.dp, vertical = 8.dp),
        Arrangement.spacedBy(12.dp),
        Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Text(name, style = MaterialTheme.typography.bodyMedium, color = if (enabled) colours.onSurface else colours.onSurfaceVariant)
            reason?.let { Text(it, style = MaterialTheme.typography.bodySmall, color = colours.onSurfaceVariant) }
        }
        if (chosen) Icon(painterResource(R.drawable.ic_check), null, Modifier.size(18.dp), colours.primary) else Spacer(Modifier.size(18.dp))
    }
}

/** The calendar works with days as midnight UTC, which is what a due date is. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun DueDialog(day: String?, onDismiss: () -> Unit, onPick: (String?) -> Unit) {
    val texts = LocalTexts.current
    val state = rememberDatePickerState(day?.let { LocalDate.parse(it).atStartOfDay(ZoneOffset.UTC).toInstant().toEpochMilli() })
    DatePickerDialog(
        onDismiss,
        confirmButton = {
            TextButton(
                { state.selectedDateMillis?.let { onPick(Instant.ofEpochMilli(it).atZone(ZoneOffset.UTC).toLocalDate().toString()) } },
                enabled = state.selectedDateMillis != null,
            ) { Text(texts["work:task.save"]) }
        },
        dismissButton = {
            Row {
                if (day != null) TextButton({ onPick(null) }) { Text(texts["common:last.clearDate"]) }
                TextButton(onDismiss) { Text(texts["work:task.cancel"]) }
            }
        },
    ) {
        DatePicker(state, Modifier.verticalScroll(rememberScrollState()))
    }
}

/** Sends a change; a refusal is told with [fallback]'s words or with [refusal]'s. */
internal suspend fun CacCore.attempt(locale: Locale, refusal: ((Locale, CacException) -> String)?, what: suspend CacCore.() -> Unit): String? = try {
    what()
    null
} catch (error: CacException) {
    refusal?.invoke(locale, error) ?: errorPhrase(locale, error, "common:misc.errSave")
}
