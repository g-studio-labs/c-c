//! Documents as a page that saves by itself reads and writes them: the web
//! app and the Tauri one.
//!
//! The native app edits with a «Save» button and asks before leaving
//! (`docs.rs`, `notes.rs`). There the text goes out on its own every moment, a
//! note written with no network waits its turn, and a document opens by its
//! link whatever organization it is of. That is this module. What lands where
//! when something is dropped, and so on, is the same code in both.
//!
//! There is one list of things to ask for ([`LibraryAsk`]) and one way in
//! ([`Library::ask`]), so that each platform has one function to offer. What
//! only the screen knows (the draft in the editor and its clock, which tab a
//! link asked for) stays in the screen.

mod document;
mod notes;
mod pages;
mod repo;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::doc_pages::DocPageItem;
use crate::notes::NoteTreeItem;
use crate::stream::ServerEvent;
use crate::{ApiError, Core};

pub(crate) use notes::NoteDesk;

/// The node a document hangs from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
pub struct LibraryOwner {
    pub kind: LibraryOwnerKind,
    pub id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[serde(rename_all = "lowercase")]
pub enum LibraryOwnerKind {
    Space,
    Folder,
    List,
}

impl LibraryOwner {
    fn kind(&self) -> &'static str {
        match self.kind {
            LibraryOwnerKind::Space => "space",
            LibraryOwnerKind::Folder => "folder",
            LibraryOwnerKind::List => "list",
        }
    }

    fn path(&self) -> String {
        format!("/api/v1/docs/{}/{}", self.kind(), self.id)
    }

    fn key(&self) -> String {
        format!("{}:{}", self.kind(), self.id)
    }
}

/// Where something lands relative to what it was dropped on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[serde(rename_all = "lowercase")]
pub enum LibraryDrop {
    Before,
    After,
    Inside,
}

impl From<LibraryDrop> for crate::tree::DropWhere {
    fn from(at: LibraryDrop) -> Self {
        match at {
            LibraryDrop::Before => Self::Before,
            LibraryDrop::After => Self::After,
            LibraryDrop::Inside => Self::Inside,
        }
    }
}

/// The new place of a page, as the server takes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[serde(rename_all = "camelCase")]
pub struct LibraryMove {
    /// `null` is the front page, and has to be said.
    pub parent_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before_id: Option<String>,
}

/// Everything that can be asked for.
///
/// `turn` goes with what changes what is being looked at. The screen shows
/// that at once and numbers it; the state says which number it already counts
/// with, so that one told from before does not take the screen back.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[serde(tag = "ask", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum LibraryAsk {
    LoadNotes,
    OpenNote { id: String, turn: u64 },
    CloseNote { turn: u64 },
    CreateNote { parent_id: Option<String>, title: String },
    RenameNote { id: String, title: String },
    ToggleNoteFavorite { id: String },
    /// `from` is the version the editor took its text from.
    SaveNote { id: String, body: String, from: Option<String>, turn: u64 },
    /// Sends what was written with no network.
    DrainNotes,
    DismissNoteConflict,
    DeleteNote { id: String },
    LoadNoteTrash,
    RestoreNote { id: String },
    PurgeNote { id: String },
    EmptyNoteTrash,
    DropNote { id: String, target: String, at: LibraryDrop },
    StepNote { id: String, up: bool },
    FindNotes { query: String },
    /// What an earlier version kept outside the core.
    AdoptNotes {
        #[cfg_attr(feature = "ts", tsify(type = "unknown"))]
        record: Value,
    },

    LoadDocMarks { org_id: String },
    OpenDoc { owner: LibraryOwner, turn: u64 },
    CloseDoc { turn: u64 },
    PatchDoc {
        owner: LibraryOwner,
        #[cfg_attr(feature = "ts", tsify(type = "unknown"))]
        fields: Value,
    },
    SaveDocTab { owner: LibraryOwner, tab: String, body: String, base_hash: Option<String> },
    AppendToDocTab { owner: LibraryOwner, tab: String, text: String },
    AddDecision {
        owner: LibraryOwner,
        #[cfg_attr(feature = "ts", tsify(type = "unknown"))]
        decision: Value,
    },
    LinkDecision { decision_id: String, task_ids: Vec<String>, section_ids: Vec<String> },
    UnlinkDecision { decision_id: String, link_id: String },
    DocTabVersions { owner: LibraryOwner, tab: String },
    RestoreDocTab { owner: LibraryOwner, version_id: String },
    FindDocSections { org_id: String, query: String },
    FindDocs { org_id: Option<String>, query: String },
    FindDocPages { org_id: String, query: String },

    LoadPages { owner: LibraryOwner },
    /// Brings the pages of a document that is not the open one, to paint them.
    PeekPages { owner: LibraryOwner },
    EnterPages { owner: LibraryOwner, turn: u64 },
    LeavePages { turn: u64 },
    OpenPage { owner: LibraryOwner, page_id: String, turn: u64 },
    ClosePage { turn: u64 },
    CreatePage { owner: LibraryOwner, parent_id: Option<String>, title: String },
    SavePage { owner: LibraryOwner, page_id: String, title: Option<String>, body: Option<String>, base_hash: Option<String> },
    MovePage { owner: LibraryOwner, page_id: String, to: LibraryMove },
    DropPage { owner: LibraryOwner, page_id: String, target: String, at: LibraryDrop },
    TrashPage { owner: LibraryOwner, page_id: String },
    LoadPageTrash { owner: LibraryOwner },
    RestorePage { owner: LibraryOwner, page_id: String },
    PageVersions { owner: LibraryOwner, page_id: String },
    RestorePageVersion { owner: LibraryOwner, page_id: String, version_id: String },

    LoadRepoDocs { space_id: String, force: bool },
    OpenRepoDoc { id: String, turn: u64 },
    CloseRepoDoc { turn: u64 },
    /// The `.md` a GitHub address names, if it is of a repo of the organization.
    FindRepoDoc { org_id: Option<String>, url: String },
    ForgetRepoLinks,
    RepoDocsChanged { space_id: String, repo_id: i64 },
}

