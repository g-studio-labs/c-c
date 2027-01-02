//! What the web and the Tauri app ask of the organizations and the account,
//! against a fake server. Each test says the breakage it catches.

#[path = "support/envelope.rs"]
mod envelope;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use cac_core::{Config, Core, InvitationsState, Listener, OrgAsk, Session, Storage, UsersState};
use serde_json::{json, Value};
use wiremock::matchers::{body_json, header, method, path, query_param};
use wiremock::{Mock, MockBuilder, MockServer, ResponseTemplate};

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

/// Keeps the last thing it was told.
#[derive(Default)]
struct Told {
    users: Mutex<Option<UsersState>>,
    invitations: Mutex<Option<InvitationsState>>,
}

impl Listener for Told {
    fn session_changed(&self, _: Option<Session>) {}
    fn users_changed(&self, state: UsersState) {
        *self.users.lock().unwrap() = Some(state);
    }
    fn invitations_changed(&self, state: InvitationsState) {
        *self.invitations.lock().unwrap() = Some(state);
    }
}

struct Rig {
    server: MockServer,
    core: Core,
    told: Arc<Told>,
}

fn ok(data: Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(envelope::envelope(&data))
}

fn refused(status: u16, code: &str) -> ResponseTemplate {
    ResponseTemplate::new(status).set_body_json(json!({ "success": false, "error": code, "message": "No" }))
}

fn on(verb: &str, route: &str) -> MockBuilder {
    Mock::given(method(verb)).and(path(route.to_string()))
}

fn org(id: &str, role: &str) -> Value {
    json!({ "id": id, "name": format!("Org {id}"), "slug": id, "role": role, "memberCount": 2, "createdAt": "2026-06-09T12:00:00Z" })
}

fn person(id: &str, superadmin: bool) -> Session {
    serde_json::from_value(json!({ "id": id, "username": "ana", "superadmin": superadmin })).unwrap()
}

/// Ana in, with those organizations.
async fn rig(superadmin: bool, orgs: Value) -> Rig {
    let server = MockServer::start().await;
    let told = Arc::new(Told::default());
    let core = Core::new(Config::new(server.uri()), Arc::new(MemoryStorage::default()), told.clone()).unwrap();
    core.sign_in(person("u-ana", superadmin), "access".into(), "refresh".into()).unwrap();
    on("GET", "/api/v1/organizations/").respond_with(ok(orgs)).up_to_n_times(1).mount(&server).await;
    core.ask_org(OrgAsk::LoadOrgs).await.unwrap();
    Rig { server, core, told }
}

fn ask(raw: Value) -> OrgAsk {
    serde_json::from_value(raw).unwrap()
}

impl Rig {
    async fn code(&self, raw: Value) -> String {
        self.core.ask_org(ask(raw)).await.unwrap_err().code
    }

    async fn asks(&self, raw: Value) -> Value {
        self.core.ask_org(ask(raw)).await.unwrap()
    }

    async fn sent(&self, verb: &str, route: &str) -> Vec<Value> {
        let all = self.server.received_requests().await.unwrap();
        all.iter()
            .filter(|request| request.method.as_str() == verb && request.url.path() == route)
            .map(|request| serde_json::from_slice(&request.body).unwrap_or(Value::Null))
            .collect()
    }
}

// ─── The people of the platform ──────────────────────────────────────────────

fn user(id: &str, username: &str) -> Value {
    json!({ "id": id, "username": username, "email": format!("{username}@x.io"), "name": username, "isSuperadmin": id == "u-ana", "createdAt": "2026-06-09T12:00:00Z" })
}

/// Breakage it catches: any of the four reaching the server for someone who is
/// not a superadmin, or being refused without a code to say why.
#[tokio::test]
async fn only_a_superadmin_touches_the_people_of_the_platform() {
    let rig = rig(false, json!([org("o1", "admin")])).await;
    let form = json!({ "username": "dan", "password": "12345678", "name": "Dan", "email": "dan@x.io" });
    for raw in [
        json!({ "ask": "loadUsers" }),
        json!({ "ask": "createUser", "form": form }),
        json!({ "ask": "editUser", "id": "u-bea", "form": { "name": "B", "email": "b@x.io" } }),
        json!({ "ask": "deleteUser", "id": "u-bea" }),
    ] {
        assert_eq!(rig.code(raw).await, "superadmin-required");
    }
    let all = rig.server.received_requests().await.unwrap();
    assert!(all.iter().all(|request| !request.url.path().starts_with("/api/v1/users")), "it was asked of the server");
    assert_eq!(rig.core.users().state(), UsersState::default());
}

