//! What was asked of the private groups and how it went.
//!
//! It is kept here and not in a dialog: the core finishes what it was asked
//! although the dialog that asked is gone. Each group changes one thing at a
//! time, each answer belongs to its own request, and a failure that no dialog
//! is saying is said in a notice ([`GroupWork::unsaid`]), in the organization
//! it is of.

use std::collections::HashMap;

use cac_core::{ApiError, CommsState, Conversation, Core, Person};
use gpui_kit::{App, Context, EventEmitter};

use crate::backend::Backend;
use crate::lang::{error_text, locale, tr};

#[derive(Clone)]
pub(crate) enum GroupChange {
    Rename(String),
    Add(Vec<Person>),
    Remove { user_id: String, name: String },
    Leave,
}

impl GroupChange {
    async fn send(self, core: Core, conversation_id: &str) -> Result<(), ApiError> {
        let comms = core.comms();
        match self {
            Self::Rename(name) => comms.rename_group(conversation_id, &name).await,
            Self::Add(people) => comms.add_to_group(conversation_id, ids(&people)).await,
            Self::Remove { user_id, .. } => comms.remove_from_group(conversation_id, &user_id).await,
            Self::Leave => comms.leave_group(conversation_id).await,
        }
    }

    fn label(&self, cx: &App) -> String {
        let (key, detail) = match self {
            Self::Rename(name) => ("chat:groupRename", name.trim().to_string()),
            Self::Add(people) => ("chat:groupAddPeople", names(people).join(", ")),
            Self::Remove { name, .. } => ("chat:groupRemove", name.clone()),
            Self::Leave => ("chat:groupLeave", String::new()),
        };
        named(tr(cx, key), &detail)
    }
}

fn named(action: String, detail: &str) -> String {
    if detail.is_empty() { action } else { format!("{action}: {detail}") }
}

fn ids(people: &[Person]) -> Vec<String> {
    people.iter().map(|person| person.id.clone()).collect()
}

pub(crate) fn names(people: &[Person]) -> Vec<String> {
    people.iter().map(|person| person.shown_name().to_string()).collect()
}

struct ChangeTask {
    id: u64,
    org_id: String,
    group: String,
    change: GroupChange,
    /// `None` while it is on its way: one that went well is not kept.
    error: Option<ApiError>,
}

/// A group being created, or one that could not be: what was written stays.
pub(crate) struct NewGroupTask {
    id: u64,
    pub(crate) name: String,
    pub(crate) people: Vec<Person>,
    error: Option<ApiError>,
    /// The failure was read already.
    said: bool,
}

/// The dialog in front, which says its own failures.
#[derive(Clone, PartialEq)]
pub(crate) enum Front {
    /// Of this organization.
    NewGroup(String),
    /// Of this conversation.
    Sheet(String),
}

/// A request ended.
pub(crate) struct Ended {
    pub(crate) id: u64,
    /// Where a group was being created; `None` for a change of one.
    pub(crate) org_id: Option<String>,
    pub(crate) ok: bool,
}

#[derive(Default)]
pub(crate) struct GroupWork {
    last_id: u64,
    /// By organization: the people offered are of one.
    creating: HashMap<String, NewGroupTask>,
    /// By conversation.
    changes: HashMap<String, ChangeTask>,
    front: Option<Front>,
}

impl EventEmitter<Ended> for GroupWork {}

impl GroupWork {
    pub(crate) fn new(cx: &mut Context<Self>) -> Self {
        cx.observe(&Backend::snapshot(cx), |this, _, cx| this.drop_settled(cx)).detach();
        Self::default()
    }

    fn next_id(&mut self) -> u64 {
        self.last_id += 1;
        self.last_id
    }

    /// What the dialog that was in front said has been read.
    pub(crate) fn set_front(&mut self, front: Option<Front>, cx: &mut Context<Self>) {
        match std::mem::replace(&mut self.front, front) {
            Some(Front::NewGroup(org_id)) => self.read_new(&org_id, cx),
            Some(Front::Sheet(conversation_id)) => self.forget(&conversation_id, cx),
            None => {}
        }
        cx.notify();
    }

    // ── Creating ────────────────────────────────────────────────────────

    pub(crate) fn new_group(&self, org_id: &str) -> Option<&NewGroupTask> {
        self.creating.get(org_id)
    }

