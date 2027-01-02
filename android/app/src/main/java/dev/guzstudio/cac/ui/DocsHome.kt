package dev.guzstudio.cac.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.FilterChip
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.guzstudio.cac.R
import dev.guzstudio.cac.data.CoreRepository
import dev.guzstudio.cac.data.Stage
import kotlinx.coroutines.launch
import uniffi.cac_core.DocTreeItem
import uniffi.cac_core.DocTreeRow

/**
 * The documentation of the organization: the tree of spaces with the pages of
 * each document, and what needs attention. The web shows a table of five
 * columns here, which on a phone is cut after the second.
 */
@Composable
internal fun DocsHome(repository: CoreRepository, stage: Stage.Ready, onBack: () -> Unit) {
    val texts = LocalTexts.current
    val scope = rememberCoroutineScope()
    var query by rememberSaveable { mutableStateOf("") }
    var attention by rememberSaveable { mutableStateOf(false) }
    val tick = repository.ticks()
    val rows by produceState<List<DocTreeRow>?>(null, tick, query, texts.locale) { value = repository.core().docTreeRows(query, texts.locale) }
    val flagged by produceState(emptyList(), tick, query, texts.locale) { value = repository.core().docAttention(query, texts.locale) }

    Column(Modifier.fillMaxSize()) {
        DocBar(texts["work:docIndex.title"], onBack)
        Field(query, { query = it }, Modifier.padding(horizontal = 16.dp), placeholder = texts["work:docIndex.filter"], icon = R.drawable.ic_search)
        FilterChip(
            attention,
            { attention = !attention },
            { Text(texts["work:docIndex.needsAttention"]) },
            Modifier.padding(horizontal = 16.dp, vertical = 4.dp),
        )
        LazyColumn(Modifier.weight(1f), contentPadding = PaddingValues(bottom = 24.dp)) {
            val all = rows
            when {
                all == null || stage.tree.loading && stage.tree.spaces.isEmpty() -> skeleton(texts)
                attention -> {
                    if (flagged.isEmpty()) message(texts["work:docIndex.nothing"])
                    items(flagged, key = { "${it.kind}-${it.id}" }) { row ->
                        Column(
                            Modifier.fillMaxWidth().clickable(role = Role.Button) { scope.launch { repository.core().openDoc(row.id) } }
                                .heightIn(min = 56.dp).padding(horizontal = 16.dp, vertical = 8.dp),
                            Arrangement.spacedBy(2.dp),
                        ) {
                            Text(row.name, style = MaterialTheme.typography.bodyMedium, fontWeight = FontWeight.Medium)
                            Text(row.path, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                            Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                                Text(
                                    row.owner ?: texts["work:docs.noOwner"],
                                    style = MaterialTheme.typography.bodySmall,
                                    color = if (row.owner == null) LocalPalette.current.destructive else MaterialTheme.colorScheme.onSurfaceVariant,
                                )
                                Text(row.reviewed, style = MaterialTheme.typography.bodySmall, color = if (row.stale) LocalPalette.current.warning else MaterialTheme.colorScheme.onSurfaceVariant)
                            }
                        }
                    }
                }
                else -> {
                    if (all.isEmpty()) message(texts["work:docIndex.nothing"])
                    items(all, key = { "${it.item}-${it.ownerId}-${it.id}" }) { row ->
                        TreeRow(
                            row,
                            onOpen = {
                                scope.launch {
                                    val core = repository.core()
                                    if (row.item == DocTreeItem.PAGE) core.openDocPage(row.ownerId, row.id) else core.openDoc(row.ownerId)
                                }
                            },
                            onToggle = {
                                scope.launch {
                                    val core = repository.core()
                                    if (row.item == DocTreeItem.PAGE) core.toggleDocPage(row.id) else core.toggleDocNode(row.ownerKind, row.id)
                                }
                            },
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun TreeRow(row: DocTreeRow, onOpen: () -> Unit, onToggle: () -> Unit) {
    val quiet = MaterialTheme.colorScheme.onSurfaceVariant
    // Repository files are read from the web and the desktop for now.
    if (row.item != DocTreeItem.NODE && row.item != DocTreeItem.PAGE && row.item != DocTreeItem.HOME) return
    Row(
        Modifier.fillMaxWidth().clickable(role = Role.Button, onClick = onOpen).heightIn(min = 48.dp).padding(start = (4 + row.depth.toInt() * 16).dp, end = 16.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (row.expandable) {
            IconButton(onToggle) {
                Icon(painterResource(if (row.open) R.drawable.ic_doc_chevron_down else R.drawable.ic_doc_chevron), opens(row.open, row.title), Modifier.size(18.dp), quiet)
            }
        } else {
            Box(Modifier.width(48.dp))
        }
        val space = row.item == DocTreeItem.NODE && row.depth == 0u
        if (space) Box(Modifier.padding(end = 10.dp).size(10.dp).background(spaceColour(row.color) ?: quiet, RoundedCornerShape(3.dp)))
        if (row.item == DocTreeItem.PAGE || row.item == DocTreeItem.HOME) Icon(painterResource(R.drawable.ic_doc_page), null, Modifier.padding(end = 10.dp).size(16.dp), quiet)
        Text(
            row.title,
            Modifier.weight(1f),
            // A node with nothing written is there to be written, not to be read.
            color = if (row.item == DocTreeItem.NODE && !row.written) quiet else Color.Unspecified,
            style = MaterialTheme.typography.bodyMedium,
            fontWeight = if (row.active || row.onPath || space) FontWeight.Medium else null,
            maxLines = 2,
            overflow = TextOverflow.Ellipsis,
        )
        if (row.item == DocTreeItem.NODE && row.written) Icon(painterResource(R.drawable.ic_doc_page), null, Modifier.size(16.dp), quiet)
    }
}

/** What the chevron of a branch is called: not the name of the branch, which is the row's. */
@Composable
internal fun opens(open: Boolean, title: String): String = LocalTexts.current.resource(if (open) R.string.doc_collapse else R.string.doc_expand).format(title)

/** The colour of a space as the server keeps it (`#rrggbb`); `null` if it has none. */
private fun spaceColour(hex: String): Color? = runCatching { Color(android.graphics.Color.parseColor(hex)) }.getOrNull()

/** The bar of a screen that is on top of another: back, what it is, and what can be done. */
@Composable
internal fun DocBar(title: String, onBack: () -> Unit, actions: @Composable () -> Unit = {}) {
    Row(Modifier.fillMaxWidth().heightIn(min = 56.dp).padding(horizontal = 4.dp), verticalAlignment = Alignment.CenterVertically) {
        IconButton(onBack) { Icon(painterResource(R.drawable.ic_back), LocalTexts.current.resource(R.string.back), Modifier.size(22.dp)) }
        Text(title, Modifier.weight(1f).padding(horizontal = 4.dp), style = MaterialTheme.typography.titleMedium, maxLines = 2, overflow = TextOverflow.Ellipsis)
        actions()
    }
}