/// Breakages it catches: not keeping the list in order; a superadmin taking
/// their own role away, which nobody could give back; deleting oneself; one
/// who was deleted still on the list; not telling whoever paints.
#[tokio::test]
async fn a_superadmin_keeps_the_list_and_never_locks_themselves_out() {
    let rig = rig(true, json!([])).await;
    on("GET", "/api/v1/users/").respond_with(ok(json!([user("u-ana", "ana"), user("u-eve", "eve")]))).mount(&rig.server).await;
    on("POST", "/api/v1/users/").respond_with(ok(user("u-bea", "Bea"))).mount(&rig.server).await;
    on("PATCH", "/api/v1/users/u-ana").respond_with(ok(Value::Null)).mount(&rig.server).await;
    on("PATCH", "/api/v1/users/u-bea").respond_with(ok(Value::Null)).mount(&rig.server).await;
    on("DELETE", "/api/v1/users/u-eve").respond_with(ok(Value::Null)).mount(&rig.server).await;

    rig.asks(json!({ "ask": "loadUsers" })).await;
    rig.asks(json!({ "ask": "createUser", "form": { "username": "Bea", "password": "12345678", "name": "Bea", "email": "bea@x.io" } })).await;
    let names = |state: &UsersState| state.users.iter().map(|user| user.username.clone()).collect::<Vec<_>>();
    assert_eq!(names(&rig.core.users().state()), ["ana", "Bea", "eve"]);

    rig.asks(json!({ "ask": "editUser", "id": "u-ana", "form": { "name": "Ana R", "email": "ana@x.io", "isSuperadmin": false } })).await;
    rig.asks(json!({ "ask": "editUser", "id": "u-bea", "form": { "name": "Bea", "email": "bea@x.io", "isSuperadmin": true } })).await;
    assert_eq!(rig.sent("PATCH", "/api/v1/users/u-ana").await, [json!({ "name": "Ana R", "email": "ana@x.io" })]);
    assert_eq!(rig.sent("PATCH", "/api/v1/users/u-bea").await, [json!({ "name": "Bea", "email": "bea@x.io", "isSuperadmin": true })]);
    let state = rig.core.users().state();
    assert!(state.users[0].is_superadmin && state.users[1].is_superadmin);
    assert_eq!(state.users[0].name, "Ana R");

    assert_eq!(rig.code(json!({ "ask": "deleteUser", "id": "u-ana" })).await, "self-delete");
    assert!(rig.sent("DELETE", "/api/v1/users/u-ana").await.is_empty());
    rig.asks(json!({ "ask": "deleteUser", "id": "u-eve" })).await;
    assert_eq!(names(rig.told.users.lock().unwrap().as_ref().unwrap()), ["ana", "Bea"]);
}

/// Breakage it catches: the list staying in sight of someone whose role was
/// just taken away.
#[tokio::test]
async fn who_stops_being_a_superadmin_stops_seeing_the_people() {
    let rig = rig(true, json!([])).await;
    on("GET", "/api/v1/users/").respond_with(ok(json!([user("u-eve", "eve")]))).mount(&rig.server).await;
    rig.asks(json!({ "ask": "loadUsers" })).await;
    assert_eq!(rig.core.users().state().users.len(), 1);
    rig.core.update_session(person("u-ana", false)).unwrap();
    assert!(rig.core.users().state().users.is_empty());
}