    pub(crate) fn is_creating(&self, org_id: &str) -> bool {
        self.creating.get(org_id).is_some_and(|task| task.error.is_none())
    }

    pub(crate) fn new_group_problem(&self, org_id: &str, cx: &App) -> Option<String> {
        let task = self.creating.get(org_id).filter(|task| !task.said)?;
        task.error.as_ref().map(|error| error_text(cx, error, "chat:groupActionFailed"))
    }

    /// Nothing is sent while another is being created there.
    pub(crate) fn create(&mut self, org_id: String, name: String, people: Vec<Person>, cx: &mut Context<Self>) -> Option<u64> {
        if self.is_creating(&org_id) {
            return None;
        }
        let id = self.next_id();
        let (place, sent, user_ids) = (org_id.clone(), name.clone(), ids(&people));
        let answer = Backend::ask(cx, move |core| async move { core.comms().make_group(&place, &sent, user_ids).await });
        self.creating.insert(org_id.clone(), NewGroupTask { id, name, people, error: None, said: false });
        cx.notify();
        cx.spawn(async move |this, cx| {
            let made = answer.await.unwrap_or_else(|_| Err(no_answer()));
            this.update(cx, |this, cx| this.created(org_id, made, cx)).ok();
        })
        .detach();
        Some(id)
    }

    fn created(&mut self, org_id: String, made: Result<String, ApiError>, cx: &mut Context<Self>) {
        let Some(task) = self.creating.get_mut(&org_id) else { return };
        let id = task.id;
        let ok = made.is_ok();
        match made {
            Ok(conversation_id) => {
                self.creating.remove(&org_id);
                // Whoever closed the dialog is doing something else: it is in
                // the list, and nothing is taken from under them.
                if self.front == Some(Front::NewGroup(org_id.clone())) {
                    Backend::core(cx).comms().select(Conversation::Direct { conversation_id });
                }
            }
            Err(error) => task.error = Some(error),
        }
        cx.emit(Ended { id, org_id: Some(org_id), ok });
        cx.notify();
    }

    /// What is written after a failure takes the place of what was sent.
    pub(crate) fn rewrite_new(&mut self, org_id: &str, name: String, people: Vec<Person>) {
        if let Some(task) = self.creating.get_mut(org_id).filter(|task| task.error.is_some()) {
            (task.name, task.people) = (name, people);
        }
    }

    /// Its failure was read; what was written stays.
    pub(crate) fn read_new(&mut self, org_id: &str, cx: &mut Context<Self>) {
        if let Some(task) = self.creating.get_mut(org_id).filter(|task| task.error.is_some()) {
            task.said = true;
            cx.notify();
        }
    }

    /// Given up, unless it is on its way.
    pub(crate) fn discard_new(&mut self, org_id: &str, cx: &mut Context<Self>) {
        if !self.is_creating(org_id) {
            self.creating.remove(org_id);
            cx.notify();
        }
    }

    // ── Changing ────────────────────────────────────────────────────────

    pub(crate) fn is_changing(&self, conversation_id: &str) -> bool {
        self.changes.get(conversation_id).is_some_and(|task| task.error.is_none())
    }

    /// What failed in that group. Alone for `own`, the request of the screen in
    /// front; with what was being done for any other.
    pub(crate) fn change_problem(&self, conversation_id: &str, own: Option<u64>, cx: &App) -> Option<String> {
        let task = self.changes.get(conversation_id)?;
        let why = error_text(cx, task.error.as_ref()?, "chat:groupActionFailed");
        Some(if own == Some(task.id) { why } else { format!("{}. {why}", task.change.label(cx)) })
    }

