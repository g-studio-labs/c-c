//! La documentación como la usa un teléfono, contra un servidor de mentira.

use std::sync::Arc;

use cac_core::{Gate, Locale};
use cac_mobile::{CacCore, Changed, CoreListener, HostError, MobileConfig, SecureStorage};
use pollster::block_on;
use serde_json::{json, Value};
use wiremock::matchers::{body_partial_json, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

struct Phone;

impl SecureStorage for Phone {
    fn get(&self, _key: String) -> Result<Option<String>, HostError> {
        Ok(None)
    }
    fn set(&self, _key: String, _value: String) -> Result<(), HostError> {
        Ok(())
    }
    fn remove(&self, _key: String) -> Result<(), HostError> {
        Ok(())
    }
}

impl CoreListener for Phone {
    fn session_changed(&self, _session: Option<cac_core::Session>) -> Result<(), HostError> {
        Ok(())
    }
    fn orgs_changed(&self, _state: cac_core::OrgsState) -> Result<(), HostError> {
        Ok(())
    }
    fn tree_changed(&self, _state: cac_core::TreeState) -> Result<(), HostError> {
        Ok(())
    }
    fn my_work_changed(&self, _state: cac_core::MyWorkState) -> Result<(), HostError> {
        Ok(())
    }
    fn connection_changed(&self, _state: cac_core::ConnectionState) -> Result<(), HostError> {
        Ok(())
    }
    fn changed(&self, _what: Changed) -> Result<(), HostError> {
        Ok(())
    }
    fn server_event(&self, _event: cac_core::ServerEvent) -> Result<(), HostError> {
        Ok(())
    }
}

fn ok(data: Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({ "success": true, "data": data }))
}

const WHEN: &str = "2026-12-18T16:30:00Z";

fn server(runtime: &tokio::runtime::Runtime) -> MockServer {
    let server = runtime.block_on(MockServer::start());
    let org = json!({ "id": "o1", "name": "Demo", "slug": "demo", "role": "admin", "createdAt": WHEN });
    let space = json!({ "id": "s1", "orgId": "o1", "name": "Product", "color": "", "folders": [], "people": [],
        "lists": [{ "id": "l1", "name": "Backlog", "openCount": 0, "taskCount": 0 }] });
    let marks = json!({
        "space:s1": { "written": true, "maintainerId": "u1", "maintainerName": "Ana", "reviewedAt": WHEN },
        "list:l1": { "written": true, "stale": true, "reviewedAt": "2026-07-01T12:00:00Z" },
    });
    let decision = |id: &str, title: &str, extra: Value| {
        let mut base = json!({ "id": id, "title": title, "body": "Because.", "decidedAt": WHEN, "origin": "message", "originTitle": "product", "links": [] });
        base.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        base
    };
    let tab = |key: &str, body: &str| json!({ "key": key, "body": body, "bodyHash": "h", "updatedAt": WHEN, "sections": [] });
    let document = json!({
        "doc": { "id": "d1", "updatedAt": WHEN },
        "tabs": [tab("overview", "## What this is\n\nA shop."), tab("links", "")],
        "decisions": [
            decision("dec2", "One provider", json!({ "supersedesId": "dec1" })),
            decision("dec1", "Two providers", json!({ "supersededById": "dec2", "decidedAt": "2025-10-30T12:00:00Z" })),
        ],
    });
    let page = json!({
        "page": { "id": "p1", "title": "How we ship", "body": "Branches.", "bodyHash": "h", "updatedAt": WHEN, "sections": [] },
        "breadcrumb": [], "children": [], "referencedFrom": [],
    });
    let pages = json!([{ "id": "p1", "rank": "1", "title": "How we ship", "hasBody": true, "updatedAt": WHEN }]);
    let routes = [
        ("/api/v1/organizations/", json!([org])),
        ("/api/v1/task-spaces/", json!([space])),
        ("/api/v1/tasks/", json!([])),
        ("/api/v1/docs/", marks),
        ("/api/v1/docs/space/s1", document),
        ("/api/v1/docs/space/s1/pages", pages),
        ("/api/v1/docs/space/s1/pages/p1", page),
    ];
    for (route, body) in routes {
        runtime.block_on(Mock::given(method("GET")).and(path(route)).respond_with(ok(body)).mount(&server));
    }
    let session = json!({ "accessToken": "a", "refreshToken": "r", "session": { "id": "u1", "username": "ana" } });
    runtime.block_on(Mock::given(method("POST")).and(path("/api/v1/auth/login")).respond_with(ok(session)).mount(&server));
    server
}

fn signed_in() -> (tokio::runtime::Runtime, MockServer, Arc<CacCore>) {
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap();
    let server = server(&runtime);
    let config = MobileConfig { base_url: server.uri(), allow_plain_http: true };
    let core = CacCore::new(config, Box::new(Phone), Box::new(Phone)).unwrap();
    block_on(core.login("ana".into(), "password-1".into())).unwrap();
    block_on(core.open_workspace());
    (runtime, server, core)
}