/// Breakages it catches: losing the organization, which takes whoever asks out
/// of the answer; sending an empty one; asking for nothing.
#[tokio::test]
async fn people_are_searched_among_colleagues_or_everywhere() {
    let rig = rig(false, json!([])).await;
    on("GET", "/api/v1/users/search").and(query_param("orgId", "o1")).respond_with(ok(json!([{ "id": "u-ana", "username": "ana" }]))).with_priority(1).mount(&rig.server).await;
    on("GET", "/api/v1/users/search").and(query_param("q", "a&b")).respond_with(ok(json!([{ "id": "u-dan", "username": "dan" }]))).mount(&rig.server).await;
    assert_eq!(rig.asks(json!({ "ask": "searchPeople", "query": " a&b ", "orgId": "o1" })).await, json!([{ "id": "u-ana", "username": "ana" }]));
    assert_eq!(rig.asks(json!({ "ask": "searchPeople", "query": "a&b" })).await, json!([{ "id": "u-dan", "username": "dan" }]));
    let everywhere = rig.server.received_requests().await.unwrap().pop().unwrap();
    assert!(!everywhere.url.query().unwrap().contains("orgId"));
    assert_eq!(rig.asks(json!({ "ask": "searchPeople", "query": "  " })).await, json!([]));
    assert_eq!(rig.sent("GET", "/api/v1/users/search").await.len(), 2);
}

// ─── An organization ─────────────────────────────────────────────────────────

/// Breakages it catches: asking for what was sent without being allowed to see
/// it (the 403 would take the members down with it); not asking for whoever
/// manages, be it by role or by being a superadmin.
#[tokio::test]
async fn what_was_sent_is_only_asked_by_who_manages() {
    for (superadmin, role, sees) in [(false, "member", false), (false, "viewer", false), (false, "admin", true), (true, "member", true)] {
        let rig = rig(superadmin, json!([org("o1", role)])).await;
        on("GET", "/api/v1/organizations/o1/members").respond_with(ok(json!([{ "userId": "u-ana", "username": "ana", "role": role }]))).mount(&rig.server).await;
        on("GET", "/api/v1/organizations/o1/invitations")
            .respond_with(if sees { ok(json!([{ "id": "i1", "role": "member" }])) } else { refused(403, "forbidden") })
            .mount(&rig.server)
            .await;
        let roster = rig.asks(json!({ "ask": "roster", "orgId": "o1" })).await;
        assert_eq!(roster["members"][0]["userId"], "u-ana");
        assert_eq!(roster["invitations"].as_array().unwrap().len(), usize::from(sees), "{role}, superadmin {superadmin}");
        assert_eq!(rig.sent("GET", "/api/v1/organizations/o1/invitations").await.len(), usize::from(sees));
    }
}

/// Breakages it catches: taking someone else out moving *you* somewhere else;
/// taking yourself out and still looking at it.
#[tokio::test]
async fn taking_yourself_out_leaves_it_and_taking_another_does_not() {
    let rig = rig(false, json!([org("o1", "admin"), org("o2", "member")])).await;
    for id in ["u-bea", "u-ana"] {
        on("DELETE", &format!("/api/v1/organizations/o1/members/{id}")).respond_with(ok(Value::Null)).mount(&rig.server).await;
    }
    rig.asks(json!({ "ask": "removeMember", "orgId": "o1", "userId": "u-bea" })).await;
    assert_eq!(rig.core.orgs().state().current_org_id.as_deref(), Some("o1"));
    rig.asks(json!({ "ask": "removeMember", "orgId": "o1", "userId": "u-ana" })).await;
    assert_eq!(rig.core.orgs().state().current_org_id.as_deref(), Some("o2"));
}

/// Breakage it catches: a list that could not be read passing for a good one,
/// or taking the one there was with it.
#[tokio::test]
async fn organizations_that_do_not_load_say_why_and_keep_the_ones_there_were() {
    let rig = rig(false, json!([org("o1", "admin")])).await;
    on("GET", "/api/v1/organizations/").respond_with(refused(500, "db-down")).mount(&rig.server).await;
    let error = rig.core.ask_org(OrgAsk::LoadOrgs).await.unwrap_err();
    assert_eq!((error.code.as_str(), error.status), ("db-down", 500));
    assert_eq!(rig.core.orgs().state().orgs.len(), 1);
}

