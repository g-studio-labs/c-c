//! Channels and conversations as a phone uses them, against a fake server.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use cac_core::{ConnectionState, Conversation, Locale, MyWorkState, OrgsState, ServerEvent, Session, TreeState};
use cac_mobile::{CacCore, CacError, CoreListener, HostError, MobileConfig, SecureStorage};
use pollster::block_on;
use serde_json::{json, Value};
use wiremock::matchers::{body_json, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

#[derive(Clone, Default)]
struct Phone(Arc<Mutex<HashMap<String, String>>>);

impl SecureStorage for Phone {
    fn get(&self, key: String) -> Result<Option<String>, HostError> {
        Ok(self.0.lock().unwrap().get(&key).cloned())
    }
    fn set(&self, key: String, value: String) -> Result<(), HostError> {
        self.0.lock().unwrap().insert(key, value);
        Ok(())
    }
    fn remove(&self, key: String) -> Result<(), HostError> {
        self.0.lock().unwrap().remove(&key);
        Ok(())
    }
}

impl CoreListener for Phone {
    fn session_changed(&self, _: Option<Session>) -> Result<(), HostError> {
        Ok(())
    }
    fn orgs_changed(&self, _: OrgsState) -> Result<(), HostError> {
        Ok(())
    }
    fn tree_changed(&self, _: TreeState) -> Result<(), HostError> {
        Ok(())
    }
    fn my_work_changed(&self, _: MyWorkState) -> Result<(), HostError> {
        Ok(())
    }
    fn connection_changed(&self, _: ConnectionState) -> Result<(), HostError> {
        Ok(())
    }
    fn changed(&self, _: cac_mobile::Changed) -> Result<(), HostError> {
        Ok(())
    }
    fn server_event(&self, _: ServerEvent) -> Result<(), HostError> {
        Ok(())
    }
}

fn ok(data: Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({ "success": true, "data": data }))
}

/// Ana, in an organization with one channel that has one unread message, and
/// a server that does not take what she writes.
struct Rig {
    runtime: tokio::runtime::Runtime,
    server: MockServer,
}

impl Rig {
    fn start() -> Self {
        let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap();
        let server = runtime.block_on(MockServer::start());
        let org = json!({ "id": "o1", "name": "Demo", "slug": "demo", "role": "member", "createdAt": "2026-06-09T12:00:00Z" });
        let space = json!({ "id": "s1", "orgId": "o1", "name": "Product", "color": "#888", "folders": [], "lists": [], "people": [] });
        let message = json!({ "id": "m1", "spaceId": "s1", "authorUserId": "u2", "authorName": "Luis", "body": "Hello there", "createdAt": "2026-06-09T12:00:00Z", "updatedAt": "2026-06-09T12:00:00Z", "reactions": [], "kind": "user" });
        let get = |route: &str, data: Value| Mock::given(method("GET")).and(path(route.to_string())).respond_with(ok(data));
        let mocks = vec![
            Mock::given(method("POST")).and(path("/api/v1/auth/login")).respond_with(ok(json!({ "accessToken": "access-1", "refreshToken": "refresh-1", "session": { "id": "u1", "username": "ana" } }))),
            get("/api/v1/organizations/", json!([org])),
            Mock::given(method("GET")).and(path("/api/v1/task-spaces/")).and(query_param("orgId", "o1")).respond_with(ok(json!([space]))),
            get("/api/v1/tasks/", json!([])),
            get("/api/v1/chat/unread", json!([{ "spaceId": "s1", "count": 1 }])),
            get("/api/v1/chat/latest", json!([{ "spaceId": "s1", "authorUserId": "u2", "authorName": "Luis", "kind": "user", "body": "Hello there", "createdAt": "2026-06-09T12:00:00Z" }])),
            get("/api/v1/dm/", json!([])),
            get("/api/v1/task-spaces/s1/chat", json!([message])),
            Mock::given(method("POST")).and(path("/api/v1/task-spaces/s1/chat")).respond_with(ResponseTemplate::new(403).set_body_json(json!({ "success": false, "error": { "code": "forbidden", "message": "Not a member" } }))),
        ];
        runtime.block_on(async {
            for mock in mocks {
                mock.mount(&server).await;
            }
        });
        Self { runtime, server }
    }

    fn signed_in(&self) -> Arc<CacCore> {
        let phone = Phone::default();
        let config = MobileConfig { base_url: self.server.uri(), allow_plain_http: true };
        let core = CacCore::new(config, Box::new(phone.clone()), Box::new(phone)).unwrap();
        block_on(core.login("ana".into(), "password-1".into())).unwrap();
        block_on(core.open_workspace());
        block_on(core.reload_comms());
        core
    }

    fn sent(&self) -> usize {
        let requests = self.runtime.block_on(self.server.received_requests()).unwrap();
        requests.iter().filter(|request| request.method.as_str() == "POST" && request.url.path().ends_with("/chat")).count()
    }
}

fn product() -> Conversation {
    Conversation::Channel { space_id: "s1".into() }
}

fn enter(core: &CacCore) {
    assert!(core.front_conversation(product()));
    block_on(core.follow_conversation());
}