/// A failure with its `code`, which is what a screen can tell apart.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
pub struct LibraryError {
    pub code: String,
    pub status: u16,
    pub message: String,
}

impl From<&ApiError> for LibraryError {
    fn from(error: &ApiError) -> Self {
        let (code, status) = match error {
            ApiError::Network(_) => ("network-error", 0),
            ApiError::SessionExpired => ("session-expired", 401),
            ApiError::Server { code, status, .. } => (code.as_str(), *status),
            ApiError::Storage(_) => ("storage", 0),
        };
        Self { code: code.to_string(), status, message: error.to_string() }
    }
}

/// What came of asking, with the state it left: whoever waits for it does not
/// have to wait for the notice too.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
pub struct LibraryAnswer {
    #[cfg_attr(feature = "ts", tsify(type = "unknown"))]
    pub value: Value,
    pub error: Option<LibraryError>,
    /// How the last request went: its status, 0 if the server was not
    /// reached, nothing if none was made.
    pub reached: Option<u16>,
    pub state: Vec<LibraryChange>,
}

/// One piece of the library, whole.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[serde(tag = "part", content = "state", rename_all = "camelCase")]
pub enum LibraryChange {
    Notes(LibraryNotes),
    Document(LibraryDocument),
    Marks(LibraryMarks),
    Pages(LibraryPages),
    Repo(LibraryRepo),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Part {
    Notes,
    Document,
    Marks,
    Pages,
    Repo,
}

const PARTS: [Part; 5] = [Part::Notes, Part::Document, Part::Marks, Part::Pages, Part::Repo];

/// Text that has not reached the server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[serde(rename_all = "camelCase")]
pub struct PendingWrite {
    pub body: String,
    pub base_hash: String,
    pub queued_at: i64,
}

// `revision` only grows, whoever is in: of two states of one piece the newer
// one is known whatever order they are heard in.

#[derive(Debug, Clone, PartialEq, Default, Serialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[serde(rename_all = "camelCase")]
pub struct LibraryNotes {
    pub revision: u64,
    pub turn: u64,
    pub tree: Vec<NoteTreeItem>,
    pub loading_tree: bool,
    pub error: Option<LibraryError>,
    pub active_id: Option<String>,
    /// As the server sent it, with the text that is still waiting on top.
    #[cfg_attr(feature = "ts", tsify(type = "unknown"))]
    pub detail: Option<Value>,
    pub loading_detail: bool,
    pub saved_at: Option<i64>,
    pub pending_writes: BTreeMap<String, PendingWrite>,
    pub conflict_notice: Option<LibraryNoteConflict>,
    #[cfg_attr(feature = "ts", tsify(type = "unknown[]"))]
    pub trash: Vec<Value>,
    pub loading_trash: bool,
}

/// A save that lost to another device: the text went to a page of its own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[serde(rename_all = "camelCase")]
pub struct LibraryNoteConflict {
    pub note_id: String,
    pub conflict_id: String,
    pub conflict_title: String,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[serde(rename_all = "camelCase")]
pub struct LibraryDocument {
    pub revision: u64,
    pub turn: u64,
    pub owner: Option<LibraryOwner>,
    /// As the server sent it: the document, its tabs, its decisions.
    #[cfg_attr(feature = "ts", tsify(type = "unknown"))]
    pub doc: Option<Value>,
    pub loading: bool,
}

/// Which nodes have something written, for the tree and the index.
#[derive(Debug, Clone, PartialEq, Default, Serialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[serde(rename_all = "camelCase")]
pub struct LibraryMarks {
    pub revision: u64,
    pub org_id: Option<String>,
    #[cfg_attr(feature = "ts", tsify(type = "Record<string, unknown>"))]
    pub marks: BTreeMap<String, Value>,
}

/// The pages of the open document, and a copy to paint of the others seen.
/// Only `tree` is ever changed: a page created from the branch of another
/// document would end up in this one.
#[derive(Debug, Clone, PartialEq, Default, Serialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[serde(rename_all = "camelCase")]
pub struct LibraryPages {
    pub revision: u64,
    pub turn: u64,
    pub owner: Option<LibraryOwner>,
    pub tree: Vec<DocPageItem>,
    pub active_page_id: Option<String>,
    #[cfg_attr(feature = "ts", tsify(type = "unknown"))]
    pub view: Option<Value>,
    pub loading_page: bool,
    pub trash: Vec<DocPageItem>,
    pub loading_trash: bool,
    pub pages_by_owner: BTreeMap<String, Vec<DocPageItem>>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[serde(rename_all = "camelCase")]
pub struct LibraryRepo {
    pub revision: u64,
    pub turn: u64,
    #[cfg_attr(feature = "ts", tsify(type = "Record<string, unknown>"))]
    pub by_space: BTreeMap<String, Value>,
    #[cfg_attr(feature = "ts", tsify(type = "unknown"))]
    pub open: Option<Value>,
    /// By GitHub address; `null` is one that is not there.
    #[cfg_attr(feature = "ts", tsify(type = "Record<string, unknown>"))]
    pub by_url: BTreeMap<String, Option<Value>>,
}

/// What the core holds of it, for whoever is in.
#[derive(Default)]
pub(crate) struct LibraryData {
    notes: LibraryNotes,
    desk: NoteDesk,
    document: LibraryDocument,
    /// How many times the open document was saved: a reading asked for before
    /// one of them brings what there was before it.
    doc_saves: u64,
    marks: LibraryMarks,
    marks_turn: u64,
    pages: LibraryPages,
    page_saves: u64,
    /// How many pages were opened: an answer is of the last one.
    page_opens: u64,
    /// Which change of the tree of pages is the last one.
    page_tree_turn: u64,
    page_tree_shown: u64,
    /// Texts whose save got no answer, by place: one may be there already.
    doubtful: HashMap<String, Vec<String>>,
    repo: LibraryRepo,
    /// Of which organization `repo.by_url` is.
    links_org: Option<String>,
    space_turns: HashMap<String, Arc<tokio::sync::Mutex<()>>>,
}

static REVISION: AtomicU64 = AtomicU64::new(1);

impl LibraryData {
    fn part(&self, part: Part) -> LibraryChange {
        match part {
            Part::Notes => LibraryChange::Notes(self.notes.clone()),
            Part::Document => LibraryChange::Document(self.document.clone()),
            Part::Marks => LibraryChange::Marks(self.marks.clone()),
            Part::Pages => LibraryChange::Pages(self.pages.clone()),
            Part::Repo => LibraryChange::Repo(self.repo.clone()),
        }
    }