/// Breakage it catches: what another app remembered from before taking the
/// place of the one the core is looking at, or not counting when it has none.
#[tokio::test]
async fn what_was_remembered_before_gives_way_to_what_the_core_knows() {
    let known = rig(false, json!([org("o1", "admin"), org("o2", "member")])).await;
    known.asks(json!({ "ask": "rememberedOrg", "orgId": "o2" })).await;
    assert_eq!(known.core.orgs().state().current_org_id.as_deref(), Some("o1"));

    let server = MockServer::start().await;
    let core = Core::new(Config::new(server.uri()), Arc::new(MemoryStorage::default()), Arc::new(Told::default())).unwrap();
    core.sign_in(person("u-ana", false), "access".into(), "refresh".into()).unwrap();
    on("GET", "/api/v1/organizations/").respond_with(ok(json!([org("o1", "admin"), org("o2", "member")]))).mount(&server).await;
    core.ask_org(ask(json!({ "ask": "rememberedOrg", "orgId": "o2" }))).await.unwrap();
    core.ask_org(OrgAsk::LoadOrgs).await.unwrap();
    assert_eq!(core.orgs().state().current_org_id.as_deref(), Some("o2"));
}

// ─── Invitations ─────────────────────────────────────────────────────────────

fn invitation(id: &str) -> Value {
    json!({ "id": id, "orgId": "o9", "orgName": "Nueve", "role": "member", "status": "pending", "invitedBy": "bea", "createdAt": "2026-11-20T10:00:00Z" })
}

/// Breakages it catches: one that was answered still waiting because reading
/// the list again failed; a failed reading emptying the list; not telling.
#[tokio::test]
async fn an_answered_invitation_goes_away_even_if_the_list_does_not_load() {
    let rig = rig(false, json!([org("o1", "member")])).await;
    on("GET", "/api/v1/invitations/").respond_with(ok(json!([invitation("a"), invitation("b"), invitation("c")]))).up_to_n_times(1).mount(&rig.server).await;
    on("GET", "/api/v1/invitations/").respond_with(refused(500, "down")).mount(&rig.server).await;
    on("POST", "/api/v1/invitations/a/accept").respond_with(ok(Value::Null)).mount(&rig.server).await;
    on("POST", "/api/v1/invitations/b/decline").respond_with(ok(Value::Null)).mount(&rig.server).await;
    on("POST", "/api/v1/invitations/c/decline").respond_with(refused(410, "invitation-expired")).mount(&rig.server).await;
    on("POST", "/api/v1/auth/refresh").respond_with(ok(json!({ "accessToken": "a2", "refreshToken": "r2" }))).mount(&rig.server).await;

    rig.asks(json!({ "ask": "loadInvitations" })).await;
    assert_eq!(rig.asks(json!({ "ask": "acceptInvitation", "id": "a" })).await, json!(true));
    rig.asks(json!({ "ask": "declineInvitation", "id": "b" })).await;
    assert_eq!(rig.code(json!({ "ask": "declineInvitation", "id": "c" })).await, "invitation-expired");
    let told = rig.told.invitations.lock().unwrap().clone().unwrap();
    assert_eq!(told.pending.iter().map(|one| one.id.as_str()).collect::<Vec<_>>(), ["c"]);
    assert!(!told.loading);
}

// ─── Skills ──────────────────────────────────────────────────────────────────

fn skill(slug: &str) -> Value {
    json!({ "id": format!("id-{slug}"), "orgId": "o1", "slug": slug, "name": slug, "description": "d", "version": 1, "enabled": true })
}

fn skill_at(slug: &str, version: i64, shown: i64) -> Value {
    let mut skill = skill(slug);
    skill["version"] = json!(version);
    skill["effectiveVersion"] = json!(shown);
    skill["body"] = json!(format!("body {shown}"));
    skill
}

