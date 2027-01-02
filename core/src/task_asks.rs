//! Everything a screen can ask of the tasks module, as one list.
//!
//! The web and the Tauri app are screens over this same core, each reached
//! through its own bridge. Written once as data, an intention crosses both as
//! it is: neither bridge has a method per action, nor an opinion on what one
//! does. What it changes in the state comes on its own, through [`Listener`];
//! the answer is only what there is to answer.
//!
//! [`Listener`]: crate::Listener

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::activity::ActivityFilter;
use crate::collections::Node;
use crate::comms_wire::Person;
use crate::list_board::MovePlan;
use crate::mywork::BoardStatus;
use crate::nav::NodeKind;
use crate::node_channel::ChannelRules;
use crate::org_integrations::ProjectPatch;
use crate::stream::ServerEvent;
use crate::task::{can_transition, Flow, NewTask, TaskPatch};
use crate::tree::{DropWhere, TreeEditError};
use crate::{ApiError, Core};

/// How many people are asked for at once to fill a picker.
const PEOPLE_LIMIT: usize = 50;

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[serde(tag = "ask", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum TaskAsk {
    // The tree.
    LoadTree { org_id: String },
    CreateSpace { name: String },
    OpenGeneralRoom,
    /// Answers the id of what it created.
    CreateNode { parent: NodeKind, parent_id: String, kind: NodeKind, name: String },
    RenameNode { kind: NodeKind, id: String, name: String },
    SetSpaceColor { id: String, color: String },
    SetSpaceKey { id: String, key: String },
    DeleteNode { kind: NodeKind, id: String },
    StepNode { kind: NodeKind, id: String, up: bool },
    DropNode { kind: NodeKind, id: String, target_kind: NodeKind, target_id: String, at: DropWhere },
    SortChildren { kind: NodeKind, id: String },
    DuplicateFolder { id: String },
    MoveToSpace { kind: NodeKind, id: String, space_id: String },

    // The client's channel of a node.
    Channel { kind: NodeKind, id: String },
    BindChannel { kind: NodeKind, id: String, name: String, project_id: String },
    OpenChannel { space_id: String },
    UpdateChannel { kind: NodeKind, id: String, rules: ChannelRules },
    RotateChannelKey { kind: NodeKind, id: String },

    // The projects that push work in.
    Projects { org_id: String },
    CreateProject { org_id: String, name: String },
    UpdateProject { id: String, patch: ProjectPatch },
    RotateProjectKey { id: String },
    DeleteProject { id: String },

    // The board of one list.
    SelectList { #[serde(default)] list_id: Option<String> },
    RefreshBoard,
    MoveTask { plan: MovePlan },
    /// To a column of «my work»: a status, in the list the task lives in.
    DropOnStatus {
        task_id: String,
        #[cfg_attr(feature = "ts", tsify(type = "string"))]
        status: BoardStatus,
    },
    Columns { list_id: String },
    /// Seen at once in «my work», and taken back if it is refused.
    SetDueDay { task_id: String, #[serde(default)] day: Option<String> },

    // Tasks.
    OpenTask { task_id: String },
    CloseTask,
    RefreshTask,
    CreateTask { list_id: String, task: NewTask },
    UpdateTask { task_id: String, patch: TaskPatch },
    DeleteTask { task_id: String },
    AddComment { task_id: String, body: String, #[serde(default)] visibility: Option<String>, #[serde(default)] decision: Option<NewDecision> },
    EditComment { comment_id: String, body: String },
    DeleteComment { comment_id: String },
    DeleteAttachment { attachment_id: String },
    LinkPullRequest { url: String },
    CreateTag { org_id: String, name: String, color: String },
    SetTagColor { id: String, color: String },

    People { org_id: String },
    /// Which statuses each state machine lets through.
    Transitions,

    // The activity of the organization's repositories.
    OpenActivity { org_id: String, filter: ActivityFilter },
    MoreActivity,

    // The collections of the HTTP client.
    Collections,
    Collection { id: String },
    CreateCollection { name: String, #[serde(default)] org_id: Option<String> },
    RenameCollection { id: String, name: String, description: String },
    DeleteCollection { id: String },
    SaveCollection {
        id: String,
        #[cfg_attr(feature = "ts", tsify(type = "unknown[]"))]
        nodes: Vec<Node>,
        now: bool,
    },
    CollectionShares { id: String },
    ShareCollection { id: String, username: String, permission: String },
    UnshareCollection { id: String, user_id: String },

    /// An event of the server, heard by someone else: where the stream is not
    /// the core's.
    Heard { event: String, data: String },
    /// The stream someone else holds was cut and is back.
    CaughtUp,
}

/// What a comment also leaves in the decisions of the project.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[serde(rename_all = "camelCase")]
pub struct NewDecision {
    pub title: String,
    pub body: String,
    pub tag: String,
}

/// Why something asked was not done: the `code` a catalogue finds its phrase
/// by, and the phrase of the server for a code nobody knows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct AskError {
    pub code: String,
    pub status: u16,
    pub message: String,
}

impl From<&ApiError> for AskError {
    fn from(error: &ApiError) -> Self {
        Self { code: error.code().to_string(), status: error.status(), message: error.to_string() }
    }
}

impl From<ApiError> for AskError {
    fn from(error: ApiError) -> Self {
        (&error).into()
    }
}

impl From<TreeEditError> for AskError {
    fn from(error: TreeEditError) -> Self {
        match error {
            TreeEditError::Api(error) => error.into(),
            refused => Self { code: refused.to_string(), status: 0, message: refused.to_string() },
        }
    }
}

fn answer(value: impl Serialize) -> Result<Value, AskError> {
    serde_json::to_value(value).map_err(|error| AskError { code: "bad-answer".into(), status: 0, message: error.to_string() })
}

/// What a reading left in its state, for whoever asked for it.
fn went(failure: Option<AskError>) -> Result<(), AskError> {
    failure.map_or(Ok(()), Err)
}

fn transitions() -> Value {
    let table = |flow: Flow| {
        let moves = |from: BoardStatus| BoardStatus::ALL.into_iter().filter(|to| *to != from && can_transition(flow, from.key(), to.key())).map(BoardStatus::key).collect::<Vec<_>>();
        BoardStatus::ALL.into_iter().map(|from| (from.key().to_string(), json!(moves(from)))).collect::<serde_json::Map<_, _>>()
    };
    json!({ "client": table(Flow::Client), "internal": table(Flow::Internal) })
}

impl Core {
    pub async fn ask(&self, ask: TaskAsk) -> Result<Value, AskError> {
        let me = &self.seated();
        let (tree, tasks, list, orgs) = (me.tree(), me.tasks(), me.open_list(), me.orgs());
        match ask {
            TaskAsk::LoadTree { org_id } => {
                tree.load(&org_id).await;
                went(tree.state().failure)?;
            }
            TaskAsk::CreateSpace { name } => tree.create_space(&name).await?,
            TaskAsk::OpenGeneralRoom => tree.ask_for_general_room().await?,
            TaskAsk::CreateNode { parent, parent_id, kind, name } => return answer(tree.create_in(parent, &parent_id, kind, &name).await?),
            TaskAsk::RenameNode { kind, id, name } => tree.rename(kind, &id, &name).await?,
            TaskAsk::SetSpaceColor { id, color } => tree.set_space_color(&id, &color).await?,
            TaskAsk::SetSpaceKey { id, key } => tree.set_space_key(&id, &key).await?,
            TaskAsk::DeleteNode { kind, id } => tree.delete(kind, &id).await?,
            TaskAsk::StepNode { kind, id, up } => tree.step(kind, &id, up).await?,
            TaskAsk::DropNode { kind, id, target_kind, target_id, at } => tree.drop_node(kind, &id, target_kind, &target_id, at).await?,
            TaskAsk::SortChildren { kind, id } => tree.sort_children(kind, &id).await?,
            TaskAsk::DuplicateFolder { id } => tree.duplicate_folder(&id).await?,
            TaskAsk::MoveToSpace { kind, id, space_id } => tree.move_to_space(kind, &id, &space_id).await?,

            TaskAsk::Channel { kind, id } => return answer(tree.channel(kind, &id).await?),
            TaskAsk::BindChannel { kind, id, name, project_id } => tree.bind_channel(kind, &id, &name, &project_id).await?,
            TaskAsk::OpenChannel { space_id } => return answer(tree.open_channel(&space_id).await?),
            TaskAsk::UpdateChannel { kind, id, rules } => tree.update_channel(kind, &id, &rules).await?,
            TaskAsk::RotateChannelKey { kind, id } => return answer(tree.rotate_channel_key(kind, &id).await?),

            TaskAsk::Projects { org_id } => return answer(orgs.integrations(&org_id).await?),
            TaskAsk::CreateProject { org_id, name } => return answer(orgs.create_report_project(&org_id, &name).await?),
            TaskAsk::UpdateProject { id, patch } => orgs.update_report_project(&id, &patch).await?,
            TaskAsk::RotateProjectKey { id } => return answer(orgs.rotate_report_key(&id).await?),
            TaskAsk::DeleteProject { id } => orgs.delete_report_project(&id).await?,

            TaskAsk::SelectList { list_id } => list.select(list_id.as_deref()),
            TaskAsk::RefreshBoard => {
                list.refresh().await;
                went(list.state().failure)?;
            }
            TaskAsk::MoveTask { plan } => list.move_task(&plan).await?,
            TaskAsk::DropOnStatus { task_id, status } => {
                let moved = me.my_work().drop_on(&task_id, status).await;
                list.refresh().await;
                tasks.refresh().await;
                moved?;
            }
            TaskAsk::SetDueDay { task_id, day } => {
                me.my_work().set_due_day(&task_id, day.as_deref()).await?;
                list.refresh().await;
            }
            TaskAsk::Columns { list_id } => return answer(tasks.columns_of(&list_id).await?),

            TaskAsk::OpenTask { task_id } => {
                tasks.open(&task_id).await;
                went(tasks.state().failure)?;
            }
            TaskAsk::CloseTask => tasks.close(),
            TaskAsk::RefreshTask => tasks.refresh().await,
            TaskAsk::CreateTask { list_id, task } => {
                let parent = task.parent_id.clone();
                let created = tasks.create(&list_id, task).await?;
                // The counts live in the card of the parent and in the tree.
                if parent.is_some() && parent == tasks.state().task_id {
                    tasks.refresh().await;
                }
                if list.concerns(Some(&list_id)) {
                    list.refresh().await;
                }
                me.recount_now().await;
                return answer(created);
            }
            TaskAsk::UpdateTask { task_id, patch } => {
                tasks.send_patch(&task_id, patch).await?;
                list.refresh().await;
            }
            TaskAsk::DeleteTask { task_id } => {
                // It counts the tree again by itself.
                tasks.delete_task(&task_id).await?;
                list.refresh().await;
            }
            TaskAsk::AddComment { task_id, body, visibility, decision } => {
                // Where it was decided is for the server's record to say, and
                // here it is always the task.
                let decision = decision.map(|said| json!({ "title": said.title, "body": said.body, "tag": said.tag, "origin": "task" }));
                tasks.comment_on(&task_id, &body, visibility.as_deref(), decision).await?;
                list.refresh().await;
            }
            TaskAsk::EditComment { comment_id, body } => tasks.edit_comment(&comment_id, &body).await?,
            TaskAsk::DeleteComment { comment_id } => {
                tasks.delete_comment(&comment_id).await?;
                list.refresh().await;
            }
            TaskAsk::DeleteAttachment { attachment_id } => tasks.remove_attachment(&attachment_id).await?,
            TaskAsk::LinkPullRequest { url } => tasks.link_pr(&url).await?,
            TaskAsk::CreateTag { org_id, name, color } => return answer(tasks.create_tag(&org_id, &name, &color).await?),
            TaskAsk::SetTagColor { id, color } => tasks.set_tag_color(&id, &color).await?,

            TaskAsk::People { org_id } => {
                let path = format!("/api/v1/users/search?q=&orgId={org_id}&limit={PEOPLE_LIMIT}");
                return answer(me.get_list::<Person>(&path).await?);
            }
            TaskAsk::Transitions => return Ok(transitions()),

            TaskAsk::OpenActivity { org_id, filter } => {
                me.activity().open(&org_id, filter).await;
                went(me.activity().state().and_then(|activity| activity.failure))?;
            }
            TaskAsk::MoreActivity => {
                me.activity().load_more().await;
                went(me.activity().state().and_then(|activity| activity.failure))?;
            }

            TaskAsk::Collections => return answer(me.list_collections().await?),
            TaskAsk::Collection { id } => return answer(me.load_collection(&id).await?),
            TaskAsk::CreateCollection { name, org_id } => return answer(me.create_collection(&name, org_id.as_deref()).await?),
            TaskAsk::RenameCollection { id, name, description } => return answer(me.rename_collection(&id, &name, &description).await?),
            TaskAsk::DeleteCollection { id } => me.delete_collection(&id).await?,
            TaskAsk::SaveCollection { id, nodes, now } => return answer(me.autosave_collection(&id, &nodes, now).await?),
            TaskAsk::CollectionShares { id } => return answer(me.collection_shares(&id).await?),
            TaskAsk::ShareCollection { id, username, permission } => return answer(me.share_collection(&id, &username, &permission).await?),
            TaskAsk::UnshareCollection { id, user_id } => me.unshare_collection(&id, &user_id).await?,

            TaskAsk::Heard { event, data } => me.task_module_event(&ServerEvent { event, data }),
            TaskAsk::CaughtUp => me.task_module_caught_up().await,
        }
        Ok(Value::Null)
    }

    /// What an event of the server changes in the tasks module, whoever heard
    /// it.
    pub(crate) fn task_module_event(&self, event: &ServerEvent) {
        self.activity().server_event(event);
        let Some(what) = event.event.strip_prefix("task:") else { return };

        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct TaskEvent {
            task_id: Option<String>,
            list_id: Option<String>,
        }
        let Ok(TaskEvent { task_id, list_id }) = serde_json::from_str(&event.data) else { return };
        if let Some(task_id) = &task_id {
            if what == "delete" {
                self.my_work().forget(task_id);
                self.tasks().task_deleted(task_id);
            } else {
                self.my_work().task_event(task_id, what == "new");
            }
        }
        if self.inner.config.live_counts {
            self.tree().recount_soon();
        }
        let on_screen = self.open_list().concerns(list_id.as_deref());
        let core = self.seated();
        crate::rt::spawn(async move {
            if on_screen {
                core.open_list().refresh().await;
                // Whichever is open: a subtask that moves changes its parent.
                core.tasks().refresh().await;
            } else if let Some(task_id) = task_id.filter(|_| core.tasks().state().task_id.is_some()) {
                core.tasks().task_event(&task_id).await;
            }
        });
    }

    async fn recount_now(&self) {
        if let Some(org_id) = self.tree().state().org_id {
            self.tree().load(&org_id).await;
        }
    }

    /// What was missed while nobody was listening.
    pub(crate) async fn task_module_caught_up(&self) {
        self.tasks().refresh().await;
        self.open_list().refresh().await;
        if self.inner.config.live_counts {
            self.tree().recount_soon();
        }
    }
}