    fn stamp(&mut self, part: Part) {
        let revision = REVISION.fetch_add(1, Ordering::SeqCst);
        match part {
            Part::Notes => self.notes.revision = revision,
            Part::Document => self.document.revision = revision,
            Part::Marks => self.marks.revision = revision,
            Part::Pages => self.pages.revision = revision,
            Part::Repo => self.repo.revision = revision,
        }
    }
}

#[derive(Default)]
struct Heard {
    reached: Option<u16>,
    touched: BTreeSet<Part>,
}

/// The library of this core, for one thing asked.
pub struct Library {
    core: Core,
    heard: Arc<Mutex<Heard>>,
}

impl Core {
    pub fn library(&self) -> Library {
        let core = self.seated();
        Library { core, heard: Arc::default() }
    }
}

impl Library {
    /// Every piece, as it is now.
    pub fn state(&self) -> Vec<LibraryChange> {
        let mut data = self.core.own().library.lock().expect("library lock");
        PARTS
            .iter()
            .map(|part| {
                data.stamp(*part);
                data.part(*part)
            })
            .collect()
    }

    pub async fn ask(&self, ask: LibraryAsk) -> LibraryAnswer {
        let outcome = self.answer(ask).await;
        let heard = self.heard.lock().expect("heard lock");
        let data = self.core.own().library.lock().expect("library lock");
        let (value, error) = match outcome {
            Ok(value) => (value, None),
            Err(error) => (Value::Null, Some(LibraryError::from(&error))),
        };
        // Of someone who left there is nothing to paint.
        let state = if self.core.is_gone() { Vec::new() } else { heard.touched.iter().map(|part| data.part(*part)).collect() };
        LibraryAnswer { value, error, reached: heard.reached, state }
    }