    /// Nothing is sent while another change of that group is on its way.
    pub(crate) fn change(&mut self, conversation_id: String, change: GroupChange, cx: &mut Context<Self>) -> Option<u64> {
        if self.is_changing(&conversation_id) {
            return None;
        }
        let id = self.next_id();
        let comms = &Backend::snapshot(cx).read(cx).comms;
        let direct = comms.directs.iter().find(|direct| direct.conversation_id == conversation_id);
        let group = direct.map(|direct| direct.shown_name().to_string()).unwrap_or_default();
        let org_id = direct.map(|direct| direct.org_id.clone()).or_else(|| comms.org_id.clone()).unwrap_or_default();
        let (place, asked) = (conversation_id.clone(), change.clone());
        let answer = Backend::ask(cx, move |core| async move { asked.send(core, &place).await });
        self.changes.insert(conversation_id.clone(), ChangeTask { id, org_id, group, change, error: None });
        cx.notify();
        cx.spawn(async move |this, cx| {
            let answer = answer.await.unwrap_or_else(|_| Err(no_answer()));
            this.update(cx, |this, cx| this.changed(conversation_id, answer, cx)).ok();
        })
        .detach();
        Some(id)
    }

    fn changed(&mut self, conversation_id: String, answer: Result<(), ApiError>, cx: &mut Context<Self>) {
        let Some(task) = self.changes.get_mut(&conversation_id) else { return };
        let id = task.id;
        let ok = answer.is_ok();
        match answer {
            Err(error) if !settled(&error, &conversation_id, &Backend::core(cx).comms().state(), cx) => task.error = Some(error),
            _ => {
                self.changes.remove(&conversation_id);
            }
        }
        cx.emit(Ended { id, org_id: None, ok });
        cx.notify();
    }

    /// The failure of that group was read.
    pub(crate) fn forget(&mut self, conversation_id: &str, cx: &mut Context<Self>) {
        if !self.is_changing(conversation_id) {
            self.changes.remove(conversation_id);
            cx.notify();
        }
    }

    /// Drops the failures that say nothing any more ([`settled`]).
    fn drop_settled(&mut self, cx: &mut Context<Self>) {
        if self.changes.values().all(|task| task.error.is_none()) {
            return;
        }
        let comms = Backend::core(cx).comms().state();
        let before = self.changes.len();
        self.changes.retain(|conversation_id, task| !task.error.as_ref().is_some_and(|error| settled(error, conversation_id, &comms, cx)));
        if self.changes.len() != before {
            cx.notify();
        }
    }

    // ── The notice ──────────────────────────────────────────────────────

    /// The oldest failure of the organization in front that no dialog is
    /// saying, and its request. Those of another wait until one is back in it.
    pub(crate) fn unsaid(&self, cx: &App) -> Option<(u64, String)> {
        let here = Backend::snapshot(cx).read(cx).comms.org_id.as_deref()?;
        let creating = self
            .creating
            .iter()
            .filter(|(org_id, _)| *org_id == here && self.front != Some(Front::NewGroup(org_id.to_string())))
            .filter_map(|(org_id, task)| Some((task.id, format!("{}. {}", named(tr(cx, "chat:groupNew"), task.name.trim()), self.new_group_problem(org_id, cx)?))));
        let changes = self
            .changes
            .iter()
            .filter(|(conversation_id, task)| task.org_id == here && self.front != Some(Front::Sheet(conversation_id.to_string())))
            .filter_map(|(conversation_id, task)| Some((task.id, format!("{} · {}", task.group, self.change_problem(conversation_id, None, cx)?))));
        creating.chain(changes).min_by_key(|(id, _)| *id)
    }

    /// The notice of that request was closed.
    pub(crate) fn dismiss(&mut self, id: u64, cx: &mut Context<Self>) {
        self.changes.retain(|_, task| task.id != id);
        if let Some(task) = self.creating.values_mut().find(|task| task.id == id) {
            task.said = true;
        }
        cx.notify();
    }
}

/// Whether a failure is not worth saying: one is not in that group any more.
/// Unless that is what it says, while it is true and the conversation is not
/// saying it itself.
fn settled(error: &ApiError, conversation_id: &str, comms: &CommsState, cx: &App) -> bool {
    let told = comms.closed_group.as_ref().is_some_and(|closed| closed.conversation_id == conversation_id);
    let says_so = matches!(error, ApiError::Server { code, .. } if code == "not-in-group");
    if says_so {
        return told || comms.directs.iter().any(|direct| direct.conversation_id == conversation_id);
    }
    // By its people and not by the list, which is empty while an organization
    // loads: a change is asked for with them read, and leaving drops them.
    told || Backend::core(cx).comms().group_sheet(conversation_id, locale(cx)).is_none()
}

fn no_answer() -> ApiError {
    ApiError::Network("the request was dropped".into())
}
