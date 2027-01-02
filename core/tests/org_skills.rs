//! Integration and wire-contract tests for organization skills (`core/src/org_skills.rs`).

#[path = "support/envelope.rs"]
mod envelope;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use cac_core::{
    Config, Core, Listener, OrgSkillDetail, OrgSkillFile, OrgSkillInput, OrgSkillSummary,
    OrgSkillsState, Session, Storage,
};
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::{json, Value};
use wiremock::matchers::{body_json, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

#[path = "support/gated.rs"]
mod gated;
use gated::{until, Gate, GatedProxy};

#[derive(Default)]
struct MemoryStorage(Mutex<HashMap<String, String>>);

impl Storage for MemoryStorage {
    fn get(&self, key: &str) -> Option<String> {
        self.0.lock().unwrap().get(key).cloned()
    }
    fn set(&self, key: &str, value: &str) -> Result<(), String> {
        self.0.lock().unwrap().insert(key.into(), value.into());
        Ok(())
    }
    fn remove(&self, key: &str) {
        self.0.lock().unwrap().remove(key);
    }
}

#[derive(Default)]
struct RecordingListener {
    events: Mutex<Vec<OrgSkillsState>>,
}

impl Listener for RecordingListener {
    fn session_changed(&self, _session: Option<Session>) {}
    fn org_skills_changed(&self, state: OrgSkillsState) {
        self.events.lock().unwrap().push(state);
    }
}

fn ok(data: Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(envelope::envelope(&data))
}

fn created(data: Value) -> ResponseTemplate {
    ResponseTemplate::new(201).set_body_json(envelope::envelope(&data))
}

fn refused(status: u16, code: &str) -> ResponseTemplate {
    ResponseTemplate::new(status).set_body_json(json!({ "success": false, "error": code, "message": "Refused" }))
}

async fn setup() -> (MockServer, Core, Arc<RecordingListener>) {
    let server = MockServer::start().await;
    let listener = Arc::new(RecordingListener::default());
    let core = Core::new(Config::new(server.uri()), Arc::new(MemoryStorage::default()), listener.clone()).unwrap();
    let user: Session = serde_json::from_value(json!({ "id": "u1", "username": "alice" })).unwrap();
    core.sign_in(user, "access".into(), "refresh".into()).unwrap();
    (server, core, listener)
}

fn unread(written: &Value, rewritten: &Value, at: &str, out: &mut Vec<String>) {
    match (written, rewritten) {
        (Value::Object(w), Value::Object(r)) => {
            for (k, v) in w {
                let p = if at.is_empty() { k.clone() } else { format!("{at}.{k}") };
                match r.get(k) {
                    Some(rv) => unread(v, rv, &p, out),
                    None => out.push(p),
                }
            }
        }
        (Value::Array(w), Value::Array(r)) => {
            for (i, v) in w.iter().enumerate() {
                match r.get(i) {
                    Some(rv) => unread(v, rv, &format!("{at}[{i}]"), out),
                    None => out.push(format!("{at}[{i}]")),
                }
            }
        }
        _ => {}
    }
}

fn assert_reads_every_field<T: DeserializeOwned + Serialize>(written: &Value) -> T {
    let parsed: T = serde_json::from_value(written.clone()).expect("failed to deserialize backend payload");
    let rewritten = serde_json::to_value(&parsed).unwrap();
    let mut missing = Vec::new();
    unread(written, &rewritten, "", &mut missing);
    assert!(missing.is_empty(), "backend fields dropped by core type: {missing:?}");
    parsed
}

#[test]
fn contract_reads_every_backend_field_for_summary_and_detail() {
    let summary_wire = json!({
        "id": "sk-1",
        "orgId": "o1",
        "spaceId": "sp-1",
        "slug": "ux-review",
        "name": "UX Review",
        "description": "Review desktop screens",
        "enabled": true,
        "version": 2,
        "renderedSha256": "deadbeef",
        "decisionIds": ["d1"],
        "resolvedDecisions": [{
            "id": "d2",
            "resolvedFromId": "d1",
            "title": "Theme tokens",
            "body": "Use theme.rs",
            "decidedAt": "2026-12-19T12:00:00Z",
            "superseded": true
        }],
        "fileCount": 1,
        "latestVersion": {
            "id": "v2",
            "version": 2,
            "renderedSha256": "deadbeef",
            "changeNote": "Added checklist",
            "createdById": "u1",
            "createdByName": "alice",
            "createdAt": "2026-12-20T00:00:00Z"
        },
        "updatedAt": "2026-12-20T00:00:00Z",
        "createdAt": "2026-12-18T00:00:00Z"
    });
    let summary: OrgSkillSummary = assert_reads_every_field(&summary_wire);
    assert_eq!(summary.slug, "ux-review");

    let detail_wire = json!({
        "id": "sk-1",
        "orgId": "o1",
        "spaceId": "sp-1",
        "slug": "ux-review",
        "name": "UX Review",
        "description": "Review desktop screens",
        "body": "# Checklist\n1. Verify layout",
        "enabled": true,
        "version": 2,
        "effectiveVersion": 1,
        "renderedMarkdown": "---\nname: ux-review\n---\n# Checklist\n",
        "renderedSha256": "oldsha",
        "decisionIds": ["d1"],
        "resolvedDecisions": [{
            "id": "d2",
            "resolvedFromId": "d1",
            "title": "Theme tokens",
            "body": "Use theme.rs",
            "decidedAt": "2026-12-19T12:00:00Z",
            "superseded": true
        }],
        "files": [{ "path": "scripts/check.sh", "content": "#!/bin/sh\necho ok\n" }],
        "versions": [{
            "id": "v2",
            "version": 2,
            "renderedSha256": "deadbeef",
            "changeNote": "Added checklist",
            "createdById": "u1",
            "createdByName": "alice",
            "createdAt": "2026-12-20T00:00:00Z"
        }],
        "createdById": "u1",
        "updatedById": "u2",
        "createdAt": "2026-12-18T00:00:00Z",
        "updatedAt": "2026-12-20T00:00:00Z"
    });
    let detail: OrgSkillDetail = assert_reads_every_field(&detail_wire);
    assert_eq!(detail.effective_version, 1);
}

#[tokio::test]
async fn org_skills_lifecycle_emits_state_and_hits_expected_endpoints() {
    let (server, core, listener) = setup().await;

    let summary_v1 = json!({
        "id": "sk-1",
        "orgId": "o1",
        "spaceId": "",
        "slug": "ux-review",
        "name": "UX Review",
        "description": "Review desktop screens",
        "enabled": true,
        "version": 1,
        "renderedSha256": "sha111",
        "decisionIds": [],
        "resolvedDecisions": [],
        "fileCount": 1,
        "updatedAt": "2026-12-20T00:00:00Z",
        "createdAt": "2026-12-20T00:00:00Z"
    });
    let detail_v1 = json!({
        "id": "sk-1",
        "orgId": "o1",
        "spaceId": "",
        "slug": "ux-review",
        "name": "UX Review",
        "description": "Review desktop screens",
        "body": "# Method",
        "enabled": true,
        "version": 1,
        "effectiveVersion": 1,
        "renderedMarkdown": "---\nname: ux-review\n---\n# Method\n",
        "renderedSha256": "sha111",
        "decisionIds": [],
        "resolvedDecisions": [],
        "files": [{ "path": "references/rubric.md", "content": "Rule 1" }],
        "versions": [{
            "id": "ver-1",
            "version": 1,
            "renderedSha256": "sha111",
            "changeNote": "Initial",
            "createdById": "u1",
            "createdByName": "alice",
            "createdAt": "2026-12-20T00:00:00Z"
        }],
        "createdById": "u1",
        "updatedById": "u1",
        "createdAt": "2026-12-20T00:00:00Z",
        "updatedAt": "2026-12-20T00:00:00Z"
    });
    let detail_v2 = json!({
        "id": "sk-1",
        "orgId": "o1",
        "spaceId": "sp-1",
        "slug": "ux-review",
        "name": "UX Review Pro",
        "description": "Review desktop screens",
        "body": "# Method v2",
        "enabled": false,
        "version": 2,
        "effectiveVersion": 2,
        "renderedMarkdown": "---\nname: ux-review\n---\n# Method v2\n",
        "renderedSha256": "sha222",
        "decisionIds": ["dec-1"],
        "resolvedDecisions": [],
        "files": [{ "path": "references/rubric.md", "content": "Rule 2" }],
        "versions": [
            { "id": "ver-2", "version": 2, "renderedSha256": "sha222", "changeNote": "Updated", "createdById": "u1", "createdByName": "alice", "createdAt": "2026-12-20T01:00:00Z" },
            { "id": "ver-1", "version": 1, "renderedSha256": "sha111", "changeNote": "Initial", "createdById": "u1", "createdByName": "alice", "createdAt": "2026-12-20T00:00:00Z" }
        ],
        "createdById": "u1",
        "updatedById": "u1",
        "createdAt": "2026-12-20T00:00:00Z",
        "updatedAt": "2026-12-20T01:00:00Z"
    });

    Mock::given(method("GET"))
        .and(path("/api/v1/orgs/o1/skills"))
        .and(query_param("includeDisabled", "true"))
        .respond_with(ok(json!([summary_v1])))
        .mount(&server)
        .await;

    let skills = core.org_skills().list("o1").await.unwrap();
    assert_eq!(skills.len(), 1);
    assert_eq!(core.org_skills().state().selected_slug.as_deref(), Some("ux-review"));

    Mock::given(method("GET"))
        .and(path("/api/v1/orgs/o1/skills/ux-review"))
        .and(query_param("version", "1"))
        .respond_with(ok(detail_v1.clone()))
        .mount(&server)
        .await;

    let hist = core.org_skills().load_detail("o1", "ux-review", Some(1)).await.unwrap();
    assert_eq!(hist.effective_version, 1);
    assert_eq!(core.org_skills().state().detail.as_ref().unwrap().files[0].path, "references/rubric.md");

    let input = OrgSkillInput {
        slug: "ux-review".into(),
        name: "UX Review".into(),
        description: "Review desktop screens".into(),
        body: "# Method".into(),
        space_id: String::new(),
        decision_ids: Vec::new(),
        files: vec![OrgSkillFile { path: "references/rubric.md".into(), content: "Rule 1".into() }],
        enabled: true,
        change_note: "Initial".into(),
    };
    Mock::given(method("POST"))
        .and(path("/api/v1/orgs/o1/skills"))
        .and(body_json(input.create_body()))
        .respond_with(created(detail_v1.clone()))
        .mount(&server)
        .await;
    let created_detail = core.org_skills().create("o1", &input).await.unwrap();
    assert_eq!(created_detail.version, 1);

    let update_input = OrgSkillInput {
        name: "UX Review Pro".into(),
        body: "# Method v2".into(),
        space_id: "sp-1".into(),
        decision_ids: vec!["dec-1".into()],
        files: vec![OrgSkillFile { path: "references/rubric.md".into(), content: "Rule 2".into() }],
        enabled: false,
        change_note: "Updated".into(),
        ..input
    };
    Mock::given(method("PUT"))
        .and(path("/api/v1/orgs/o1/skills/sk-1"))
        .and(body_json(update_input.update_body()))
        .respond_with(ok(detail_v2.clone()))
        .mount(&server)
        .await;
    let updated = core.org_skills().update_skill("o1", "sk-1", &update_input).await.unwrap();
    assert_eq!(updated.version, 2);

    Mock::given(method("PUT"))
        .and(path("/api/v1/orgs/o1/skills/sk-1"))
        .and(body_json(json!({ "enabled": true })))
        .respond_with(ok(json!({
            "id": "sk-1", "orgId": "o1", "spaceId": "sp-1", "slug": "ux-review",
            "name": "UX Review Pro", "description": "Review desktop screens", "body": "# Method v2",
            "enabled": true, "version": 2, "effectiveVersion": 2,
            "renderedMarkdown": "---\n", "renderedSha256": "sha222",
            "decisionIds": ["dec-1"], "resolvedDecisions": [], "files": [], "versions": [],
            "createdById": "u1", "updatedById": "u1", "createdAt": "", "updatedAt": ""
        })))
        .mount(&server)
        .await;
    let toggled = core.org_skills().set_enabled("o1", "sk-1", true).await.unwrap();
    assert!(toggled.enabled);

    Mock::given(method("DELETE"))
        .and(path("/api/v1/orgs/o1/skills/sk-1"))
        .respond_with(ok(json!({ "deleted": true })))
        .expect(1)
        .mount(&server)
        .await;
    core.org_skills().delete("o1", "sk-1").await.unwrap();
    assert!(core.org_skills().state().detail.is_none());

    assert!(!listener.events.lock().unwrap().is_empty());
}

#[tokio::test]
async fn search_decisions_filters_decision_hits_and_surfaces_server_errors() {
    let (server, core, _listener) = setup().await;

    // Queries shorter than SEARCH_MIN_CHARS return empty without hitting the server.
    assert!(core.org_skills().search_decisions("o1", "a").await.unwrap().is_empty());

    Mock::given(method("GET"))
        .and(path("/api/v1/search/"))
        .and(query_param("orgId", "o1"))
        .and(query_param("q", "theme"))
        .respond_with(ok(json!({
            "docs": [
                { "kind": "doc", "id": "doc-1", "title": "Not a decision", "where": "Space" },
                { "kind": "decision", "id": "dec-9", "title": "Use theme tokens", "where": "Product › Overview" }
            ]
        })))
        .mount(&server)
        .await;

    let hits = core.org_skills().search_decisions("o1", "theme").await.unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].id, "dec-9");
    assert_eq!(hits[0].place.as_deref(), Some("Product › Overview"));

    Mock::given(method("POST"))
        .and(path("/api/v1/orgs/o1/skills"))
        .respond_with(refused(409, "org-skill-slug-taken"))
        .mount(&server)
        .await;

    let err = core.org_skills().create("o1", &OrgSkillInput::default()).await.unwrap_err();
    assert!(matches!(err, cac_core::ApiError::Server { status: 409, ref code, .. } if code == "org-skill-slug-taken"));
}

