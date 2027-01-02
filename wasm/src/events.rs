//! What the page hears: each piece of state, whole, every time it changes.

use std::cell::RefCell;
use std::rc::Rc;

use cac_core::comms_page::CommsEvent;
use cac_core::{ActivityState, ActivityView, Announcement, CallListsState, CommsState, ConnectionState, Core, InboxState, InvitationsState, LibraryChange, Listener, MyWorkState, OpenListState};
use cac_core::{OrgSkillsState, OrgsState, OrgsView, RequestsState, ServerEvent, Session, TaskState, ThreadState, TreeState, UsersState, VoiceState, WallState};
use js_sys::Function;
use send_wrapper::SendWrapper;
use serde::Serialize;
use tsify::Tsify;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::spawn_local;

use crate::to_js;

/// Who is in. The access token goes along for uploads; the refresh token
/// never does.
#[derive(Clone, Serialize, Tsify)]
#[serde(rename_all = "camelCase")]
pub struct SessionView {
    pub session: Option<Session>,
    pub access_token: Option<String>,
}

impl SessionView {
    pub(crate) fn of(core: &Core) -> Self {
        Self { session: core.session(), access_token: core.access_token() }
    }
}

#[derive(Serialize, Tsify)]
#[serde(tag = "kind", content = "state", rename_all = "camelCase")]
pub enum CoreEvent {
    Session(SessionView),
    Orgs(OrgsView),
    Users(UsersState),
    Invitations(InvitationsState),
    OrgSkills(OrgSkillsState),
    MyWork(MyWorkState),
    Library(LibraryChange),
    Tree(TreeState),
    OpenList(OpenListState),
    Task(TaskState),
    Activity(Option<ActivityView>),
    Connection(ConnectionState),
    Comms(CommsEvent),
    Voice(VoiceState),
    CallLists(CallListsState),
    /// An event of the server, as it came. What it changes in the core comes
    /// on its own.
    Server(ServerEvent),
}

#[wasm_bindgen]
extern "C" {
    /// The page's own mistake, told the way an uncaught one would be.
    #[wasm_bindgen(js_namespace = console, js_name = error)]
    fn report(error: &JsValue);
}

/// Filled once the core exists; emptied when the page lets it go, or the two
/// would keep each other alive.
pub(crate) type CoreSlot = Rc<RefCell<Option<Core>>>;

/// A browser has one thread, so the wrapper never complains.
pub(crate) struct Forward(SendWrapper<(Function, CoreSlot)>);

impl Forward {
    pub(crate) fn new(on_event: Function, slot: CoreSlot) -> Self {
        Self(SendWrapper::new((on_event, slot)))
    }

    /// In a later turn, in order: the core may be in the middle of something
    /// when it tells, and the page is free to call back into it.
    fn send(&self, event: impl FnOnce(&CoreSlot) -> Option<CoreEvent> + 'static) {
        let (on_event, slot) = (self.0 .0.clone(), self.0 .1.clone());
        spawn_local(async move {
            let Some(event) = event(&slot) else { return };
            if let Err(error) = on_event.call1(&JsValue::UNDEFINED, &to_js(&event)) {
                report(&error);
            }
        });
    }
}

impl Listener for Forward {
    fn session_changed(&self, _: Option<Session>) {
        // What may be done in each organization depends on who it is. Before the
        // session, which is told last: whoever hears it finds the rest in place.
        self.send(|slot| slot.borrow().as_ref().map(|core| CoreEvent::Orgs(core.orgs_view())));
        // Read again and not taken from the argument, so that the token and
        // the person come from the same picture.
        self.send(|slot| slot.borrow().as_ref().map(|core| CoreEvent::Session(SessionView::of(core))));
    }
    fn orgs_changed(&self, _: OrgsState) {
        self.send(|slot| slot.borrow().as_ref().map(|core| CoreEvent::Orgs(core.orgs_view())));
    }
    fn users_changed(&self, state: UsersState) {
        self.send(|_| Some(CoreEvent::Users(state)));
    }
    fn invitations_changed(&self, state: InvitationsState) {
        self.send(|_| Some(CoreEvent::Invitations(state)));
    }
    fn org_skills_changed(&self, state: OrgSkillsState) {
        self.send(|_| Some(CoreEvent::OrgSkills(state)));
    }
    fn my_work_changed(&self, state: MyWorkState) {
        self.send(|_| Some(CoreEvent::MyWork(state)));
    }
    fn library_changed(&self, state: LibraryChange) {
        self.send(|_| Some(CoreEvent::Library(state)));
    }
    fn tree_changed(&self, state: TreeState) {
        self.send(|_| Some(CoreEvent::Tree(state)));
    }
    fn open_list_changed(&self, state: OpenListState) {
        self.send(|_| Some(CoreEvent::OpenList(state)));
    }
    fn task_changed(&self, state: TaskState) {
        self.send(|_| Some(CoreEvent::Task(state)));
    }
    fn activity_changed(&self, state: Option<ActivityState>) {
        self.send(|_| Some(CoreEvent::Activity(state.map(Into::into))));
    }
    fn connection_changed(&self, state: ConnectionState) {
        self.send(|_| Some(CoreEvent::Connection(state)));
    }
    fn comms_changed(&self, _: CommsState) {
        self.send(|slot| slot.borrow().as_ref().map(|core| CoreEvent::Comms(CommsEvent::Lists(core.comms().view()))));
    }
    fn thread_changed(&self, state: ThreadState) {
        self.send(|_| Some(CoreEvent::Comms(CommsEvent::Thread(state))));
    }
    fn inbox_changed(&self, state: InboxState) {
        self.send(|_| Some(CoreEvent::Comms(CommsEvent::Inbox(state))));
    }
    fn wall_changed(&self, state: WallState) {
        self.send(|_| Some(CoreEvent::Comms(CommsEvent::Wall(state))));
    }
    fn requests_changed(&self, state: RequestsState) {
        self.send(|_| Some(CoreEvent::Comms(CommsEvent::Requests(state.into()))));
    }
    fn announce(&self, announcement: Announcement) {
        self.send(|_| Some(CoreEvent::Comms(CommsEvent::Announce(announcement.into()))));
    }
    fn voice_changed(&self, state: VoiceState) {
        self.send(|_| Some(CoreEvent::Voice(state)));
    }
    fn call_lists_changed(&self, state: CallListsState) {
        self.send(|_| Some(CoreEvent::CallLists(state)));
    }
    fn server_event(&self, event: ServerEvent) {
        self.send(|_| Some(CoreEvent::Server(event)));
    }
}