/// Breakages it catches: a view that keeps the channels, messages, draft or
/// badge of who left, or does not say it is of another visit.
#[test]
fn nothing_of_who_leaves_stays_in_the_views() {
    let rig = Rig::start();
    let core = rig.signed_in();
    enter(&core);
    core.write_draft(product(), "half written".into());

    let list = core.comms_view(String::new(), Locale::En);
    let thread = core.thread_view(Locale::En);
    assert_eq!(list.org_id.as_deref(), Some("o1"));
    assert_eq!(list.panel.channels.rows.iter().map(|row| row.name.as_str()).collect::<Vec<_>>(), ["Product"]);
    assert_eq!(thread.conversation, Some(product()));
    assert_eq!(thread.rows.iter().map(|row| row.body.text.as_str()).collect::<Vec<_>>(), ["Hello there"]);
    assert_eq!(thread.draft.text, "half written");
    assert_eq!(thread.title.unwrap().title, "#Product");
    assert_eq!((list.visit, thread.visit), (core.comms_badge().visit, core.comms_badge().visit));

    block_on(core.logout());
    let after = core.thread_view(Locale::En);
    assert_ne!(after.visit, thread.visit);
    assert!(after.rows.is_empty() && after.conversation.is_none() && after.draft.text.is_empty());
    let list_after = core.comms_view(String::new(), Locale::En);
    assert!(list_after.panel.channels.rows.is_empty());
    assert_eq!(list_after.visit, after.visit);
    assert_eq!(core.comms_badge().badge, None);
}

/// Breakages it catches: an hour taken from somewhere else than the message,
/// or in other units than the phone reads.
#[test]
fn the_views_say_when_each_thing_was_written() {
    let rig = Rig::start();
    let core = rig.signed_in();
    enter(&core);
    let noon = 1_781_006_400_000;
    assert_eq!(core.comms_view(String::new(), Locale::En).sent_at.get("s1"), Some(&noon));
    assert_eq!(core.thread_view(Locale::En).rows[0].sent_at, Some(noon));
}

/// Breakages it catches: a badge read from somewhere else than the counters.
#[test]
fn the_tab_counts_what_is_unread() {
    let rig = Rig::start();
    let core = rig.signed_in();
    assert_eq!(core.comms_badge().badge.as_deref(), Some("1"));
}

/// Breakages it catches: a composer emptied by a message that did not go, and
/// a refusal that reaches the screen as success.
#[test]
fn a_message_the_server_refuses_stays_written() {
    let rig = Rig::start();
    let core = rig.signed_in();
    enter(&core);
    core.write_draft(product(), "mine".into());
    let refused = block_on(core.send_draft(product()));
    assert!(matches!(refused, Err(CacError::Server { status: 403, .. })), "{refused:?}");
    assert_eq!((rig.sent(), core.draft(product()).text.as_str()), (1, "mine"));
}

#[test]
fn a_channel_that_appears_later_is_found_by_asking_for_the_channels_again() {
    let rig = Rig::start();
    let core = rig.signed_in();
    enter(&core);
    let later = Conversation::Channel { space_id: "s9".into() };
    assert!(!core.front_conversation(later.clone()));
    let space = |id: &str| json!({ "id": id, "orgId": "o1", "name": id, "color": "#888", "folders": [], "lists": [], "people": [] });
    rig.runtime.block_on(
        Mock::given(method("GET")).and(path("/api/v1/task-spaces/")).respond_with(ok(json!([space("s1"), space("s9")]))).with_priority(1).mount(&rig.server),
    );
    block_on(core.reload_channels());
    assert!(core.front_conversation(later));
}

/// The same rig with a private group, `g1`, which Luis owns.
fn with_group() -> Rig {
    let rig = Rig::start();
    let at = "2026-06-09T12:00:00Z";
    let row = |name: &str| json!([{ "conversationId": "g1", "orgId": "o1", "kind": "group", "name": name, "memberCount": 2, "unread": 0, "lastMessageAt": at, "lastBody": "hi", "lastAuthorId": "u2", "lastAuthorName": "Luis" }]);
    let member = |id: &str, name: &str, owner: bool| json!({ "userId": id, "username": name.to_lowercase(), "name": name, "addedById": "u2", "joinedAt": at, "owner": owner });
    let info = json!({ "conversationId": "g1", "orgId": "o1", "kind": "group", "name": "Trip", "createdAt": at, "members": [member("u2", "Luis", true), member("u1", "Ana", false)] });
    let line = json!({ "id": "s1", "conversationId": "g1", "authorUserId": "u2", "authorName": "Luis", "body": "", "kind": "system", "event": { "action": "added", "people": [{ "id": "u1", "name": "Ana" }] }, "createdAt": at, "updatedAt": at, "reactions": [] });
    let mocks = [
        Mock::given(method("GET")).and(path("/api/v1/dm/")).and(query_param("groups", "1")).respond_with(ok(row("Trip"))),
        Mock::given(method("GET")).and(path("/api/v1/dm/g1/members")).respond_with(ok(info.clone())),
        Mock::given(method("POST")).and(path("/api/v1/dm/groups")).respond_with(ok(info.clone())),
        Mock::given(method("PATCH")).and(path("/api/v1/dm/g1")).and(body_json(json!({ "name": "Beach" }))).respond_with(ok(info.clone())),
        Mock::given(method("POST")).and(path("/api/v1/dm/g1/members")).and(body_json(json!({ "userIds": ["u3"] }))).respond_with(ok(info)),
        Mock::given(method("GET")).and(path("/api/v1/users/search")).respond_with(ok(json!([{ "id": "u2", "username": "luis", "name": "Luis" }, { "id": "u3", "username": "bea", "name": "Bea" }]))),
        Mock::given(method("GET")).and(path("/api/v1/dm/g1/messages")).respond_with(ok(json!([line]))),
        Mock::given(method("POST")).and(path("/api/v1/dm/g1/leave")).respond_with(ResponseTemplate::new(200).set_body_json(json!({ "success": true }))),
        Mock::given(method("DELETE")).and(path("/api/v1/dm/g1/members/u2")).respond_with(ResponseTemplate::new(403).set_body_json(json!({ "success": false, "error": "not-the-group-owner", "message": "raw" }))),
    ];
    for mock in mocks {
        rig.runtime.block_on(mock.with_priority(2).mount(&rig.server));
    }
    rig
}