/// Breakages it catches: a list with its first skill chosen and nothing that
/// says it still has to be read; coming back to it and finding, ready to be
/// edited, what it said before somebody else wrote it, or the old version that
/// was being looked at.
#[tokio::test]
async fn coming_back_to_the_skills_reads_the_open_one_again() {
    let rig = rig(false, json!([org("o1", "member")])).await;
    let (list, one) = ("/api/v1/orgs/o1/skills", "/api/v1/orgs/o1/skills/one");
    on("GET", list).respond_with(ok(json!([skill_at("one", 1, 1), skill("two")]))).up_to_n_times(1).mount(&rig.server).await;
    on("GET", list).respond_with(ok(json!([skill_at("one", 2, 2), skill("two")]))).mount(&rig.server).await;
    on("GET", one).and(query_param("version", "1")).respond_with(ok(skill_at("one", 2, 1))).with_priority(1).mount(&rig.server).await;
    on("GET", one).respond_with(ok(skill_at("one", 1, 1))).up_to_n_times(1).mount(&rig.server).await;
    on("GET", one).respond_with(ok(skill_at("one", 2, 2))).mount(&rig.server).await;
    let detail = || rig.core.org_skills().state().detail;
    let enter = json!({ "ask": "loadSkills", "orgId": "o1", "entering": true });

    assert_eq!(rig.asks(enter.clone()).await, json!({ "slug": "one", "version": null }));
    rig.asks(json!({ "ask": "loadSkill", "orgId": "o1", "slug": "one" })).await;
    assert_eq!(detail().unwrap().body, "body 1");

    assert_eq!(rig.asks(enter.clone()).await, json!({ "slug": "one", "version": null }));
    assert_eq!(detail(), None, "what it said before is still there to be edited");
    rig.asks(json!({ "ask": "loadSkill", "orgId": "o1", "slug": "one", "version": 1 })).await;
    assert_eq!(rig.core.org_skills().state().selected_version, Some(1));

    assert_eq!(rig.asks(enter).await, json!({ "slug": "one", "version": null }));
    assert_eq!(detail(), None, "the old version is still open");
    rig.asks(json!({ "ask": "loadSkill", "orgId": "o1", "slug": "one" })).await;
    assert_eq!(detail().unwrap().body, "body 2");
}

/// Breakages it catches: reading the list again without leaving, and the open
/// one staying as it was when the list already says it changed; the version
/// being looked at getting lost; emptying what is still good.
#[tokio::test]
async fn reading_the_skills_again_keeps_the_open_one_only_while_it_is_the_same() {
    let rig = rig(false, json!([org("o1", "member")])).await;
    let (list, one) = ("/api/v1/orgs/o1/skills", "/api/v1/orgs/o1/skills/one");
    let mut off = skill_at("one", 2, 2);
    off["enabled"] = json!(false);
    for answer in [skill_at("one", 1, 1), skill_at("one", 2, 2), off] {
        on("GET", list).respond_with(ok(json!([answer]))).up_to_n_times(1).mount(&rig.server).await;
    }
    on("GET", one).and(query_param("version", "1")).respond_with(ok(skill_at("one", 2, 1))).with_priority(1).mount(&rig.server).await;
    on("GET", one).respond_with(ok(skill_at("one", 1, 1))).mount(&rig.server).await;
    let again = json!({ "ask": "loadSkills", "orgId": "o1" });
    let detail = || rig.core.org_skills().state().detail;

    rig.asks(json!({ "ask": "loadSkill", "orgId": "o1", "slug": "one" })).await;
    assert_eq!(rig.asks(again.clone()).await, json!({ "slug": "one", "version": null }));
    assert_eq!(detail().unwrap().body, "body 1");
    rig.asks(json!({ "ask": "loadSkill", "orgId": "o1", "slug": "one" })).await;
    assert_eq!(rig.asks(again.clone()).await["slug"], "one");
    assert_eq!(detail(), None, "the list says 2 and the body is the one of 1");

    rig.asks(json!({ "ask": "loadSkill", "orgId": "o1", "slug": "one", "version": 1 })).await;
    assert_eq!(rig.asks(again).await, json!({ "slug": "one", "version": 1 }));
    assert_eq!(detail(), None, "it was turned off and the one open says it is on");
}

/// Breakage it catches: one that somebody else deleted staying open, with its
/// buttons, beside a list that already marks another.
#[tokio::test]
async fn a_skill_deleted_by_somebody_else_is_closed_with_the_list() {
    let rig = rig(false, json!([org("o1", "member")])).await;
    let list = "/api/v1/orgs/o1/skills";
    on("GET", list).respond_with(ok(json!([skill("one"), skill("two")]))).up_to_n_times(1).mount(&rig.server).await;
    on("GET", list).respond_with(ok(json!([skill("two")]))).mount(&rig.server).await;
    on("GET", "/api/v1/orgs/o1/skills/one").respond_with(ok(skill("one"))).mount(&rig.server).await;
    rig.asks(json!({ "ask": "loadSkills", "orgId": "o1", "entering": true })).await;
    rig.asks(json!({ "ask": "loadSkill", "orgId": "o1", "slug": "one" })).await;
    assert_eq!(rig.asks(json!({ "ask": "loadSkills", "orgId": "o1" })).await["slug"], "two");
    assert_eq!(rig.core.org_skills().state().detail, None);
}

