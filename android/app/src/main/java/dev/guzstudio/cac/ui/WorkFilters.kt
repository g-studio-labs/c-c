package dev.guzstudio.cac.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Badge
import androidx.compose.material3.BadgedBox
import androidx.compose.material3.FilterChip
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.unit.dp
import dev.guzstudio.cac.R
import dev.guzstudio.cac.core.unassignedFilter
import uniffi.cac_core.FilterOptions
import uniffi.cac_core.TaskFilter

/** [picks] are assignee, priority, tag, category and area, in that order; a shorter list is nothing picked. */
internal fun workFilter(query: String, picks: List<String>): TaskFilter {
    fun at(index: Int) = picks.getOrElse(index) { "" }
    return TaskFilter(query = query, assignee = at(0), priority = at(1), tag = at(2), category = at(3), area = at(4))
}

internal fun TaskFilter.narrows(): Boolean = listOf(query, assignee, priority, tag, category, area).any(String::isNotBlank)

internal fun FilterOptions.anything(): Boolean =
    assignees.isNotEmpty() || priorities.isNotEmpty() || tags.isNotEmpty() || categories.isNotEmpty() || areas.isNotEmpty()

@Composable
internal fun FilterButton(active: Int, onClick: () -> Unit) {
    val texts = LocalTexts.current
    BadgedBox(badge = { if (active > 0) Badge(containerColor = MaterialTheme.colorScheme.primary) { Text("$active") } }) {
        IconButton(onClick) {
            Icon(
                painterResource(R.drawable.ic_filters),
                texts["work:board.filter.title"],
                Modifier.size(20.dp),
                if (active > 0) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }
}

/** Every filter at once and one tap each: the web opens five pickers inside its sheet. */
@Composable
internal fun FilterSheet(options: FilterOptions, picks: List<String>, shown: Int, total: Int, onPicks: (List<String>) -> Unit, onDismiss: () -> Unit) {
    val texts = LocalTexts.current
    val unassigned = texts["work:board.filter.nobody"]
    val people = options.assignees.map { it.value to it.label }
    val groups = listOf(
        texts["work:board.filter.anyone"] to if (options.unassigned && people.isNotEmpty()) listOf(unassignedFilter() to unassigned) + people else people,
        texts["work:board.filter.anyPriority"] to options.priorities.map { it to texts["work:taskPriority.$it"] },
        texts["work:board.filter.anyTag"] to options.tags.map { it.value to it.label },
        texts["work:board.anyKind"] to options.categories.map { it to it },
        texts["work:board.anyArea"] to options.areas.map { it to it },
    )
    Sheet(onDismiss) {
        Column(Modifier.verticalScroll(rememberScrollState()).padding(start = 16.dp, end = 16.dp, bottom = 24.dp)) {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                Column(Modifier.weight(1f)) {
                    Text(texts["work:board.filter.title"], style = MaterialTheme.typography.titleMedium)
                    Text(
                        texts["work:board.filter.shown"].replace("{{shown}}", "$shown").replace("{{total}}", "$total"),
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                if (picks.any(String::isNotEmpty)) TextButton({ onPicks(picks.map { "" }) }) { Text(texts["work:board.filter.clear"]) }
            }
            groups.forEachIndexed { index, (any, choices) ->
                if (choices.isNotEmpty()) Chips(any, choices, picks[index]) { value -> onPicks(picks.toMutableList().also { it[index] = value }) }
            }
        }
    }
}

/** The first chip is the group's «any …», which also says what the group is about. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Chips(any: String, choices: List<Pair<String, String>>, picked: String, choose: (String) -> Unit) {
    FlowRow(Modifier.fillMaxWidth().padding(top = 12.dp), Arrangement.spacedBy(8.dp)) {
        FilterChip(picked.isEmpty(), { choose("") }, { Text(any, Modifier.padding(vertical = 6.dp)) })
        for ((value, label) in choices) FilterChip(picked == value, { choose(if (picked == value) "" else value) }, { Text(label, Modifier.padding(vertical = 6.dp)) })
    }
}
