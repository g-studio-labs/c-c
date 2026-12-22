//! The bell as a phone uses it, against a fake server.

mod support;

use cac_core::{InboxTab, Locale};
use cac_mobile::InboxDestination;
use pollster::block_on;
use serde_json::{json, Value};
use support::{ok, signed_in};
use wiremock::matchers::{method, path};
use wiremock::Mock;

fn notice(id: &str, kind: &str, link: &str) -> Value {
    json!({ "id": id, "orgId": "o1", "kind": kind, "title": format!("title {id}"), "body": "", "link": link, "createdAt": "2026-06-09T12:00:00Z" })
}

#[test]
fn the_bell_counts_lists_and_takes_to_what_each_notice_is_about() {
    let (runtime, server, core) = signed_in();
    let feed = json!({ "unread": 2, "groups": [], "items": [
        notice("n1", "task:assigned", "/tasks?task=11111111-1111-4111-8111-111111111111"),
        notice("n2", "backup:failed", "/servers/x"),
    ] });
    runtime.block_on(Mock::given(method("GET")).and(path("/api/v1/notifications/")).respond_with(ok(feed)).with_priority(1).mount(&server));
    runtime.block_on(Mock::given(method("POST")).and(path("/api/v1/notifications/read")).respond_with(ok(json!(null))).mount(&server));

    block_on(core.load_inbox());
    let view = core.inbox_view(Locale::En, InboxTab::All, vec![]);
    assert_eq!((view.unread, view.panel.unread.len()), (Some(2), 2));
    assert_eq!(core.inbox_view(Locale::En, InboxTab::Tasks, vec![]).panel.unread.len(), 1);

    block_on(core.mark_notices_read(vec!["n1".into()])).unwrap();
    assert_eq!(core.inbox_view(Locale::En, InboxTab::All, vec![]).unread, Some(1));

    let task = block_on(core.open_notice("/tasks?task=11111111-1111-4111-8111-111111111111".into(), "o1".into()));
    assert_eq!(task, InboxDestination::Task { task_id: "11111111-1111-4111-8111-111111111111".into() });
    assert_eq!(block_on(core.open_notice("/servers/x".into(), "o1".into())), InboxDestination::Nowhere);

    // A post does open in the core, but the phone has no screen for the wall yet.
    runtime.block_on(Mock::given(method("GET")).and(path("/api/v1/posts")).respond_with(ok(json!({ "posts": [] }))).mount(&server));
    runtime.block_on(Mock::given(method("GET")).and(path("/api/v1/posts/p1")).respond_with(ok(json!({ "id": "p1" }))).mount(&server));
    assert_eq!(block_on(core.open_notice("/feedback?post=p1".into(), "o1".into())), InboxDestination::Nowhere);
}