/// Breakages it catches: what somebody else wrote right after one's own saving
/// not being read, so that the next edit undoes it; closing what was saved
/// because the list could not be read.
#[tokio::test]
async fn a_saved_skill_stays_open_as_the_list_says() {
    let rig = rig(false, json!([org("o1", "member")])).await;
    let (list, one) = ("/api/v1/orgs/o1/skills", "/api/v1/orgs/o1/skills/one");
    on("PUT", "/api/v1/orgs/o1/skills/id-one").respond_with(ok(skill_at("one", 2, 2))).mount(&rig.server).await;
    on("GET", list).respond_with(ok(json!([skill_at("one", 3, 3)]))).up_to_n_times(1).mount(&rig.server).await;
    on("GET", list).respond_with(refused(500, "down")).mount(&rig.server).await;
    on("GET", one).respond_with(ok(skill_at("one", 3, 3))).mount(&rig.server).await;
    let save = json!({ "ask": "updateSkill", "orgId": "o1", "id": "id-one", "input": { "slug": "one", "name": "N", "description": "D", "body": "B" } });
    let open = || rig.core.org_skills().state().detail.unwrap().version;
    assert_eq!(rig.asks(save.clone()).await["version"], 2);
    assert_eq!(open(), 3);
    rig.asks(save).await;
    assert_eq!(open(), 2);
    assert_eq!(rig.sent("GET", one).await.len(), 1);
}

/// Breakage it catches: a skill asked for before choosing another organization
/// taking the place of the ones of the new one, which then never load.
#[tokio::test]
async fn a_skill_of_the_organization_of_before_is_not_opened() {
    let rig = rig(false, json!([org("o1", "member"), org("o2", "member")])).await;
    on("GET", "/api/v1/orgs/o2/skills").respond_with(ok(json!([skill("two")]))).mount(&rig.server).await;
    rig.asks(json!({ "ask": "lookAtOrg", "orgId": "o2" })).await;
    rig.asks(json!({ "ask": "loadSkills", "orgId": "o2", "entering": true })).await;
    assert_eq!(rig.asks(json!({ "ask": "loadSkill", "orgId": "o1", "slug": "one" })).await, Value::Null);
    assert!(rig.sent("GET", "/api/v1/orgs/o1/skills/one").await.is_empty());
    assert_eq!(rig.core.org_skills().state().org_id.as_deref(), Some("o2"));
}

/// Breakage it catches: a skill the server will refuse being sent, or refused
/// here without saying which rule it breaks.
#[tokio::test]
async fn a_skill_that_breaks_a_rule_is_not_sent() {
    let rig = rig(false, json!([org("o1", "member")])).await;
    let input = |slug: &str, file: &str| json!({ "slug": slug, "name": "N", "description": "D", "body": "B", "files": [{ "path": file, "content": "" }] });
    assert_eq!(rig.code(json!({ "ask": "createSkill", "orgId": "o1", "input": input("cac-mine", "scripts/a.sh") })).await, "org:skills.errReservedSlug");
    assert_eq!(rig.code(json!({ "ask": "createSkill", "orgId": "o1", "input": input("mine", "etc/passwd") })).await, "org:skills.errInvalidFilePath");
    assert_eq!(rig.code(json!({ "ask": "updateSkill", "orgId": "o1", "id": "x", "input": input("", "../a") })).await, "org:skills.errInvalidFilePath");
    assert!(rig.sent("POST", "/api/v1/orgs/o1/skills").await.is_empty() && rig.sent("PUT", "/api/v1/orgs/o1/skills/x").await.is_empty());
}

// ─── The account ─────────────────────────────────────────────────────────────

