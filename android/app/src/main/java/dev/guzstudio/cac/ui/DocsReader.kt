package dev.guzstudio.cac.ui

import android.content.Intent
import android.graphics.BitmapFactory
import androidx.core.net.toUri
import androidx.compose.foundation.Image
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.guzstudio.cac.R
import dev.guzstudio.cac.core.DocPointsView
import dev.guzstudio.cac.core.DocView
import dev.guzstudio.cac.core.docLinkOf
import dev.guzstudio.cac.data.CoreRepository
import dev.guzstudio.cac.data.Stage
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.cac_core.DocLink

private enum class DocSheet { NONE, PAGES, CONTENTS }

/**
 * A document: its cover with the four tabs, or one of its pages. The header
 * scrolls away and the tabs stay: on the web both are fixed and leave half the
 * phone to read in.
 */
@OptIn(ExperimentalFoundationApi::class, ExperimentalMaterial3Api::class)
@Composable
internal fun DocReader(repository: CoreRepository, view: DocView, onBack: () -> Unit) {
    val texts = LocalTexts.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val navigator = LocalNavigator.current
    val target = view.target ?: return
    view.edit?.let {
        DocEditor(repository, it, view.pageTitle ?: target.name)
        return
    }
    var sheet by remember { mutableStateOf(DocSheet.NONE) }
    // Another page or tab starts at its top.
    val list = remember(target.id, view.onPage, view.pageTitle, view.tabs.firstOrNull { it.selected }?.key) { androidx.compose.foundation.lazy.LazyListState() }
    val follow: (String) -> Unit = { href ->
        val link = docLinkOf(href)
        when (link) {
            is DocLink.Web -> runCatching { context.startActivity(Intent(Intent.ACTION_VIEW, link.url.toUri())) }
            // A task is a screen of its own, on top of this one.
            is DocLink.Task -> navigator.open(Route.Task(link.id))
            else -> scope.launch { repository.core().followDocLink(href) }
        }
    }
    val image: @Composable (String, String) -> Unit = { url, alt -> DocImage(repository, url, alt) }

    var sent by remember { mutableStateOf(0) }
    val tick = repository.ticks()
    // Read again when the page changes, when something was sent from it and on any notice.
    var points by remember(view.pageId, view.visit) { mutableStateOf<DocPointsView?>(null) }
    LaunchedEffect(view.pageId, view.visit, sent, tick, texts.locale) {
        val read = if (view.onPage) repository.core().docPoints(texts.locale) else null
        // A read that fails keeps what was on screen, with the reason: replacing it took away the reply being written.
        points = if (read?.problem != null) points?.copy(problem = read.problem) ?: read else read
    }

    // Before the pieces go the header (only on the cover) and the tabs.
    val lead = if (view.onPage) 1 else 2
    LaunchedEffect(view.jumpPiece) {
        view.jumpPiece?.let {
            list.animateScrollToItem(it.toInt() + lead)
            repository.core().docJumpDone()
        }
    }

    Column(Modifier.fillMaxSize()) {
        DocBar(if (view.onPage) view.pageTitle.orEmpty() else target.name, onBack) {
            if (view.editable) IconButton({ scope.launch { repository.core().startDocEdit() } }) { Icon(painterResource(R.drawable.ic_pencil), texts["work:docs.edit"], Modifier.size(20.dp)) }
            if (view.hasPages || view.canAddPages) IconButton({ sheet = DocSheet.PAGES }) { Icon(painterResource(R.drawable.ic_doc_pages), texts["work:docs.pages"], Modifier.size(20.dp)) }
            if (view.contents.isNotEmpty()) IconButton({ sheet = DocSheet.CONTENTS }) { Icon(painterResource(R.drawable.ic_doc_contents), texts["work:docs.onThisPage"], Modifier.size(20.dp)) }
        }
        view.linkFailed?.let {
            Row(
                Modifier.fillMaxWidth().background(MaterialTheme.colorScheme.errorContainer).clickable(role = Role.Button) { scope.launch { repository.core().dismissDocLinkFailure() } }
                    .heightIn(min = 48.dp).padding(horizontal = 16.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) { Text(texts["common:last.openLinkFailed"], style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.error) }
        }
        LazyColumn(Modifier.weight(1f), list, PaddingValues(bottom = 32.dp)) {
            if (!view.onPage) {
                item(key = "header") { view.header?.let { Header(it) } }
                stickyHeader(key = "tabs") { Tabs(view) { key -> scope.launch { repository.core().showDocTab(key) } } }
            } else {
                item(key = "trail") {
                    Row(Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = 4.dp), verticalAlignment = Alignment.CenterVertically) {
                        Crumb(target.name) { scope.launch { repository.core().closeDocPage() } }
                        for (crumb in view.trail) {
                            Icon(painterResource(R.drawable.ic_doc_chevron), null, Modifier.size(14.dp), MaterialTheme.colorScheme.onSurfaceVariant)
                            Crumb(crumb.title) { scope.launch { repository.core().openDocPage(target.id, crumb.id) } }
                        }
                    }
                }
            }
            val reason = view.emptyReason
            if (reason != null) {
                if (view.loading && !view.failed) {
                    skeleton(texts)
                } else {
                    val offer = when {
                        view.failed -> texts["nav:updater.retry"]
                        view.editable -> texts["work:docs.writeIt"]
                        else -> null
                    }
                    message(if (view.failed) texts.resource(R.string.doc_load_failed) else texts[reason], offer) { scope.launch { if (view.failed) repository.core().refreshDoc() else repository.core().startDocEdit() } }
                }
            }
            items(view.pieces.size, key = { "piece-$it" }) { at ->
                val piece = view.pieces[at]
                Column(Modifier.fillMaxWidth().padding(start = 16.dp, end = 16.dp, top = if (piece.heading != null) 14.dp else 4.dp, bottom = 4.dp)) {
                    Prose(piece.text, follow, image = image)
                }
            }
            items(view.decisions, key = { "decision-${it.id}" }) { decision ->
                val quiet = MaterialTheme.colorScheme.onSurfaceVariant
                Column(
                    Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 5.dp).border(1.dp, MaterialTheme.colorScheme.outlineVariant, CardShape)
                        .padding(start = 14.dp, end = 14.dp, top = 14.dp, bottom = if (decision.originLink == null) 14.dp else 0.dp)
                        .alpha(if (decision.superseded) 0.6f else 1f),
                    Arrangement.spacedBy(6.dp),
                ) {
                    @OptIn(ExperimentalLayoutApi::class)
                    FlowRow(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                        val small = MaterialTheme.typography.bodySmall
                        Text(decision.date, style = small, color = quiet)
                        decision.author?.let { Text(it, style = small, color = quiet) }
                        if (decision.viaAgent) Text(texts["work:decisions.viaAgent"], style = small, color = quiet)
                        decision.tag?.let { Text(it, Modifier.background(LocalPalette.current.muted, CircleShape).padding(horizontal = 8.dp), style = small) }
                    }
                    Text(
                        decision.title,
                        Modifier.semantics { heading() },
                        style = MaterialTheme.typography.titleSmall,
                        textDecoration = if (decision.superseded) TextDecoration.LineThrough else null,
                    )
                    decision.note?.let { Text(it, style = MaterialTheme.typography.bodySmall, color = quiet) }
                    if (decision.body.isNotBlank()) Prose(decision.body, follow, image = image)
                    if (decision.appliesTo.isNotEmpty()) Text("${texts["work:decisions.appliesTo"]}: ${decision.appliesTo.joinToString(" · ")}", style = MaterialTheme.typography.bodySmall, color = quiet)
                    val link = decision.originLink
                    Column {
                        HorizontalDivider()
                        Box(
                            if (link == null) Modifier.padding(top = 10.dp) else Modifier.fillMaxWidth().clickable(role = Role.Button) { follow(link) }.heightIn(min = 48.dp),
                            Alignment.CenterStart,
                        ) {
                            Text(decision.origin, style = MaterialTheme.typography.bodySmall, color = if (link == null) quiet else MaterialTheme.colorScheme.primary)
                        }
                    }
                }
            }
            if (view.onPage) docPoints(repository, view.pageId.orEmpty(), points, texts) { sent++ }
            if (view.onPage && view.children.isNotEmpty()) {
                item(key = "children-title") { FooterTitle(texts["work:docs.childPages"]) }
                items(view.children, key = { "child-${it.id}" }) { child -> FooterLink(child.title) { scope.launch { repository.core().openDocPage(target.id, child.id) } } }
            }
            if (view.onPage && view.backlinks.isNotEmpty()) {
                item(key = "backlinks-title") { FooterTitle(texts["work:docs.referencedFrom"]) }
                items(view.backlinks.size, key = { "backlink-$it" }) { at ->
                    val link = view.backlinks[at]
                    FooterLink(listOfNotNull(link.title, link.place).joinToString(" · ")) { follow(link.link) }
                }
            }
        }
    }

    if (sheet != DocSheet.NONE) {
        ModalBottomSheet(
            { sheet = DocSheet.NONE },
            sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true),
            containerColor = MaterialTheme.colorScheme.surfaceContainer,
        ) {
            LazyColumn(Modifier.fillMaxWidth(), contentPadding = PaddingValues(bottom = 16.dp)) {
                if (sheet == DocSheet.PAGES) {
                    item(key = "home") {
                        SheetRow(texts["work:docs.home"], 0, !view.onPage) {
                            sheet = DocSheet.NONE
                            scope.launch { repository.core().closeDocPage() }
                        }
                    }
                    items(view.pageRows, key = { it.id }) { row ->
                        SheetRow(row.title, row.depth.toInt() + 1, row.active, if (row.hasChildren) row.open else null, { scope.launch { repository.core().toggleDocPage(row.id) } }) {
                            sheet = DocSheet.NONE
                            scope.launch { repository.core().openDocPage(target.id, row.id) }
                        }
                    }
                    if (view.canAddPages) {
                        val open = view.pageId
                        item(key = "new") {
                            SheetRow(texts["work:docs.newPage"], 0, false) {
                                sheet = DocSheet.NONE
                                scope.launch { repository.core().newDocPage(null) }
                            }
                        }
                        if (open != null) {
                            item(key = "new-inside") {
                                SheetRow(texts["work:docs.newSubpage"], 0, false) {
                                    sheet = DocSheet.NONE
                                    scope.launch { repository.core().newDocPage(open) }
                                }
                            }
                        }
                    }
                } else {
                    items(view.contents.size) { at ->
                        val entry = view.contents[at]
                        SheetRow(entry.text, entry.level.toInt() - 2, false) {
                            sheet = DocSheet.NONE
                            scope.launch { list.animateScrollToItem(entry.piece.toInt() + lead) }
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun Header(header: uniffi.cac_core.DocHeader) {
    val quiet = MaterialTheme.colorScheme.onSurfaceVariant
    val palette = LocalPalette.current
    val small = MaterialTheme.typography.bodySmall
    Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp), Arrangement.spacedBy(6.dp)) {
        @OptIn(ExperimentalLayoutApi::class)
        FlowRow(horizontalArrangement = Arrangement.spacedBy(14.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Row(horizontalArrangement = Arrangement.spacedBy(5.dp), verticalAlignment = Alignment.CenterVertically) {
                Icon(painterResource(R.drawable.ic_doc_owner), null, Modifier.size(14.dp), if (header.hasOwner) quiet else palette.destructive)
                Text(header.owner, style = small, color = if (header.hasOwner) quiet else palette.destructive)
            }
            Text(header.reviewed, style = small, color = if (header.stale) palette.warning else palette.success)
        }
        if (header.hasPinned) {
            Row(horizontalArrangement = Arrangement.spacedBy(5.dp), verticalAlignment = Alignment.CenterVertically) {
                Icon(painterResource(R.drawable.ic_doc_pin), null, Modifier.size(14.dp), quiet)
                Text(header.pinned, style = small, color = quiet)
            }
        }
        for (notice in listOfNotNull(header.staleNotice, header.reviewRequested, header.reviewNote, header.changesRequested, header.changesNote)) {
            Text(notice, style = small, color = palette.warning)
        }
    }
}

@Composable
private fun Tabs(view: DocView, onPick: (String) -> Unit) {
    val texts = LocalTexts.current
    val primary = MaterialTheme.colorScheme.primary
    Column(Modifier.background(MaterialTheme.colorScheme.background)) {
        Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).selectableGroup().padding(horizontal = 6.dp)) {
            for (tab in view.tabs) {
                Box(
                    Modifier.selectable(tab.selected, role = Role.Tab) { onPick(tab.key) }.heightIn(min = 48.dp)
                        .drawBehind { if (tab.selected) drawRect(primary, Offset(0f, size.height - 2.dp.toPx()), Size(size.width, 2.dp.toPx())) }
                        .padding(horizontal = 10.dp),
                    Alignment.Center,
                ) {
                    Text(
                        texts[tab.label],
                        // An empty tab is dimmed: where there is something is seen without opening each one.
                        Modifier.alpha(if (tab.empty && !tab.selected) 0.5f else 1f),
                        color = if (tab.selected) MaterialTheme.colorScheme.onSurface else MaterialTheme.colorScheme.onSurfaceVariant,
                        style = MaterialTheme.typography.labelLarge,
                        maxLines = 1,
                    )
                }
            }
        }
        HorizontalDivider()
    }
}

@Composable
private fun Crumb(title: String, onClick: () -> Unit) {
    Box(Modifier.clickable(role = Role.Button, onClick = onClick).heightIn(min = 48.dp).padding(horizontal = 12.dp), Alignment.Center) {
        Text(title, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1)
    }
}

@Composable
private fun FooterTitle(text: String) {
    Column(Modifier.padding(start = 16.dp, end = 16.dp, top = 24.dp)) {
        HorizontalDivider()
        Text(text, Modifier.padding(top = 16.dp).semantics { heading() }, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

@Composable
private fun FooterLink(title: String, onClick: () -> Unit) {
    Row(Modifier.fillMaxWidth().clickable(role = Role.Button, onClick = onClick).heightIn(min = 48.dp).padding(horizontal = 16.dp), Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
        Icon(painterResource(R.drawable.ic_doc_page), null, Modifier.size(16.dp), MaterialTheme.colorScheme.primary)
        Text(title, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.primary)
    }
}

@Composable
private fun SheetRow(title: String, depth: Int, chosen: Boolean, open: Boolean? = null, onToggle: () -> Unit = {}, onClick: () -> Unit) {
    val colours = MaterialTheme.colorScheme
    Row(
        Modifier.fillMaxWidth().background(if (chosen) colours.primaryContainer else colours.surfaceContainer).selectable(chosen, onClick = onClick)
            .heightIn(min = 48.dp).padding(start = (16 + depth.coerceAtLeast(0) * 16).dp, end = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(title, Modifier.weight(1f).padding(vertical = 8.dp), style = MaterialTheme.typography.bodyMedium, fontWeight = if (chosen) FontWeight.Medium else null, maxLines = 2, overflow = TextOverflow.Ellipsis)
        if (open != null) {
            IconButton(onToggle) { Icon(painterResource(if (open) R.drawable.ic_doc_chevron_down else R.drawable.ic_doc_chevron), opens(open, title), Modifier.size(18.dp), colours.onSurfaceVariant) }
        }
    }
}

/** The longest side a picture is decoded to: a screenshot of 8000 px must not fill the memory. */
private const val IMAGE_SIDE = 2048

/** A picture of this server, asked for with the session; anything else stays as a link. */
@Composable
internal fun DocImage(repository: CoreRepository, url: String, alt: String) {
    val texts = LocalTexts.current
    val bitmap by produceState<Result<android.graphics.Bitmap>?>(null, url) {
        value = runCatching {
            val bytes = repository.core().docImage(url)
            withContext(Dispatchers.Default) {
                val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
                BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
                var sample = 1
                while (maxOf(bounds.outWidth, bounds.outHeight) / sample > IMAGE_SIDE) sample *= 2
                checkNotNull(BitmapFactory.decodeByteArray(bytes, 0, bytes.size, BitmapFactory.Options().apply { inSampleSize = sample }))
            }
        }
    }
    val loaded = bitmap
    val picture = loaded?.getOrNull()
    when {
        picture != null -> Image(picture.asImageBitmap(), alt, Modifier.fillMaxWidth(), contentScale = ContentScale.FillWidth)
        loaded == null -> Box(Modifier.fillMaxWidth().height(120.dp).background(LocalPalette.current.muted, ControlShape))
        else -> Row(Modifier.border(1.dp, MaterialTheme.colorScheme.outlineVariant, ControlShape).padding(12.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
            Icon(painterResource(R.drawable.ic_doc_image_off), null, Modifier.size(16.dp), MaterialTheme.colorScheme.onSurfaceVariant)
            Text(texts["common:last.imageGoneNamed"].replace("{{name}}", alt.ifBlank { url }), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }
}