/// Breakage it catches: a group one was taken out of that closes without a word.
#[test]
fn a_group_one_was_taken_out_of_says_so() {
    let rig = with_group();
    let core = rig.signed_in();
    assert!(core.front_conversation(Conversation::Direct { conversation_id: "g1".into() }));
    rig.runtime.block_on(Mock::given(method("GET")).and(path("/api/v1/dm/g1/messages")).respond_with(ResponseTemplate::new(404).set_body_json(json!({ "success": false, "error": "not-found", "message": "raw" }))).with_priority(1).mount(&rig.server));
    block_on(core.follow_conversation());
    let thread = core.thread_view(Locale::En);
    assert_eq!((thread.closed.as_deref(), thread.conversation), (Some("You are no longer in this group."), None));
    core.leave_conversation();
    assert_eq!(core.thread_view(Locale::En).closed, None);
}

/// Breakages it catches: a line of cac that reaches the phone empty; a group
/// without its people; a refusal without its phrase; a group that was left and
/// does not say so, or that leaves another conversation in front.
#[test]
fn a_group_is_opened_read_and_left() {
    let rig = with_group();
    let core = rig.signed_in();
    let list = core.comms_view(String::new(), Locale::En);
    assert_eq!((list.panel.directs.rows[0].name.as_str(), list.panel.directs.rows[0].members, list.panel.offers_new_group), ("Trip", Some(2), true));

    assert_eq!(core.group_sheet("g1".into(), Locale::En), None);
    block_on(core.load_group("g1".into())).unwrap();
    assert_eq!(core.group_sheet("g1".into(), Locale::En).unwrap().count_label, "2 members");

    let group = block_on(core.create_group("Trip".into(), vec!["u2".into()])).unwrap();
    assert!(core.front_conversation(group));
    block_on(core.follow_conversation());
    let thread = core.thread_view(Locale::En);
    assert_eq!((thread.rows[0].body.text.as_str(), thread.rows[0].source.as_str()), ("Luis added you", "Luis added you"));
    assert!(thread.group && thread.closed.is_none() && !thread.title.unwrap().direct);

    let sheet = core.group_sheet("g1".into(), Locale::En).unwrap();
    assert_eq!(sheet.members.iter().map(|member| (member.name.as_str(), member.owner)).collect::<Vec<_>>(), [("Luis", true), ("You", false)]);
    let refused = block_on(core.remove_from_group("g1".into(), "u2".into())).unwrap_err();
    assert_eq!(cac_mobile::error_phrase(Locale::En, refused, None), "Only the owner of the group can remove somebody else.");

    assert!(block_on(core.load_people()));
    assert_eq!(core.group_candidates("g1".into(), String::new()).into_iter().map(|person| person.id).collect::<Vec<_>>(), ["u3"]);
    block_on(core.add_to_group("g1".into(), vec!["u3".into()])).unwrap();
    block_on(core.rename_group("g1".into(), "Beach".into())).unwrap();
    assert_eq!(core.remove_from_group_question("g1".into(), "u2".into(), Locale::En).title, "Remove Luis from “Trip”?");
    assert_eq!(core.leave_group_question("g1".into(), Locale::En).title, "Leave “Trip”?");

    block_on(core.leave_group("g1".into())).unwrap();
    let closed = core.thread_view(Locale::En);
    assert_eq!((closed.closed, closed.conversation), (None, None));
}

/// Breakage it catches: an empty list read as «there is nobody» when it did not
/// load.
#[test]
fn loading_the_people_says_whether_it_failed() {
    let rig = Rig::start();
    let core = rig.signed_in();
    assert!(!block_on(core.load_people()));
    assert!(core.people(String::new()).is_empty());
    rig.runtime.block_on(Mock::given(method("GET")).and(path("/api/v1/users/search")).respond_with(ok(json!([]))).mount(&rig.server));
    assert!(block_on(core.load_people()));
}
