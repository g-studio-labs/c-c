//! Communication, the bell and «Por atender» for the React page.
//!
//! The page sends one [`CommsAction`] and paints the state that comes back
//! through `Listener`. There is a single list of actions, written here, and two
//! ways to it: WebAssembly in a browser (`wasm/src/comms.rs`) and a command in
//! the Tauri app (`comms_bridge.rs`). Its TypeScript comes out of these types.
//!
//! What only makes sense with an address lives here too: which conversation an
//! address names, and the tabs of a channel, that no native app keeps outside
//! of its own view.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::channel_tabs::{ChatLinkItem, ChatMediaItem, PagedTab, TabItem, TabPage};
use crate::chat::ThreadState;
use crate::comms::{CommsView, Conversation};
use crate::comms_wire::ChatMessage;
use crate::error::ApiError;
use crate::inbox::InboxState;
use crate::notice::Announcement;
use crate::notice_prefs::NotificationPrefs;
use crate::requests::{AgentRequest, AnswerDraft, RequestScope, RequestsElsewhere, RequestsState};
use crate::stream::ServerEvent;
use crate::texts::Locale;
use crate::wall::{NewPost, PostAudience, WallState};
use crate::Core;

/// What is in front of whoever looks, as the page tells it.
#[derive(Debug, Clone, Deserialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[serde(tag = "on", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum CommsPlace {
    /// Something that is not Communication.
    Elsewhere,
    Wall,
    Conversation { conversation: Conversation, org_id: Option<String> },
}

/// The tabs of a channel that are read by pages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[serde(rename_all = "camelCase")]
pub enum PageTab {
    Media,
    Links,
    Search,
}

/// Everything the page can ask for.
#[derive(Debug, Clone, Deserialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[serde(tag = "do", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum CommsAction {
    /// Says everything there is again: the page has just come up.
    Paint,
    /// It is looking at that organization, or at none.
    FollowOrg { org_id: Option<String> },
    /// The events stopped arriving for a while (`after_cut`), or the window
    /// came back to the front.
    CatchUp { after_cut: bool },
    /// An event of the server that came by a stream that is not the core's.
    Heard { event: String, data: String },

    Look { at: CommsPlace },
    OlderMessages,
    OpenDirect { org_id: String, user_id: String },
    ReloadDirects,
    SendMessage { conversation: Conversation, body: String, reply_to_id: Option<String> },
    EditMessage { conversation: Conversation, message_id: String, body: String },
    WithdrawMessage { conversation: Conversation, message_id: String },
    React { conversation: Conversation, message_id: String, emoji: String, on: bool },
    SetFollowing { space_id: String, on: bool },
    OpenTab { tab: PageTab, space_id: String, query: String },
    MoreOfTab { tab: PageTab },

    MarkRead { ids: Vec<String> },
    MarkGroupRead { key: String },
    MarkAllRead,
    LoadPrefs,
    SavePrefs { prefs: NotificationPrefs },

    LoadWall,
    MoreWall,
    /// It is in front of them: read it again, and say it was seen.
    OpenWall,
    OpenPost { id: String },
    ClosePost,
    CreatePost { post: NewPost },
    UpdatePost { id: String, title: String, body: String, audience: PostAudience },
    RemovePost { id: String },
    PublishPost { id: String },
    PinPost { id: String, pinned: bool },
    ReactPost { id: String, emoji: String, on: bool },
    CommentPost { id: String, body: String },
    RemoveComment { post_id: String, comment_id: String },
    ReactComment { post_id: String, comment_id: String, emoji: String, on: bool },

    /// `highlight` is the one an address points at.
    LoadRequests { highlight: Option<String> },
    SetRequestScope { scope: RequestScope },
    CountRequests,
    AnswerRequest { code: String, draft: AnswerDraft },
    /// An agent asked for it to be looked at: of which organization it is.
    PlaceOfRequest { code: String },
    /// It is in front of them now.
    RequestShown { code: String, nonce: String },
}

/// Each piece of it, whole, every time it changes.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[serde(tag = "piece", content = "state", rename_all = "camelCase")]
pub enum CommsEvent {
    Lists(CommsView),
    Thread(ThreadState),
    Inbox(InboxState),
    Wall(WallState),
    Requests(RequestsView),
    Announce(AnnouncementView),
}

/// «Por atender», with what the page paints of it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[serde(rename_all = "camelCase")]
pub struct RequestsView {
    pub scope: RequestScope,
    pub open: Vec<AgentRequest>,
    pub closed: Vec<AgentRequest>,
    pub loaded: bool,
    pub loading: bool,
    pub failed: bool,
    /// How many wait for whoever looks, in this organization.
    pub mine_count: i64,
    pub elsewhere: Vec<RequestsElsewhere>,
}

