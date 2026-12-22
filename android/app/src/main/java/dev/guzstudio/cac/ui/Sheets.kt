package dev.guzstudio.cac.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.clickable
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.guzstudio.cac.BuildConfig
import dev.guzstudio.cac.R
import dev.guzstudio.cac.core.initials
import dev.guzstudio.cac.core.orgHint
import dev.guzstudio.cac.data.Stage
import java.text.Normalizer
import uniffi.cac_core.FolderTree
import uniffi.cac_core.ListSummary
import uniffi.cac_core.ScopeKind
import uniffi.cac_core.WorkScope

@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun Sheet(onDismiss: () -> Unit, content: @Composable ColumnScope.() -> Unit) {
    ModalBottomSheet(
        onDismiss,
        sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true),
        shape = RoundedCornerShape(topStart = 14.dp, topEnd = 14.dp),
        containerColor = MaterialTheme.colorScheme.surfaceContainer,
        dragHandle = { Box(Modifier.padding(vertical = 10.dp).size(40.dp, 4.dp).background(MaterialTheme.colorScheme.onSurfaceVariant.copy(alpha = 0.3f), CircleShape)) },
        content = content,
    )
}

@Composable
internal fun SheetTitle(text: String) {
    Text(text, style = MaterialTheme.typography.titleMedium, modifier = Modifier.padding(horizontal = 16.dp, vertical = 6.dp).semantics { heading() })
}

@Composable
private fun Option(name: String, chosen: Boolean, hint: String? = null, onClick: () -> Unit) {
    val colours = MaterialTheme.colorScheme
    Row(
        Modifier.fillMaxWidth().padding(horizontal = 8.dp).clip(ControlShape).background(if (chosen) colours.primaryContainer else colours.surfaceContainer)
            .selectable(chosen, role = Role.RadioButton, onClick = onClick).heightIn(min = 48.dp).padding(horizontal = 10.dp, vertical = 6.dp),
        Arrangement.spacedBy(10.dp),
        Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Text(name, style = MaterialTheme.typography.bodyMedium, fontWeight = if (chosen) FontWeight.Medium else null, maxLines = 1, overflow = TextOverflow.Ellipsis)
            hint?.let { Text(it, style = MaterialTheme.typography.bodySmall, color = colours.onSurfaceVariant, maxLines = 1, overflow = TextOverflow.Ellipsis) }
        }
        if (chosen) Icon(painterResource(R.drawable.ic_check), null, Modifier.size(18.dp), colours.primary)
    }
}

private class Place(val label: String, val scope: WorkScope)
private class Area(val name: String, val places: List<Place>)

/** The spaces and their lists, those inside folders as «Folder / List». The same as `app/src/lib/scope-options.ts`. */
private fun areas(stage: Stage.Ready, wholeSpace: String): List<Area> {
    val org = stage.tree.orgId
    fun lists(folders: List<FolderTree>, lists: List<ListSummary>, prefix: String): List<Place> =
        lists.map { Place(prefix + it.name, WorkScope(ScopeKind.LIST, it.id, it.name, org)) } +
            folders.flatMap { lists(it.folders, it.lists, "$prefix${it.name} / ") }
    return stage.tree.spaces.map { space ->
        Area(space.name, listOf(Place(wholeSpace, WorkScope(ScopeKind.SPACE, space.id, space.name, org))) + lists(space.folders, space.lists, ""))
    }
}

private val Marks = Regex("\\p{Mn}+")
private fun fold(text: String) = Normalizer.normalize(text, Normalizer.Form.NFD).replace(Marks, "").lowercase()

/** Where My work looks: a search over the spaces and their lists. */
@Composable
internal fun ScopeSheet(stage: Stage.Ready, onDismiss: () -> Unit, onPick: (WorkScope?) -> Unit) {
    val texts = LocalTexts.current
    val now = stage.myWork.scope
    var query by remember { mutableStateOf("") }
    val all = remember(stage.tree, texts) { areas(stage, texts["work:myWork.wholeSpace"]) }
    val shown = remember(all, query) {
        val wanted = fold(query.trim())
        if (wanted.isEmpty()) all
        else all.map { area -> if (wanted in fold(area.name)) area else Area(area.name, area.places.filter { wanted in fold(it.label) }) }.filter { it.places.isNotEmpty() }
    }
    Sheet(onDismiss) {
        Column(Modifier.fillMaxHeight(0.8f)) {
            SheetTitle(texts["work:myWork.scopePicker"])
            Field(query, { query = it }, Modifier.padding(horizontal = 16.dp, vertical = 8.dp).testTag("scope-search"), placeholder = texts["work:myWork.scopeSearch"], icon = R.drawable.ic_search)
            LazyColumn(Modifier.weight(1f)) {
                if (query.isBlank()) item(key = "everywhere") { Option(texts["work:myWork.everywhere"], now == null) { onPick(null) } }
                for (area in shown) {
                    item(key = "area-${area.places.first().scope.id}") {
                        Text(
                            area.name,
                            style = MaterialTheme.typography.labelMedium,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            modifier = Modifier.padding(start = 18.dp, end = 18.dp, top = 14.dp, bottom = 4.dp).semantics { heading() },
                        )
                    }
                    items(area.places, key = { "${it.scope.kind}-${it.scope.id}" }) { place ->
                        Option(place.label, now?.kind == place.scope.kind && now.id == place.scope.id) { onPick(place.scope) }
                    }
                }
                if (shown.isEmpty()) message(texts["work:myWork.scopeNone"])
            }
        }
    }
}