/// Breakage it catches: someone who was made to change their password going in
/// with no organizations, because the ones of before were read without any.
#[tokio::test]
async fn a_changed_password_reads_the_organizations_again() {
    let rig = rig(false, json!([])).await;
    on("POST", "/api/v1/auth/change-password").respond_with(ok(json!({ "accessToken": "a2", "refreshToken": "r2" }))).mount(&rig.server).await;
    on("GET", "/api/v1/auth/me").respond_with(ok(json!({ "id": "u-ana", "username": "ana" }))).mount(&rig.server).await;
    on("GET", "/api/v1/organizations/").and(header("Authorization", "Bearer a2")).respond_with(ok(json!([org("o1", "member")]))).mount(&rig.server).await;
    assert_eq!(rig.asks(json!({ "ask": "changePassword", "current": "old-password", "next": "new-password" })).await, json!(true));
    assert_eq!(rig.core.orgs().state().current_org_id.as_deref(), Some("o1"));
}

/// Breakages it catches: a device without the name the core gives it, or
/// without what it is recognised by; the value of a new token getting lost.
#[tokio::test]
async fn devices_come_named_and_a_new_token_brings_its_value() {
    let rig = rig(false, json!([])).await;
    let device = json!({ "id": "s1", "kind": "android", "deviceName": "Pixel", "deviceOs": "android", "version": "1", "signedInAt": "2026-12-21T02:00:00Z", "lastUsedAt": "2026-12-22T10:00:00Z", "current": true });
    on("GET", "/api/v1/auth/sessions").respond_with(ok(json!([device]))).mount(&rig.server).await;
    on("POST", "/api/v1/auth/tokens").respond_with(ok(json!({ "token": { "id": "t1", "name": "T", "scopes": ["tasks:write"] }, "value": "made-up" }))).mount(&rig.server).await;
    let rows = rig.asks(json!({ "ask": "devices", "locale": "es" })).await;
    assert_eq!((&rows[0]["id"], &rows[0]["title"], &rows[0]["details"], &rows[0]["current"]), (&json!("s1"), &json!("Pixel"), &json!("Android · 1"), &json!(true)));
    let made = rig.asks(json!({ "ask": "createToken", "name": "T", "scopes": ["tasks:write", "invented"] })).await;
    assert_eq!(made["value"], "made-up");
    assert_eq!(rig.sent("POST", "/api/v1/auth/tokens").await[0]["scopes"], json!(["tasks:write"]));
}

/// Breakages it catches: losing part of what the browser signed; adding one
/// without its name; removing one without proving who asks.
#[tokio::test]
async fn a_passkey_goes_through_as_the_browser_made_it() {
    let rig = rig(false, json!([])).await;
    let signed = json!({ "ceremonyId": "c1", "credential": { "id": "k", "response": { "attestationObject": "AAA" } } });
    let mut named = signed.clone();
    named["name"] = json!("Laptop");
    on("POST", "/api/v1/auth/passkeys").and(body_json(&named)).respond_with(ok(json!({ "id": "p1", "name": "Laptop", "createdAt": "2026-12-21T02:00:00Z" }))).mount(&rig.server).await;
    on("POST", "/api/v1/auth/passkeys/p1/remove").and(body_json(json!({ "password": "secret" }))).respond_with(ok(Value::Null)).mount(&rig.server).await;
    on("POST", "/api/v1/auth/passkeys/proof-options").respond_with(ok(json!({ "ceremonyId": "c2", "options": { "publicKey": { "challenge": "x" } } }))).mount(&rig.server).await;
    assert_eq!(rig.asks(json!({ "ask": "addPasskey", "answer": signed, "name": "Laptop" })).await["id"], "p1");
    assert_eq!(rig.asks(json!({ "ask": "passkeyProofOptions" })).await["options"]["publicKey"]["challenge"], "x");
    rig.asks(json!({ "ask": "removePasskey", "id": "p1", "proof": { "password": "secret" } })).await;
}