impl From<RequestsState> for RequestsView {
    fn from(state: RequestsState) -> Self {
        Self {
            scope: state.scope,
            loading: state.open_paging.loading || state.closed_paging.loading,
            failed: state.failed || state.closed_paging.failed,
            open: state.open,
            closed: state.closed,
            loaded: state.loaded,
            mine_count: state.mine_count,
            elsewhere: state.elsewhere,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
pub struct AnnouncementText {
    pub title: String,
    pub body: String,
}

/// A notice to show, already written in each language the page has.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[serde(rename_all = "camelCase")]
pub struct AnnouncementView {
    pub announcement: Announcement,
    pub en: AnnouncementText,
    pub es: AnnouncementText,
}

impl From<Announcement> for AnnouncementView {
    fn from(announcement: Announcement) -> Self {
        let written = |locale| AnnouncementText { title: announcement.title(locale), body: announcement.body(locale) };
        Self { en: written(Locale::En), es: written(Locale::Es), announcement }
    }
}

/// What has been read of a tab.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[serde(rename_all = "camelCase")]
pub struct TabView<T> {
    pub rows: Vec<T>,
    pub has_more: bool,
}

/// A page of a tab on its way.
struct Reading {
    turn: u64,
    space_id: String,
    query: String,
    before: Option<String>,
}

struct Tab<T> {
    space_id: String,
    query: String,
    paged: PagedTab<T>,
}

impl<T> Default for Tab<T> {
    fn default() -> Self {
        Self { space_id: String::new(), query: String::new(), paged: PagedTab::default() }
    }
}

impl<T: TabItem + Clone + Serialize> Tab<T> {
    fn open(&mut self, space_id: String, query: String) -> Reading {
        self.space_id = space_id.clone();
        self.query = query.clone();
        Reading { turn: self.paged.restart(), space_id, query, before: None }
    }

    fn more(&mut self) -> Option<Reading> {
        let (turn, before) = self.paged.next()?;
        Some(Reading { turn, space_id: self.space_id.clone(), query: self.query.clone(), before: Some(before) })
    }

    fn landed(&mut self, turn: u64, page: Result<TabPage<T>, ApiError>) -> Result<Value, ApiError> {
        let error = page.as_ref().err().cloned();
        if !self.paged.landed(turn, page) {
            return Ok(Value::Null);
        }
        match error {
            Some(error) => Err(error),
            None => answer(TabView { rows: self.paged.rows().to_vec(), has_more: self.paged.has_more() }),
        }
    }
}

#[derive(Default)]
pub(crate) struct PageData {
    /// Which of the places the page said is the last one.
    look: u64,
    /// That one, if the server was not there to open it.
    unopened: Option<CommsPlace>,
    /// The organization the page asked for last.
    wanted_org: Option<String>,
    /// Which of the times it said whom to follow is the last one.
    follow: u64,
    /// It could not be followed: the list of organizations did not arrive.
    unfollowed: bool,
    media: Tab<ChatMediaItem>,
    links: Tab<ChatLinkItem>,
    search: Tab<ChatMessage>,
}

fn answer<T: Serialize>(value: T) -> Result<Value, ApiError> {
    serde_json::to_value(value).map_err(|error| ApiError::Storage(error.to_string()))
}

impl Core {
    /// Does what the page asks. What it changes arrives through `Listener`;
    /// this answers what only matters to whoever asked, or why not.
    pub async fn comms_action(&self, action: CommsAction) -> Result<Value, ApiError> {
        use CommsAction::*;
        let me = &self.seated();
        match action {
            Paint => answer(me.page_paint()),
            FollowOrg { org_id } => answer(me.page_org(org_id).await),
            CatchUp { after_cut } => answer(me.stream().catch_up_comms(after_cut)),
            Heard { event, data } => answer(me.stream().comms_event(&ServerEvent { event, data })),

            Look { at } => answer(me.page_look(at).await?),
            OlderMessages => {
                me.chat().load_older().await;
                me.chat().take_error().map_or(Ok(Value::Null), Err)
            }
            OpenDirect { org_id, user_id } => {
                if !org_id.is_empty() && !me.page_stand_in(&org_id).await? {
                    return Err(crate::comms::not_found());
                }
                answer(me.comms().open_with(&user_id).await?)
            }
            ReloadDirects => {
                me.counters().reload_directs().await;
                answer(())
            }
            SendMessage { conversation, body, reply_to_id } => answer(me.chat().send(conversation, body, reply_to_id).await?),
            EditMessage { conversation, message_id, body } => answer(me.chat().edit(conversation, message_id, body).await?),
            WithdrawMessage { conversation, message_id } => answer(me.chat().withdraw(conversation, message_id).await?),
            React { conversation, message_id, emoji, on } => answer(me.chat().react(conversation, message_id, emoji, on).await?),
            SetFollowing { space_id, on } => answer(me.comms().set_following(&space_id, on).await?),
            OpenTab { tab, space_id, query } => {
                let reading = match tab {
                    PageTab::Media => me.page_data(|data| data.media.open(space_id, query)),
                    PageTab::Links => me.page_data(|data| data.links.open(space_id, query)),
                    PageTab::Search => me.page_data(|data| data.search.open(space_id, query)),
                };
                me.read_tab(tab, reading).await
            }
            MoreOfTab { tab } => {
                let reading = match tab {
                    PageTab::Media => me.page_data(|data| data.media.more()),
                    PageTab::Links => me.page_data(|data| data.links.more()),
                    PageTab::Search => me.page_data(|data| data.search.more()),
                };
                match reading {
                    Some(reading) => me.read_tab(tab, reading).await,
                    None => Ok(Value::Null),
                }
            }

            MarkRead { ids } => answer(me.inbox().mark_read(ids).await?),
            MarkGroupRead { key } => answer(me.inbox().mark_group_read(key).await?),
            MarkAllRead => answer(me.inbox().mark_all_read().await?),
            LoadPrefs => answer(me.notification_prefs().load().await),
            SavePrefs { prefs } => answer(me.notification_prefs().save(prefs).await?),

            LoadWall => answer(me.wall().load().await),
            MoreWall => answer(me.wall().load_more().await),
            OpenWall => answer(me.wall().opened().await),
            OpenPost { id } => answer(me.wall().open_post(&id).await?),
            ClosePost => answer(me.wall().close_post()),
            CreatePost { post } => answer(me.wall().create(post).await?),
            UpdatePost { id, title, body, audience } => answer(me.wall().update(&id, &title, &body, audience).await?),
            RemovePost { id } => answer(me.wall().remove(&id).await?),
            PublishPost { id } => answer(me.wall().publish(&id).await?),
            PinPost { id, pinned } => answer(me.wall().pin(&id, pinned).await?),
            ReactPost { id, emoji, on } => answer(me.wall().react(&id, &emoji, on).await?),
            CommentPost { id, body } => answer(me.wall().comment(&id, &body).await?),
            RemoveComment { post_id, comment_id } => answer(me.wall().remove_comment(&post_id, &comment_id).await?),
            ReactComment { post_id, comment_id, emoji, on } => answer(me.wall().react_comment(&post_id, &comment_id, &emoji, on).await?),

            LoadRequests { highlight } => {
                let requests = me.requests();
                requests.show(highlight);
                // The page counts the answered ones before unfolding them.
                requests.set_resolved_open(true).await;
                tokio::join!(requests.load(), requests.refresh_marks());
                answer(())
            }
            SetRequestScope { scope } => answer(me.requests().set_scope(scope).await),
            CountRequests => answer(me.requests().refresh_marks().await),
            AnswerRequest { code, draft } => answer(me.requests().answer(&code, draft).await?),
            PlaceOfRequest { code } => answer(me.requests().org_of(&code.to_lowercase()).await),
            RequestShown { code, nonce } => {
                let path = format!("/api/v1/requests/{}/opened", crate::chat::query_escaped(&code.to_lowercase()));
                me.call_ok("POST", &path, Some(serde_json::json!({ "nonce": nonce }))).await?;
                answer(me.requests().reload_with_list().await)
            }
        }
    }

    fn page_paint(&self) {
        self.tell(|to| {
            to.comms_changed(self.comms().state());
            to.thread_changed(self.chat().state());
            to.inbox_changed(self.inbox().state());
            to.wall_changed(self.wall().state());
            to.requests_changed(self.requests().state());
        });
    }

    /// Puts the core in the organization of the page. One it has not heard of
    /// (the Tauri page brings the list on its own) is asked for. `false` if it
    /// is not one of theirs, or if the page asked for another meanwhile.
    async fn page_stand_in(&self, org_id: &str) -> Result<bool, ApiError> {
        self.page_data(|data| data.wanted_org = Some(org_id.to_string()));
        let state = self.orgs().state();
        if state.current_org_id.as_deref() == Some(org_id) && (state.loading || state.current().is_some()) {
            return Ok(true);
        }
        if self.orgs().set_current(org_id) {
            return Ok(true);
        }
        self.page_reload_orgs().await;
        let state = self.orgs().state();
        if state.current().is_some_and(|org| org.id == org_id) {
            return Ok(true);
        }
        match state.error {
            Some(error) => Err(ApiError::Network(error)),
            None => Ok(false),
        }
    }

    /// Of several lists on their way, the last to arrive must not leave the
    /// core in the organization whoever asked first wanted.
    async fn page_reload_orgs(&self) {
        self.orgs().load().await;
        if let Some(wanted) = self.page_data(|data| data.wanted_org.clone()) {
            self.orgs().set_current(&wanted);
        }
    }

    /// What the page asked for while the server was not there.
    pub(crate) async fn page_retry(&self) {
        let (unfollowed, org_id) = self.page_data(|data| (std::mem::take(&mut data.unfollowed), data.wanted_org.clone()));
        if unfollowed {
            self.page_org(org_id).await;
        }
        let (turn, unopened, org_id) = self.page_data(|data| (data.look, data.unopened.take(), data.wanted_org.clone()));
        if let Some(at) = unopened {
            // The page went to another organization without saying where in it.
            if matches!(&at, CommsPlace::Conversation { org_id: Some(of), .. } if Some(of) != org_id.as_ref()) {
                return;
            }
            let _ = self.page_go(turn, at).await;
        }
    }

    async fn page_org(&self, org_id: Option<String>) {
        let org_id = org_id.filter(|id| !id.is_empty());
        let turn = self.page_data(|data| {
            data.unfollowed = false;
            data.follow += 1;
            data.follow
        });
        if let Some(org_id) = &org_id {
            match self.page_stand_in(org_id).await {
                Ok(true) => {}
                Ok(false) => return,
                Err(_) => {
                    self.page_data(|data| data.unfollowed |= data.wanted_org.as_ref() == Some(org_id));
                    return;
                }
            }
        } else {
            self.page_data(|data| data.wanted_org = None);
            // Taken out of the only one they had.
            let state = self.orgs().state();
            if state.current_org_id.is_some() && !state.loading {
                self.orgs().load().await;
            }
        }
        // The one asked for meanwhile brings its own.
        if self.page_data(|data| data.follow) != turn {
            return;
        }
        self.requests().org_changed();
        self.comms().publish();
        let (counters, comms) = (self.counters(), self.comms());
        let loads = async {
            if org_id.is_some() {
                comms.load().await;
            }
        };
        tokio::join!(counters.load(org_id.clone()), loads);
    }

    async fn page_look(&self, at: CommsPlace) -> Result<(), ApiError> {
        let turn = self.page_data(|data| {
            data.look += 1;
            data.unopened = None;
            data.look
        });
        self.page_go(turn, at).await
    }

    async fn page_go(&self, turn: u64, at: CommsPlace) -> Result<(), ApiError> {
        let asked = at.clone();
        let comms = self.comms();
        match at {
            CommsPlace::Elsewhere => comms.leave(),
            CommsPlace::Wall => self.wall().show(),
            CommsPlace::Conversation { conversation, org_id } => {
                let stood = match &org_id {
                    Some(org_id) => self.page_stand_in(org_id).await.map(|_| ()),
                    None => Ok(()),
                };
                let found = match stood {
                    Ok(()) => comms.find(&conversation).await,
                    Err(error) => Err(error),
                };
                // They went somewhere else while it was being looked for.
                if self.page_data(|data| data.look) != turn {
                    return Ok(());
                }
                if let Err(error) = found {
                    if error.in_doubt() {
                        self.page_data(|data| data.unopened = Some(asked));
                    }
                    comms.leave();
                    self.chat().follow().await;
                    return Err(error);
                }
                // One made since the list was read is not in it.
                if matches!(conversation, Conversation::Channel { .. }) {
                    let comms = self.comms();
                    crate::rt::spawn(async move { comms.reload_following().await });
                }
                comms.select(conversation);
                comms.enter();
            }
        }
        self.chat().follow().await;
        self.chat().take_error().map_or(Ok(()), Err)
    }

    fn page_data<R>(&self, read: impl FnOnce(&mut PageData) -> R) -> R {
        read(&mut self.own().comms_page.lock().expect("comms page lock"))
    }

    /// `null` if it was of another channel or another search already.
    async fn read_tab(&self, tab: PageTab, Reading { turn, space_id, query, before }: Reading) -> Result<Value, ApiError> {
        let (tabs, before) = (self.channel_tabs(), before.as_deref());
        match tab {
            PageTab::Media => {
                let page = tabs.media(&space_id, &query, before).await;
                self.page_data(|data| data.media.landed(turn, page))
            }
            PageTab::Links => {
                let page = tabs.links(&space_id, &query, before).await;
                self.page_data(|data| data.links.landed(turn, page))
            }
            PageTab::Search => {
                let page = tabs.search(&space_id, &query, before).await;
                self.page_data(|data| data.search.landed(turn, page))
            }
        }
    }
}