/// Catches: a view with no visit to tell it from the previous person's, tabs
/// that do not say which one is empty or open, and a decision that does not say
/// what it replaced.
#[test]
fn a_document_is_read_in_one_piece() {
    let (_runtime, _server, core) = signed_in();
    block_on(core.open_doc("s1".into()));

    let view = core.doc_view(Locale::En);
    assert_eq!(view.visit, core.workspace().visit);
    assert!(view.target.is_some());
    let tab = |key: &str| view.tabs.iter().find(|tab| tab.key == key).unwrap();
    assert!(tab("overview").selected && !tab("overview").empty);
    assert!(tab("links").empty && !tab("links").selected);
    assert!(!view.pieces.is_empty());
    // El registro va en su pestaña.
    assert!(view.decisions.is_empty());
    core.show_doc_tab("decisions".into());
    let view = core.doc_view(Locale::En);
    let note = |id: &str| view.decisions.iter().find(|card| card.id == id).unwrap().note.clone().unwrap_or_default();
    // Una fecha de otro año se dice con números, sin hora.
    assert_eq!(view.decisions[1].date, "10/30/25");
    assert!(note("dec2").contains("Two providers"), "{}", note("dec2"));
    assert!(note("dec1").contains("One provider"), "{}", note("dec1"));
}

/// Catches: a tab left marked as open while a page is being read.
#[test]
fn a_link_to_a_page_opens_it_and_no_tab_stays_marked() {
    let (_runtime, _server, core) = signed_in();
    block_on(core.open_doc("s1".into()));
    block_on(core.follow_doc_link("/tasks?doc=space:s1&page=p1".into()));

    let view = core.doc_view(Locale::En);
    assert!(view.on_page);
    assert_eq!(view.page_title.as_deref(), Some("How we ship"));
    assert!(view.tabs.iter().all(|tab| !tab.selected));
}

/// Catches: «needs attention» listing everything that is written.
#[test]
fn attention_lists_only_what_needs_it() {
    let (_runtime, _server, core) = signed_in();
    let ids: Vec<String> = core.doc_attention(String::new(), Locale::En).into_iter().map(|row| row.id).collect();
    assert_eq!(ids, ["l1"]);
}

/// Catches: the previous person's document or tree still readable after
/// signing out.
#[test]
fn nothing_of_the_documentation_outlives_the_session() {
    let (_runtime, _server, core) = signed_in();
    block_on(core.open_doc("s1".into()));
    let visit = core.doc_view(Locale::En).visit;
    assert!(!core.doc_tree_rows(String::new(), Locale::En).is_empty());

    block_on(core.logout());

    assert_eq!(core.gate(), Gate::SignIn);
    let view = core.doc_view(Locale::En);
    assert_ne!(view.visit, visit);
    assert!(view.target.is_none() && view.pieces.is_empty() && view.decisions.is_empty());
    assert!(core.doc_tree_rows(String::new(), Locale::En).is_empty());
}

/// The server already has another version of the overview.
fn someone_saved_first(runtime: &tokio::runtime::Runtime, server: &MockServer) {
    let theirs = json!({ "doc": null, "decisions": [],
        "tabs": [{ "key": "overview", "body": "Theirs.", "bodyHash": "h2", "updatedByName": "Bob", "updatedAt": WHEN, "sections": [] }] });
    let refused = ResponseTemplate::new(409).set_body_json(json!({ "success": false, "error": "doc-conflict", "message": "Raw", "data": theirs }));
    // Sólo se rechaza lo que sale de la versión leída.
    runtime.block_on(
        Mock::given(method("PUT")).and(path("/api/v1/docs/space/s1/tabs/overview")).and(body_partial_json(json!({ "baseHash": "h" }))).respond_with(refused).mount(server),
    );
}

/// Catches: a save that does not say which version it started from, and a
/// conflict that loses what was typed or hides what is stored.
#[test]
fn someone_elses_save_leaves_both_texts_to_look_at() {
    let (runtime, server, core) = signed_in();
    someone_saved_first(&runtime, &server);
    block_on(core.open_doc("s1".into()));
    assert!(core.doc_view(Locale::En).editable);
    assert!(core.start_doc_edit());
    let session = core.doc_view(Locale::En).edit.unwrap().session;
    core.draft_doc_body(session, "Mine.".into());
    block_on(core.save_doc());

    let edit = core.doc_view(Locale::En).edit.unwrap();
    assert_eq!(edit.body, "Mine.");
    assert_eq!(edit.theirs.as_deref(), Some("Theirs."));
    assert!(edit.conflict.unwrap().contains("Bob"));
    assert!(!edit.can_save);
}

/// Catches: a keystroke of an abandoned box written into the next draft.
#[test]
fn a_keystroke_of_another_draft_is_dropped() {
    let (_runtime, _server, core) = signed_in();
    block_on(core.open_doc("s1".into()));
    core.start_doc_edit();
    let old = core.doc_view(Locale::En).edit.unwrap().session;
    core.cancel_doc_edit();
    core.new_doc_page(None);
    core.draft_doc_body(old, "Stale.".into());
    core.draft_doc_title(old, "Stale".into());

    let edit = core.doc_view(Locale::En).edit.unwrap();
    assert_eq!((edit.body.as_str(), edit.title.as_str()), ("", ""));
    assert!(edit.has_title && edit.heading.is_some());
}

/// Catches: leaving with unsaved text without asking.
#[test]
fn leaving_with_unsaved_text_asks_first() {
    let (_runtime, _server, core) = signed_in();
    block_on(core.open_doc("s1".into()));
    core.start_doc_edit();
    let session = core.doc_view(Locale::En).edit.unwrap().session;
    core.draft_doc_body(session, "Mine.".into());
    core.close_doc();

    let view = core.doc_view(Locale::En);
    assert!(view.target.is_some());
    assert!(view.edit.unwrap().question.is_some());
    block_on(core.answer_doc_question(false));
    assert_eq!(core.doc_view(Locale::En).edit.unwrap().body, "Mine.");
}