    async fn answer(&self, ask: LibraryAsk) -> Result<Value, ApiError> {
        use LibraryAsk::*;
        match ask {
            LoadNotes => Ok(self.load_notes().await),
            OpenNote { id, turn } => Ok(self.open_note(&id, turn).await),
            CloseNote { turn } => Ok(self.close_note(turn)),
            CreateNote { parent_id, title } => Ok(self.create_note(parent_id, &title).await),
            RenameNote { id, title } => self.rename_note(&id, &title).await,
            ToggleNoteFavorite { id } => Ok(self.toggle_note_favorite(&id).await),
            SaveNote { id, body, from, turn } => self.save_note(&id, body, from, turn).await,
            DrainNotes => Ok(self.drain_notes().await),
            DismissNoteConflict => Ok(self.dismiss_note_conflict()),
            DeleteNote { id } => self.delete_note(&id).await,
            LoadNoteTrash => Ok(self.load_note_trash().await),
            RestoreNote { id } => self.restore_note(&id).await,
            PurgeNote { id } => self.purge_notes(&format!("/api/v1/notes/trash/{id}")).await,
            EmptyNoteTrash => self.purge_notes("/api/v1/notes/trash").await,
            DropNote { id, target, at } => Ok(self.drop_note(&id, &target, at).await),
            StepNote { id, up } => Ok(self.step_note(&id, up).await),
            FindNotes { query } => Ok(self.find_notes(&query).await),
            AdoptNotes { record } => Ok(self.adopt_notes(record)),

            LoadDocMarks { org_id } => Ok(self.load_marks(&org_id).await),
            OpenDoc { owner, turn } => self.open_doc(owner, turn).await,
            CloseDoc { turn } => Ok(self.close_doc(turn)),
            PatchDoc { owner, fields } => self.patch_doc(&owner, fields).await,
            SaveDocTab { owner, tab, body, base_hash } => self.save_tab(&owner, &tab, body, base_hash).await,
            AppendToDocTab { owner, tab, text } => self.append_to_tab(&owner, &tab, &text).await,
            AddDecision { owner, decision } => self.add_decision(&owner, decision).await,
            LinkDecision { decision_id, task_ids, section_ids } => self.link_decision(&decision_id, &task_ids, &section_ids).await,
            UnlinkDecision { decision_id, link_id } => self.unlink_decision(&decision_id, &link_id).await,
            DocTabVersions { owner, tab } => self.list(&format!("{}/versions?tab={}", owner.path(), escaped(&tab))).await,
            RestoreDocTab { owner, version_id } => self.restore_tab(&owner, &version_id).await,
            FindDocSections { org_id, query } => self.list(&format!("/api/v1/docs/sections?orgId={}&q={}", escaped(&org_id), escaped(&query))).await,
            FindDocs { org_id, query } => self.find_docs(org_id.as_deref(), &query).await,
            FindDocPages { org_id, query } => self.list(&format!("/api/v1/docs/pages?orgId={}&q={}", escaped(&org_id), escaped(&query))).await,

            LoadPages { owner } => self.load_pages(&owner).await,
            PeekPages { owner } => self.peek_pages(&owner).await,
            EnterPages { owner, turn } => self.enter_pages(owner, turn).await,
            LeavePages { turn } => Ok(self.leave_pages(turn)),
            OpenPage { owner, page_id, turn } => self.open_page(owner, page_id, Some(turn)).await,
            ClosePage { turn } => Ok(self.close_page(turn)),
            CreatePage { owner, parent_id, title } => self.create_page(owner, parent_id, &title).await,
            SavePage { owner, page_id, title, body, base_hash } => self.save_page(&owner, &page_id, title, body, base_hash).await,
            MovePage { owner, page_id, to } => self.move_page(&owner, &page_id, to).await,
            DropPage { owner, page_id, target, at } => self.drop_page(&owner, &page_id, &target, at).await,
            TrashPage { owner, page_id } => self.trash_page(&owner, &page_id).await,
            LoadPageTrash { owner } => self.load_page_trash(&owner).await,
            RestorePage { owner, page_id } => self.restore_page(&owner, &page_id).await,
            PageVersions { owner, page_id } => self.list(&format!("{}/pages/{page_id}/versions", owner.path())).await,
            RestorePageVersion { owner, page_id, version_id } => self.restore_page_version(&owner, &page_id, &version_id).await,

            LoadRepoDocs { space_id, force } => self.load_repo_docs(&space_id, force).await,
            OpenRepoDoc { id, turn } => self.open_repo_doc(&id, turn).await,
            CloseRepoDoc { turn } => Ok(self.close_repo_doc(turn)),
            FindRepoDoc { org_id, url } => Ok(self.find_repo_doc(org_id, &url, false).await),
            ForgetRepoLinks => Ok(self.forget_repo_links()),
            RepoDocsChanged { space_id, repo_id } => Ok(self.repo_docs_changed(&space_id, repo_id).await),
        }
    }

