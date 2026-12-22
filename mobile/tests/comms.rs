//! Channels and conversations as a phone uses them, against a fake server.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use cac_core::{ConnectionState, Conversation, Locale, MyWorkState, OrgsState, ServerEvent, Session, TreeState};
use cac_mobile::{CacCore, CacError, CoreListener, HostError, MobileConfig, SecureStorage};
use pollster::block_on;
use serde_json::{json, Value};
use wiremock::matchers::{method, path, query_param};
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
