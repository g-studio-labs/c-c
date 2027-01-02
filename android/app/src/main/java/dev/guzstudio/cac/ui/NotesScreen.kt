package dev.guzstudio.cac.ui

import android.content.Intent
import androidx.activity.compose.BackHandler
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
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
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
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.core.net.toUri
import dev.guzstudio.cac.R
import dev.guzstudio.cac.core.CacCore
import dev.guzstudio.cac.core.NoteEditView
import dev.guzstudio.cac.core.NotesView
import dev.guzstudio.cac.core.noteOfLink
import dev.guzstudio.cac.data.CoreRepository
import dev.guzstudio.cac.data.Stage
import kotlinx.coroutines.launch
import uniffi.cac_core.NoteLink

/** The personal notes: their tree, one that is read, or one that is written. */
@Composable
internal fun NotesScreen(repository: CoreRepository, stage: Stage.Ready, onClose: () -> Unit) {
    val texts = LocalTexts.current
    val scope = rememberCoroutineScope()
    fun act(what: suspend CacCore.() -> Unit) {
        scope.launch { repository.core().what() }
    }
    val tick = repository.ticks()
    val view by produceState<NotesView?>(null, tick, texts.locale, stage.visit) {
        value = repository.core().notesView(texts.locale).takeIf { it.visit == stage.visit }
    }
    LaunchedEffect(stage.visit) { repository.core().openNotes() }
    val now = view
    val edit = now?.edit
    fun back() {
        when {
            edit != null -> act { cancelNoteEdit() }
            now?.openId != null -> act { closeNote() }
            now?.trashOpen == true -> act { closeNoteTrash() }
            else -> onClose()
        }
    }
    BackHandler { back() }

    Column(Modifier.fillMaxSize()) {
        when {
            edit != null -> NoteEditor(repository, edit, ::back)
            now?.openId != null -> NoteReader(repository, now, ::back)
            now?.trashOpen == true -> NoteTrashList(repository, now, ::back)
            else -> NoteTree(repository, now, ::back)
        }
    }
    now?.question?.let { question -> AskDialog(question) { yes -> act { answerNoteQuestion(yes) } } }
}

/** What went wrong, or where a text another device beat was kept: said until it is tapped. */
@Composable
private fun NoteNotices(repository: CoreRepository, view: NotesView) {
    val scope = rememberCoroutineScope()
    view.problem?.let {
        Box(
            Modifier.fillMaxWidth().background(MaterialTheme.colorScheme.errorContainer)
                .clickable(role = Role.Button) { scope.launch { repository.core().dismissNoteProblem() } }.heightIn(min = 48.dp).padding(horizontal = 16.dp),
            Alignment.CenterStart,
        ) { Text(it, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.error) }
    }
    view.conflict?.let {
        Box(
            Modifier.fillMaxWidth().background(LocalPalette.current.muted)
                .clickable(role = Role.Button) {
                    scope.launch {
                        val core = repository.core()
                        core.dismissNoteConflict()
                        view.conflictId?.let { id -> core.openNote(id) }
                    }
                }.heightIn(min = 48.dp).padding(horizontal = 16.dp, vertical = 8.dp),
            Alignment.CenterStart,
        ) { Text(it, style = MaterialTheme.typography.bodyMedium) }
    }
}