/** «More»: the organization and the account. The rest of the web's sheet comes with each screen. */
@Composable
internal fun MoreSheet(stage: Stage.Inside, waiting: Long, onRequests: () -> Unit, onDismiss: () -> Unit, onDocs: () -> Unit, onOrg: (String) -> Unit, onLogOut: () -> Unit, onCalls: () -> Unit) {
    val texts = LocalTexts.current
    val quiet = MaterialTheme.colorScheme.onSurfaceVariant
    val session = stage.session
    Sheet(onDismiss) {
        Column(Modifier.verticalScroll(rememberScrollState())) {
            if (stage is Stage.Ready && stage.orgs.orgs.isNotEmpty()) {
                SheetTitle(texts["common:misc.organizations"])
                for (org in stage.orgs.orgs) {
                    val current = org.id == stage.orgs.currentOrgId
                    // The tree only knows the spaces of the organization in view.
                    val spaces = stage.tree.takeIf { it.orgId == org.id }?.spaces?.size ?: 0
                    val hint = remember(org, spaces, texts) { orgHint(org, spaces.toUInt(), texts.locale) }
                    Option(org.name, current, hint) { if (current) onDismiss() else onOrg(org.id) }
                }
                HorizontalDivider(Modifier.padding(top = 12.dp))
                Row(
                    Modifier.fillMaxWidth().padding(horizontal = 8.dp, vertical = 4.dp).clip(ControlShape).clickable(role = Role.Button, onClick = onCalls).heightIn(min = 48.dp).padding(horizontal = 10.dp),
                    Arrangement.spacedBy(12.dp),
                    Alignment.CenterVertically,
                ) {
                    Icon(painterResource(R.drawable.ic_phone), null, Modifier.size(18.dp), quiet)
                    Text(texts.resource(R.string.calls_title), style = MaterialTheme.typography.bodyMedium)
                }
                HorizontalDivider()
            }
            Row(
                Modifier.fillMaxWidth().padding(horizontal = 8.dp, vertical = 6.dp).clip(ControlShape).clickable(role = Role.Button, onClick = onRequests).heightIn(min = 48.dp).padding(horizontal = 10.dp),
                Arrangement.spacedBy(12.dp),
                Alignment.CenterVertically,
            ) {
                Icon(painterResource(R.drawable.ic_hand), null, Modifier.size(18.dp), quiet)
                Text(texts["nav:item.requests"], Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium)
                if (waiting > 0) Badge(if (waiting > 99) "99+" else waiting.toString())
            }
            Row(
                Modifier.fillMaxWidth().padding(horizontal = 8.dp, vertical = 6.dp).clip(ControlShape).clickable(role = Role.Button, onClick = onDocs).heightIn(min = 48.dp).padding(horizontal = 10.dp),
                Arrangement.spacedBy(12.dp),
                Alignment.CenterVertically,
            ) {
                Icon(painterResource(R.drawable.ic_doc_docs), null, Modifier.size(18.dp), quiet)
                Text(texts["work:docIndex.title"], style = MaterialTheme.typography.bodyMedium)
            }
            HorizontalDivider()
            Row(Modifier.padding(horizontal = 18.dp, vertical = 14.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
                Box(Modifier.size(40.dp).background(MaterialTheme.colorScheme.primaryContainer, CircleShape), Alignment.Center) {
                    Text(remember(session) { initials(session.name, session.username) }, style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.onPrimaryContainer)
                }
                Column {
                    Text(session.name?.takeIf(String::isNotBlank) ?: session.username, style = MaterialTheme.typography.titleSmall)
                    session.email?.let { Text(it, style = MaterialTheme.typography.bodySmall, color = quiet) }
                }
            }
            Row(
                Modifier.fillMaxWidth().padding(horizontal = 8.dp).clip(ControlShape).clickable(role = Role.Button, onClick = onLogOut).heightIn(min = 48.dp).padding(horizontal = 10.dp),
                Arrangement.spacedBy(12.dp),
                Alignment.CenterVertically,
            ) {
                Icon(painterResource(R.drawable.ic_log_out), null, Modifier.size(18.dp), quiet)
                Text(texts["nav:account.logOut"], style = MaterialTheme.typography.bodyMedium)
            }
            Text(
                texts["common:appMenu.version"].replace("{{version}}", BuildConfig.VERSION_NAME),
                style = MaterialTheme.typography.bodySmall,
                color = quiet,
                modifier = Modifier.padding(horizontal = 18.dp, vertical = 12.dp),
            )
        }
    }
}