    pub(crate) fn server_event(&self, event: &ServerEvent) {
        if event.event != "repo-docs:changed" {
            return;
        }
        let Ok(data) = serde_json::from_str::<Value>(&event.data) else { return };
        let (Some(space_id), Some(repo_id)) = (data["spaceId"].as_str().map(str::to_string), number(&data["repoId"])) else { return };
        let library = self.core.library();
        crate::rt::spawn(async move { library.repo_docs_changed(&space_id, repo_id).await });
    }

    fn read<T>(&self, read: impl FnOnce(&LibraryData) -> T) -> T {
        read(&self.core.own().library.lock().expect("library lock"))
    }

    /// Changes something the screen does not paint.
    fn quietly<T>(&self, change: impl FnOnce(&mut LibraryData) -> T) -> T {
        change(&mut self.core.own().library.lock().expect("library lock"))
    }

    /// Changes one piece and tells it, with the lock already released.
    fn change<T>(&self, part: Part, change: impl FnOnce(&mut LibraryData) -> T) -> T {
        let (value, state) = {
            let mut data = self.core.own().library.lock().expect("library lock");
            let value = change(&mut data);
            data.stamp(part);
            (value, data.part(part))
        };
        self.heard.lock().expect("heard lock").touched.insert(part);
        self.core.tell(|to| to.library_changed(state));
        value
    }

    /// A call with the session on, and the `data` of its answer.
    async fn send(&self, method: &str, path: &str, body: Option<Value>) -> Result<Option<Value>, ApiError> {
        let reply = self.core.request(method, path, body.map(|body| body.to_string()), true).await;
        let reached = match &reply {
            Ok(reply) => Some(reply.status),
            Err(ApiError::Network(_)) => Some(0),
            Err(_) => None,
        };
        if reached.is_some() {
            self.heard.lock().expect("heard lock").reached = reached;
        }
        crate::session::unwrap_optional::<Value>(&reply?)
    }

    async fn fetch(&self, path: &str) -> Result<Option<Value>, ApiError> {
        self.send("GET", path, None).await
    }

    /// A list. Go leaves an empty one out, and a server from before some of
    /// these answers something else: none, in both cases.
    async fn list(&self, path: &str) -> Result<Value, ApiError> {
        Ok(self.fetch(path).await?.filter(Value::is_array).unwrap_or_else(|| json!([])))
    }
}

fn number(value: &Value) -> Option<i64> {
    value.as_i64().or_else(|| value.as_str()?.parse().ok())
}

fn text_of<'a>(value: &'a Value, field: &str) -> &'a str {
    value[field].as_str().unwrap_or_default()
}

fn rows<T: for<'de> Deserialize<'de>>(list: Value) -> Vec<T> {
    serde_json::from_value(list).unwrap_or_default()
}

fn escaped(value: &str) -> String {
    crate::chat::query_escaped(value)
}

/// An item and everything that hangs from it, at any depth.
fn with_descendants<'a>(rows: impl Iterator<Item = (&'a str, Option<&'a str>)> + Clone, id: &str) -> HashSet<String> {
    let mut found = HashSet::from([id.to_string()]);
    loop {
        let before = found.len();
        for (row, parent) in rows.clone() {
            if parent.is_some_and(|parent| found.contains(parent)) {
                found.insert(row.to_string());
            }
        }
        if found.len() == before {
            return found;
        }
    }
}
