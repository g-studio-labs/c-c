//! La organización como la usa un teléfono, contra un servidor de mentira.

mod support;

use cac_core::Locale;
use pollster::block_on;
use serde_json::json;
use support::{ok, signed_in, WHEN};
use wiremock::matchers::{method, path};
use wiremock::{Mock, ResponseTemplate};

fn refused(code: &str) -> ResponseTemplate {
    ResponseTemplate::new(403).set_body_json(json!({ "success": false, "error": code, "message": "Not allowed" }))
}

/// Catches: a placeholder username shown, a filter that does nothing, oneself
/// removable, and a received invitation left out.
#[test]
fn the_people_of_the_organization_are_listed() {
    let (runtime, server, core) = signed_in();
    let members = json!([
        { "userId": "u1", "username": "ana", "name": "Ana Ruiz", "email": "ana@example.test", "role": "admin" },
        { "userId": "u9", "username": "pending-x1", "email": "new@example.test", "role": "member", "setupPending": true },
    ]);
    let sent = json!([{ "id": "i1", "role": "member", "invitedUser": "pat", "expiresAt": "2020-01-01T00:00:00Z" }]);
    let received = json!([{ "id": "i2", "role": "viewer", "orgName": "Harbor", "invitedBy": "bob", "createdAt": WHEN }]);
    for (route, body) in [("/api/v1/organizations/o1/members", members), ("/api/v1/organizations/o1/invitations", sent), ("/api/v1/invitations/", received)] {
        runtime.block_on(Mock::given(method("GET")).and(path(route)).respond_with(ok(body)).mount(&server));
    }

    let projects = json!([
        { "id": "r1", "name": "Shop", "orgId": "o1", "isActive": false, "rateLimitPerHour": 60, "rateLimitPerReporterPerHour": 5 },
        { "id": "r2", "name": "Elsewhere", "orgId": "o2", "isActive": true },
    ]);
    runtime.block_on(Mock::given(method("GET")).and(path("/api/v1/report-projects/")).respond_with(ok(projects)).mount(&server));

    let view = block_on(core.org_view("".into(), Locale::En));
    assert_eq!(view.integrations.iter().map(|one| (one.name.as_str(), one.status.as_str())).collect::<Vec<_>>(), [("Shop", "paused")]);
    assert!(view.integrations[0].limits.starts_with("60/h"));
    assert_eq!((view.name.as_str(), view.can_manage, view.problem.as_deref()), ("Demo", true, None));
    assert_eq!(view.members.iter().map(|one| (one.name.as_str(), one.me)).collect::<Vec<_>>(), [("Ana Ruiz", true), ("new@example.test", false)]);
    assert!(!view.members[1].detail.contains("pending-"));
    assert_eq!((view.sent[0].who.as_str(), view.sent[0].expired), ("pat", true));
    assert_eq!((view.received[0].who.as_str(), view.received[0].role_label.as_str()), ("Harbor", "Viewer"));

    assert_eq!(block_on(core.org_view("new@".into(), Locale::En)).members.len(), 1);
}

/// Catches: someone who is not of one's people added without being asked, and
/// a refusal that passes for done.
#[test]
fn adding_invites_when_the_server_asks_for_it() {
    let (runtime, server, core) = signed_in();
    runtime.block_on(Mock::given(method("POST")).and(path("/api/v1/organizations/o1/members")).respond_with(refused("invite-required")).mount(&server));
    runtime.block_on(Mock::given(method("POST")).and(path("/api/v1/organizations/o1/invitations")).respond_with(ok(json!({}))).up_to_n_times(1).mount(&server));
    runtime.block_on(Mock::given(method("POST")).and(path("/api/v1/organizations/o1/invitations")).respond_with(refused("forbidden")).mount(&server));

    assert_eq!(block_on(core.add_org_member("u5".into(), "member".into())), Ok(cac_core::AddOutcome::Invited));
    assert!(block_on(core.add_org_member("u5".into(), "member".into())).is_err());
}

/// Catches: a button that does not say what it is about to do.
#[test]
fn the_role_button_says_what_will_happen() {
    assert_eq!(cac_mobile::role_change_label("Bob Lane".into(), "admin".into(), Locale::Es), "Hacer administrador a Bob Lane");
}

/// Catches: forms offered over an organization that could not be read.
#[test]
fn an_organization_that_could_not_be_read_says_so() {
    let (runtime, server, core) = signed_in();
    runtime.block_on(Mock::given(method("GET")).and(path("/api/v1/organizations/o1/members")).respond_with(ResponseTemplate::new(500)).mount(&server));

    let view = block_on(core.org_view("".into(), Locale::En));
    assert!(!view.loaded && view.problem.is_some());
}

/// Catches: the reason the last admin stays replaced by a generic failure.
#[test]
fn the_server_reason_for_keeping_someone_is_told() {
    let (runtime, server, core) = signed_in();
    let last = ResponseTemplate::new(409).set_body_json(json!({ "success": false, "error": "cannot remove the last admin of an organization", "message": "Cannot remove last admin" }));
    runtime.block_on(Mock::given(method("DELETE")).and(path("/api/v1/organizations/o1/members/u9")).respond_with(last).mount(&server));

    let error = block_on(core.remove_org_member("u9".into())).unwrap_err();
    assert_eq!(cac_mobile::member_change_phrase(Locale::En, error, "org:errRemove".into()), "Cannot remove last admin");
}

/// Catches: an answered invitation still on offer while the list is re-read.
#[test]
fn what_was_just_done_is_not_offered_again() {
    let (runtime, server, core) = signed_in();
    let received = json!([{ "id": "i2", "role": "viewer", "orgName": "Harbor" }, { "id": "i3", "role": "member", "orgName": "North" }]);
    runtime.block_on(Mock::given(method("GET")).and(path("/api/v1/invitations/")).respond_with(ok(received)).mount(&server));

    let view = cac_mobile::org_view_without(block_on(core.org_view("".into(), Locale::En)), "i2".into());
    assert_eq!(view.received.iter().map(|one| one.id.as_str()).collect::<Vec<_>>(), ["i3"]);
}