/// Breakages it catches: not telling whose the subscription is, which is what
/// makes the page ask for another; cutting an address at its `&`.
#[tokio::test]
async fn a_push_subscription_of_another_person_says_so() {
    let rig = rig(false, json!([])).await;
    on("POST", "/api/v1/notifications/push/subscriptions").respond_with(refused(409, "push-not-yours")).mount(&rig.server).await;
    on("DELETE", "/api/v1/notifications/push/subscriptions").and(query_param("endpoint", "https://push.test/a?b=1&c=2")).respond_with(ok(Value::Null)).expect(1).mount(&rig.server).await;
    assert_eq!(rig.code(json!({ "ask": "savePush", "subscription": { "endpoint": "https://push.test/a" } })).await, "push-not-yours");
    rig.asks(json!({ "ask": "dropPush", "endpoint": "https://push.test/a?b=1&c=2" })).await;
}

// ─── Finding things ──────────────────────────────────────────────────────────

/// Breakage it catches: the shape a screen paints changing without notice:
/// the place of a tab by its name, what was found marked, the kind in
/// lowercase.
#[tokio::test]
async fn a_search_comes_ready_to_paint() {
    let rig = rig(false, json!([org("o1", "member")])).await;
    let doc = json!({ "kind": "doc", "id": "n", "title": "Deploy", "where": "x", "tab": "runbook", "link": "/tasks?doc=list:n", "orgId": "o1", "snippet": "a **b** c" });
    on("GET", "/api/v1/search/").and(query_param("orgId", "o1")).and(query_param("q", "de")).respond_with(ok(json!({ "docs": [doc] }))).mount(&rig.server).await;
    let sections = rig.asks(json!({ "ask": "search", "query": " de ", "locale": "es" })).await;
    assert_eq!(sections.as_array().unwrap().len(), 1);
    assert_eq!(sections[0]["kind"], "docs");
    let row = &sections[0]["rows"][0];
    assert_eq!(row["place"], "Runbook");
    assert_eq!(row["snippet"][1], json!({ "text": "b", "found": true }));
    assert_eq!(row["orgId"], "o1");
}

/// Breakage it catches: a screen that cannot open a group being given what was
/// said in one, or one that can being left without it.
#[tokio::test]
async fn what_was_said_in_a_group_is_only_for_a_screen_that_opens_them() {
    let rig = rig(false, json!([org("o1", "member")])).await;
    on("GET", "/api/v1/search/").respond_with(ok(json!({}))).mount(&rig.server).await;
    rig.asks(json!({ "ask": "search", "query": "de", "locale": "es" })).await;
    rig.asks(json!({ "ask": "search", "query": "de", "locale": "es", "groups": true })).await;
    let asked: Vec<bool> = rig.server.received_requests().await.unwrap().iter().filter_map(|request| request.url.path().ends_with("/search/").then(|| request.url.query().unwrap().contains("groups=1"))).collect();
    assert_eq!(asked, [false, true]);
}

/// Breakages it catches: asking for those of another place; what was fixed
/// hiding what can still fail; an id with a space cutting the route.
#[tokio::test]
async fn incidents_are_those_of_the_place_with_the_open_ones_first() {
    let rig = rig(false, json!([])).await;
    let one = |id: &str, status: &str| json!({ "id": id, "title": id, "status": status, "recordedAt": "2026-11-02T10:00:00Z" });
    on("GET", "/api/v1/incidents/").and(query_param("node", "l-back")).respond_with(ok(json!({ "incidents": [one("a", "fixed"), one("b", "open")] }))).mount(&rig.server).await;
    on("GET", "/api/v1/servers/srv%201/incidents").respond_with(ok(json!({ "incidents": [one("c", "open")] }))).mount(&rig.server).await;
    on("GET", "/api/v1/incidents/b").respond_with(ok(json!({ "body": "why", "createdAt": "2026-11-02T10:00:00Z", "guards": ["t::a"] }))).mount(&rig.server).await;
    let of_node = rig.asks(json!({ "ask": "nodeIncidents", "node": "l-back" })).await;
    assert_eq!((&of_node[0]["id"], &of_node[1]["id"]), (&json!("b"), &json!("a")));
    assert_eq!(rig.asks(json!({ "ask": "serverIncidents", "serverId": "srv 1" })).await[0]["id"], "c");
    assert_eq!(rig.asks(json!({ "ask": "incident", "id": "b" })).await["guards"][0], "t::a");
}
