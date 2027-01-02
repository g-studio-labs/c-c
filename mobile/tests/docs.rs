//! La documentación como la usa un teléfono, contra un servidor de mentira.

mod support;

use cac_core::{Gate, Locale};
use cac_mobile::DocPointMark;
use pollster::block_on;
use serde_json::json;
use support::{ok, signed_in, WHEN};
use wiremock::matchers::{body_partial_json, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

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

/// Catches: the cover answering with points, points out of order, a status line
/// shown as something said, an outside answer not marked, and a refused mark
/// that says nothing.
#[test]
fn the_points_of_the_open_page_are_read_answered_and_marked() {
    let (runtime, server, core) = signed_in();
    let message = |seq: i64, kind: &str, external: bool, body: &str| {
        json!({ "id": format!("m{seq}"), "seq": seq, "kind": kind, "author": { "name": "Pat", "external": external }, "body": body, "status": "applied", "createdAt": WHEN })
    };
    let point = |id: &str, status: &str, pending: bool, messages: serde_json::Value| {
        json!({ "id": id, "kind": "aprobar", "text": format!("Point {id}"), "status": status, "pending": pending, "appliedSha": if status == "applied" { "abc" } else { "" }, "consensus": { "state": "none" }, "messages": messages })
    };
    let read = json!({
        "points": [point("done", "applied", false, json!([message(1, "status", false, "Kept in the line of the mark.")])), point("new", "open", true, json!([message(2, "message", true, "Yes, Friday.")]))],
        "general": [], "cursor": 2,
    });
    let base = "/api/v1/docs/space/s1/pages/p1/points";
    runtime.block_on(Mock::given(method("GET")).and(path(base)).respond_with(ok(read)).mount(&server));
    runtime.block_on(Mock::given(method("PATCH")).and(path(format!("{base}/new"))).and(body_partial_json(json!({ "status": "applied", "sha": "f00" }))).respond_with(ResponseTemplate::new(403).set_body_json(json!({ "success": false, "error": "forbidden", "message": "no" }))).mount(&server));

    block_on(core.open_doc("s1".into()));
    assert!(block_on(core.doc_points(Locale::En)).is_none());
    block_on(core.open_doc_page("s1".into(), "p1".into()));

    let view = block_on(core.doc_points(Locale::En)).unwrap();
    assert_eq!(view.points.iter().map(|one| (one.id.as_str(), one.state.as_str(), one.open)).collect::<Vec<_>>(), [("new", "answered", true), ("done", "applied", false)]);
    assert_eq!(view.unapplied.as_deref(), Some("1 not applied"));
    assert_eq!(view.points[0].messages[0].lines, ["Yes, Friday."]);
    assert_eq!(view.points[0].messages[0].notes, ["unverified"]);
    assert_eq!(view.points[1].details, ["Commit: abc"]);
    assert!(view.points[1].messages[0].status_line.is_some() && view.points[1].messages[0].lines.is_empty());
    assert!(block_on(core.mark_doc_point("new".into(), DocPointMark::Applied { sha: " f00 ".into() }, Locale::En)).is_some());
    assert!(block_on(core.reply_doc_point("new".into(), "  ".into(), Locale::En)).is_some());

    let marked = point("done", "open", false, json!([]));
    runtime.block_on(Mock::given(method("PATCH")).and(path(format!("{base}/done"))).respond_with(ok(marked)).mount(&server));
    assert_eq!(block_on(core.mark_doc_point("done".into(), DocPointMark::Reopened, Locale::En)), None);
}

/// Catches: a file attached to an answer that the phone does not show, or that
/// is asked for under another message.
#[test]
fn a_file_attached_to_a_point_can_be_fetched() {
    let (runtime, server, core) = signed_in();
    let file = json!({ "fileName": "plan.pdf", "contentType": "application/pdf", "bytes": 3 });
    let message = json!({ "id": "m1", "seq": 1, "kind": "message", "author": { "name": "Pat", "external": true }, "body": "See it.", "attachments": [file], "createdAt": WHEN });
    let read = json!({ "points": [{ "id": "p", "kind": "dato", "text": "Point", "status": "open", "consensus": { "state": "none" }, "messages": [message] }], "general": [], "cursor": 1 });
    runtime.block_on(Mock::given(method("GET")).and(path("/api/v1/docs/space/s1/pages/p1/points")).respond_with(ok(read)).mount(&server));
    runtime.block_on(Mock::given(method("GET")).and(path("/api/v1/doc-point-messages/m1/attachments/0")).respond_with(ResponseTemplate::new(200).set_body_bytes(b"pdf".to_vec())).mount(&server));
    block_on(core.open_doc_page("s1".into(), "p1".into()));

    let view = block_on(core.doc_points(Locale::En)).unwrap();
    let shown = &view.points[0].messages[0];
    assert_eq!(shown.files.iter().map(|one| one.label.as_str()).collect::<Vec<_>>(), ["Open plan.pdf"]);
    assert_eq!(block_on(core.doc_point_file(shown.id.clone(), 0)).unwrap(), b"pdf");
}