@Composable
private fun NoteTree(repository: CoreRepository, view: NotesView?, onBack: () -> Unit) {
    val texts = LocalTexts.current
    val scope = rememberCoroutineScope()
    fun act(what: suspend CacCore.() -> Unit) {
        scope.launch { repository.core().what() }
    }
    var query by rememberSaveable { mutableStateOf("") }
    LaunchedEffect(query) { repository.core().searchNotes(query) }
    DocBar(texts["work:notes.title"], onBack) {
        IconButton({ act { openNoteTrash() } }) { Icon(painterResource(R.drawable.ic_trash), texts["work:notes.trash"], Modifier.size(20.dp)) }
        IconButton({ act { createNote(null) } }) { Icon(painterResource(R.drawable.ic_note_new), texts["work:notes.newPage"], Modifier.size(22.dp)) }
    }
    view?.let { NoteNotices(repository, it) }
    Box(Modifier.padding(horizontal = 16.dp, vertical = 4.dp)) {
        Field(query, { query = it }, placeholder = texts["work:notes.searchNotes"], icon = R.drawable.ic_search)
    }
    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 24.dp)) {
        when {
            view == null || !view.treeLoaded && view.problem == null -> skeleton(texts)
            query.isNotBlank() -> {
                val failed = view.searchFailed
                if (failed != null) message(failed)
                else if (view.searchResults.isEmpty() && !view.searching) message(texts["work:docIndex.nothing"])
                items(view.searchResults, key = { it.id }) { NoteLine(it, R.drawable.ic_doc_page) { act { openNote(it.id) } } }
            }
            else -> {
                if (view.rows.isEmpty() && view.treeLoaded) message(texts["work:notes.noPages"])
                items(view.rows, key = { it.id }) { row ->
                    Row(
                        Modifier.fillMaxWidth().clickable(role = Role.Button) { act { openNote(row.id) } }.heightIn(min = 48.dp)
                            .padding(start = (4 + row.depth.toInt() * 16).dp, end = 16.dp, top = 4.dp, bottom = 4.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        if (row.expandable) {
                            IconButton({ act { toggleNoteFold(row.id) } }) {
                                Icon(
                                    painterResource(if (row.open) R.drawable.ic_doc_chevron_down else R.drawable.ic_doc_chevron),
                                    opens(row.open, row.title),
                                    Modifier.size(18.dp),
                                    MaterialTheme.colorScheme.onSurfaceVariant,
                                )
                            }
                        } else {
                            Box(Modifier.width(48.dp))
                        }
                        Text(row.title, Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium, maxLines = 2, overflow = TextOverflow.Ellipsis)
                        if (row.favorite) Icon(painterResource(R.drawable.ic_note_starred), texts["work:notes.favorites"], Modifier.size(14.dp), LocalPalette.current.warning)
                    }
                }
            }
        }
    }
}

@Composable
private fun NoteTrashList(repository: CoreRepository, view: NotesView, onBack: () -> Unit) {
    val texts = LocalTexts.current
    val scope = rememberCoroutineScope()
    fun act(what: suspend CacCore.() -> Unit) {
        scope.launch { repository.core().what() }
    }
    DocBar(texts["work:notes.trash"], onBack) {
        if (view.trash.isNotEmpty()) TextButton({ act { askEmptyNoteTrash() } }) { Text(texts["work:notes.emptyTrash"], color = MaterialTheme.colorScheme.error) }
    }
    NoteNotices(repository, view)
    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 24.dp)) {
        if (view.trash.isEmpty()) {
            // A trash that could not be read is not an empty one.
            if (view.trashLoading) skeleton(texts) else if (view.problem == null) message(texts["work:notes.trashEmpty"])
        }
        items(view.trash, key = { it.id }) { row ->
            Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 6.dp)) {
                Text(row.title, style = MaterialTheme.typography.bodyMedium)
                if (row.deleted.isNotEmpty()) Text(row.deleted, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    TextButton({ act { restoreNote(row.id) } }, Modifier.heightIn(min = 48.dp)) { Text(texts["work:notes.restore"]) }
                    TextButton({ act { askPurgeNote(row.id) } }, Modifier.heightIn(min = 48.dp)) { Text(texts["work:notes.deleteForever"], color = MaterialTheme.colorScheme.error) }
                }
            }
        }
    }
}

@Composable
private fun NoteLine(link: NoteLink, icon: Int, onClick: () -> Unit) {
    Row(
        Modifier.fillMaxWidth().clickable(role = Role.Button, onClick = onClick).heightIn(min = 48.dp).padding(horizontal = 16.dp, vertical = 6.dp),
        Arrangement.spacedBy(10.dp),
        Alignment.CenterVertically,
    ) {
        Icon(painterResource(icon), null, Modifier.size(16.dp), MaterialTheme.colorScheme.onSurfaceVariant)
        Column {
            Text(link.title, style = MaterialTheme.typography.bodyMedium)
            if (link.excerpt.isNotBlank()) Text(link.excerpt, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 2, overflow = TextOverflow.Ellipsis)
        }
    }
}