#[tokio::test]
async fn in_flight_writes_for_old_org_do_not_clobber_state_after_org_switch() {
    let server = MockServer::start().await;
    let proxy = GatedProxy::start(server.uri());
    let listener = Arc::new(RecordingListener::default());
    let core = Core::new(Config::new(proxy.uri()), Arc::new(MemoryStorage::default()), listener).unwrap();
    let user: Session = serde_json::from_value(json!({ "id": "u1", "username": "alice" })).unwrap();
    core.sign_in(user, "access".into(), "refresh".into()).unwrap();

    let org = |id: &str| {
        json!({
            "id": id, "name": format!("Org {id}"), "slug": id, "role": "admin",
            "memberCount": 1, "createdAt": "2026-12-01T00:00:00Z", "timezone": ""
        })
    };
    Mock::given(method("GET"))
        .and(path("/api/v1/organizations/"))
        .respond_with(ok(json!([org("o1"), org("o2")])))
        .mount(&server)
        .await;
    Mock::given(method("GET")).and(path("/api/v1/task-spaces/")).respond_with(ok(json!([]))).mount(&server).await;
    Mock::given(method("GET")).and(path("/api/v1/docs/")).respond_with(ok(json!({}))).mount(&server).await;
    Mock::given(method("GET")).and(path("/api/v1/tasks/")).respond_with(ok(json!([]))).mount(&server).await;
    Mock::given(method("GET")).and(path("/api/v1/notifications/")).respond_with(ok(json!({ "items": [], "unread": 0 }))).mount(&server).await;
    Mock::given(method("GET")).and(path("/api/v1/chat/unread")).respond_with(ok(json!([]))).mount(&server).await;
    Mock::given(method("GET")).and(path("/api/v1/dm/")).respond_with(ok(json!([]))).mount(&server).await;
    Mock::given(method("GET")).and(path("/api/v1/invitations/")).respond_with(ok(json!([]))).mount(&server).await;
    Mock::given(method("GET")).and(path("/api/v1/comms/channels")).respond_with(ok(json!([]))).mount(&server).await;
    Mock::given(method("GET")).and(path("/api/v1/orgs/o1/skills")).respond_with(ok(json!([{
        "id": "sk-o1", "orgId": "o1", "spaceId": "", "slug": "o1-skill", "name": "O1 Skill",
        "description": "Org 1", "enabled": true, "version": 1, "renderedSha256": "sha1",
        "decisionIds": [], "resolvedDecisions": [], "fileCount": 0, "updatedAt": "", "createdAt": ""
    }]))).mount(&server).await;
    Mock::given(method("GET")).and(path("/api/v1/orgs/o2/skills")).respond_with(ok(json!([{
        "id": "sk-o2", "orgId": "o2", "spaceId": "", "slug": "o2-skill", "name": "O2 Skill",
        "description": "Org 2", "enabled": true, "version": 1, "renderedSha256": "sha2",
        "decisionIds": [], "resolvedDecisions": [], "fileCount": 0, "updatedAt": "", "createdAt": ""
    }]))).mount(&server).await;

    core.orgs().load().await;
    assert!(core.switch_org("o1").await);
    core.org_skills().list("o1").await.unwrap();
    let o1_hits_before = server.received_requests().await.unwrap().iter().filter(|r| r.url.path() == "/api/v1/orgs/o1/skills").count();

    let o1_detail = json!({
        "id": "sk-o1-new", "orgId": "o1", "spaceId": "", "slug": "o1-created", "name": "O1 Created",
        "description": "Org 1", "body": "# Body", "enabled": true, "version": 1, "effectiveVersion": 1,
        "renderedMarkdown": "# Body", "renderedSha256": "sha1new", "decisionIds": [], "resolvedDecisions": [],
        "files": [], "versions": [], "createdById": "u1", "updatedById": "u1", "createdAt": "", "updatedAt": ""
    });

    // Gate an in-flight create, switch to o2, load o2 skills, then release the o1 write.
    let create_gate = Gate::default();
    let create_mock = Mock::given(method("POST"))
        .and(path("/api/v1/orgs/o1/skills"))
        .respond_with(create_gate.hold(created(o1_detail.clone())))
        .mount_as_scoped(&server)
        .await;
    let core_for_write = core.clone();
    let write_task = tokio::spawn(async move {
        let input = OrgSkillInput {
            slug: "o1-created".into(),
            name: "O1 Created".into(),
            description: "Org 1".into(),
            body: "# Body".into(),
            ..Default::default()
        };
        core_for_write.org_skills().create("o1", &input).await
    });
    until("o1 create is in flight", || create_gate.held() == 1).await;

    assert!(core.switch_org("o2").await);
    core.org_skills().list("o2").await.unwrap();
    assert_eq!(core.org_skills().state().org_id.as_deref(), Some("o2"));

    create_gate.open();
    write_task.await.unwrap().unwrap();
    drop(create_mock);

    let state = core.org_skills().state();
    assert_eq!(state.org_id.as_deref(), Some("o2"));
    assert_eq!(state.skills.len(), 1);
    assert_eq!(state.skills[0].slug, "o2-skill");
    assert!(state.detail.is_none(), "in-flight o1 create leaked o1 detail into o2");
    let o1_hits_after = server.received_requests().await.unwrap().iter().filter(|r| r.url.path() == "/api/v1/orgs/o1/skills").count();
    assert_eq!(o1_hits_after, o1_hits_before + 1, "in-flight o1 create reloaded o1 list after switching to o2");

    // Verify update_skill, set_enabled, and delete also respect org switches while in flight.
    for (op_name, method_name) in [("update", "PUT"), ("toggle", "PUT"), ("delete", "DELETE")] {
        assert!(core.switch_org("o1").await);
        core.org_skills().list("o1").await.unwrap();
        let op_gate = Gate::default();
        let op_mock = Mock::given(method(method_name))
            .and(path("/api/v1/orgs/o1/skills/sk-o1"))
            .respond_with(op_gate.hold(ok(if method_name == "DELETE" { json!({ "deleted": true }) } else { o1_detail.clone() })))
            .mount_as_scoped(&server)
            .await;
        let core_bg = core.clone();
        let task = tokio::spawn(async move {
            match op_name {
                "update" => core_bg.org_skills().update_skill("o1", "sk-o1", &OrgSkillInput {
                    name: "O1 Updated".into(),
                    description: "Org 1".into(),
                    body: "# Body".into(),
                    ..Default::default()
                }).await.map(|_| ()),
                "toggle" => core_bg.org_skills().set_enabled("o1", "sk-o1", false).await.map(|_| ()),
                _ => core_bg.org_skills().delete("o1", "sk-o1").await,
            }
        });
        until("o1 op is in flight", || op_gate.held() == 1).await;

        assert!(core.switch_org("o2").await);
        core.org_skills().list("o2").await.unwrap();
        op_gate.open();
        task.await.unwrap().unwrap();
        drop(op_mock);

        let st = core.org_skills().state();
        assert_eq!(st.org_id.as_deref(), Some("o2"), "{op_name} clobbered org_id");
        assert_eq!(st.skills[0].slug, "o2-skill", "{op_name} clobbered o2 skills");
        assert!(st.detail.is_none(), "{op_name} leaked o1 detail into o2");
    }
}