@Composable
private fun NoteReader(repository: CoreRepository, view: NotesView, onBack: () -> Unit) {
    val texts = LocalTexts.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    fun act(what: suspend CacCore.() -> Unit) {
        scope.launch { repository.core().what() }
    }
    val id = view.openId ?: return
    val follow: (String) -> Unit = { href ->
        val note = noteOfLink(href)
        when {
            note != null -> act { openNote(note) }
            href.startsWith("http://") || href.startsWith("https://") -> runCatching { context.startActivity(Intent(Intent.ACTION_VIEW, href.toUri())) }
        }
    }
    DocBar(view.title, onBack) {
        if (view.editable) {
            IconButton({ act { toggleNoteFavorite(id) } }) {
                Icon(
                    painterResource(if (view.favorite) R.drawable.ic_note_starred else R.drawable.ic_note_star),
                    texts[if (view.favorite) "work:notes.removeFavorite" else "work:notes.addFavorite"],
                    Modifier.size(20.dp),
                    if (view.favorite) LocalPalette.current.warning else MaterialTheme.colorScheme.onSurface,
                )
            }
            IconButton({ act { startNoteEdit() } }) { Icon(painterResource(R.drawable.ic_pencil), texts["work:docs.edit"], Modifier.size(20.dp)) }
            IconButton({ act { askDeleteNote(id) } }) { Icon(painterResource(R.drawable.ic_trash), texts["work:notes.delete"], Modifier.size(20.dp)) }
        }
    }
    NoteNotices(repository, view)
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(bottom = 32.dp)) {
        val body = view.body
        if (body != null) {
            Box(Modifier.padding(horizontal = 16.dp, vertical = 8.dp)) {
                if (body.isBlank()) {
                    Text(texts["work:docs.emptyPage"], style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                } else {
                    Prose(body, follow, image = { url, alt -> DocImage(repository, url, alt) })
                }
            }
        }
        for ((title, links) in listOf("work:notes.subpages" to view.children, "work:notes.linkedFrom" to view.backlinks)) {
            if (links.isNotEmpty()) {
                Text(
                    texts[title],
                    Modifier.padding(start = 16.dp, end = 16.dp, top = 20.dp).semantics { heading() },
                    style = MaterialTheme.typography.labelMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                for (link in links) NoteLine(link, R.drawable.ic_doc_page) { act { openNote(link.id) } }
            }
        }
        if (body != null) {
            Row(
                Modifier.fillMaxWidth().clickable(role = Role.Button) { act { createNote(id) } }.heightIn(min = 48.dp).padding(horizontal = 16.dp),
                Arrangement.spacedBy(10.dp),
                Alignment.CenterVertically,
            ) {
                Icon(painterResource(R.drawable.ic_note_new), null, Modifier.size(16.dp), MaterialTheme.colorScheme.primary)
                Text(texts["work:notes.newSubpage"], style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.primary)
            }
        }
    }
}

@Composable
private fun NoteEditor(repository: CoreRepository, edit: NoteEditView, onBack: () -> Unit) {
    val texts = LocalTexts.current
    val scope = rememberCoroutineScope()
    fun act(what: suspend CacCore.() -> Unit) {
        scope.launch { repository.core().what() }
    }
    var title by remember(edit.session) { mutableStateOf(edit.title) }
    var body by remember(edit.session) { mutableStateOf(edit.body) }
    DocBar(title.ifBlank { texts["work:notes.untitled"] }, onBack) {
        val locale = texts.locale
        Button({ act { saveNote(locale) } }, Modifier.padding(end = 8.dp).heightIn(min = 48.dp), enabled = edit.canSave, shape = ControlShape) { Text(texts["work:docs.save"]) }
    }
    val small = MaterialTheme.typography.bodySmall
    edit.status?.let { Text(it, Modifier.padding(horizontal = 16.dp), MaterialTheme.colorScheme.onSurfaceVariant, style = small) }
    edit.error?.let {
        Text(it, Modifier.fillMaxWidth().background(MaterialTheme.colorScheme.errorContainer).padding(horizontal = 16.dp, vertical = 10.dp), MaterialTheme.colorScheme.error, style = small)
    }
    Row(Modifier.padding(horizontal = 6.dp).selectableGroup()) {
        Mode(texts["work:docs.write"], !edit.previewing) { act { showNotePreview(false) } }
        Mode(texts["work:docs.preview"], edit.previewing) { act { showNotePreview(true) } }
    }
    if (edit.previewing) {
        Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(16.dp)) {
            Prose(body, {}, image = { url, alt -> DocImage(repository, url, alt) })
        }
    } else {
        Box(Modifier.padding(horizontal = 16.dp, vertical = 4.dp)) {
            Field(
                title,
                {
                    title = it
                    act { draftNoteTitle(edit.session, it) }
                },
                placeholder = texts["work:docs.pageTitle"],
                keyboard = KeyboardOptions(capitalization = KeyboardCapitalization.Sentences),
            )
        }
        BodyBox(
            body,
            {
                body = it
                act { draftNoteBody(edit.session, it) }
            },
            Modifier.fillMaxSize(),
        )
    }
}
