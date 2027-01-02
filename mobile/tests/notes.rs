//! Las notas como las usa un teléfono, contra un servidor de mentira.

mod support;

use cac_core::{Gate, Locale};
use pollster::block_on;
use serde_json::json;
use support::{ok, signed_in, WHEN};
use wiremock::matchers::{body_partial_json, method, path};
use wiremock::Mock;

fn notes(runtime: &tokio::runtime::Runtime, server: &wiremock::MockServer) {
    let tree = json!([
        { "id": "n1", "position": 0, "title": "Plans", "hasBody": true },
        { "id": "n2", "parentId": "n1", "position": 0, "title": "", "hasBody": false },
    ]);
    let detail = json!({ "note": { "id": "n1", "title": "Plans", "body": "Buy paper.", "bodyHash": "h1", "updatedAt": WHEN }, "backlinks": null, "attachments": null });
    let saved = json!({ "note": { "id": "n1", "title": "Plans", "body": "Buy paper.", "bodyHash": "h1", "updatedAt": WHEN }, "conflict": { "id": "n9", "title": "Plans (conflict)", "position": 1 } });
    for (route, body) in [("/api/v1/notes/", tree), ("/api/v1/notes/n1", detail)] {
        runtime.block_on(Mock::given(method("GET")).and(path(route)).respond_with(ok(body)).mount(server));
    }
    // Sólo contesta al guardado que dice de qué versión salió.
    runtime.block_on(Mock::given(method("PATCH")).and(path("/api/v1/notes/n1")).and(body_partial_json(json!({ "baseHash": "h1" }))).respond_with(ok(saved)).mount(server));
}

/// Catches: rows without a name for an untitled note, a note read without its
/// visit, and the pages hanging from it left out.
#[test]
fn a_note_is_read_with_what_hangs_from_it() {
    let (runtime, server, core) = signed_in();
    notes(&runtime, &server);
    block_on(core.open_notes());
    block_on(core.open_note("n1".into()));

    let view = core.notes_view(Locale::En);
    assert_eq!(view.visit, core.workspace().visit);
    assert_eq!(view.rows.iter().map(|row| row.title.as_str()).collect::<Vec<_>>(), ["Plans", "Untitled"]);
    assert_eq!((view.title.as_str(), view.body.as_deref()), ("Plans", Some("Buy paper.")));
    assert_eq!(view.children.iter().map(|one| one.id.as_str()).collect::<Vec<_>>(), ["n2"]);
    assert!(view.editable);

    // Este servidor no tiene el detalle de la segunda.
    block_on(core.open_note("n2".into()));
    let missing = core.notes_view(Locale::En);
    assert_eq!((missing.title.as_str(), missing.body), ("Untitled", None));
}

/// Catches: a stale box writing into the next draft, and leaving with unsaved
/// text without a question.
#[test]
fn a_draft_is_kept_until_it_is_answered() {
    let (runtime, server, core) = signed_in();
    notes(&runtime, &server);
    block_on(core.open_notes());
    block_on(core.open_note("n1".into()));
    core.start_note_edit();
    let old = core.notes_view(Locale::En).edit.unwrap().session;
    core.cancel_note_edit();
    core.start_note_edit();
    core.draft_note_body(old, "Stale.".into());
    core.draft_note_title(old, "Stale".into());
    let edit = core.notes_view(Locale::En).edit.unwrap();
    assert_eq!((edit.title.as_str(), edit.body.as_str()), ("Plans", "Buy paper."));

    core.draft_note_body(edit.session, "Buy ink.".into());
    core.close_note();
    let view = core.notes_view(Locale::En);
    assert!(view.question.is_some() && view.open_id.is_some());
}

/// Catches: a save another device beat that says nothing about where the text
/// went.
#[test]
fn a_conflict_says_where_the_text_was_kept() {
    let (runtime, server, core) = signed_in();
    notes(&runtime, &server);
    block_on(core.open_notes());
    block_on(core.open_note("n1".into()));
    core.start_note_edit();
    let session = core.notes_view(Locale::En).edit.unwrap().session;
    core.draft_note_body(session, "Mine.".into());
    block_on(core.save_note(Locale::En));

    let view = core.notes_view(Locale::En);
    assert!(view.conflict.unwrap().contains("Plans (conflict)"));
    assert_eq!(view.conflict_id.as_deref(), Some("n9"));
}

/// Catches: a trash that opens with nothing in it, and a purge done without
/// asking.
#[test]
fn what_was_deleted_is_listed_and_purged_only_after_asking() {
    let (runtime, server, core) = signed_in();
    notes(&runtime, &server);
    let gone = json!([{ "id": "n7", "title": "", "deletedAt": WHEN, "subpages": 0 }]);
    runtime.block_on(Mock::given(method("GET")).and(path("/api/v1/notes/trash")).respond_with(ok(gone)).mount(&server));
    runtime.block_on(Mock::given(method("DELETE")).and(path("/api/v1/notes/trash/n7")).respond_with(ok(json!({}))).expect(0).mount(&server));
    block_on(core.open_notes());
    block_on(core.open_note_trash());
    core.ask_purge_note("n7".into());

    let view = core.notes_view(Locale::En);
    assert!(view.trash_open && view.question.is_some());
    assert_eq!(view.trash.iter().map(|one| one.title.as_str()).collect::<Vec<_>>(), ["Untitled"]);
    assert!(!view.trash[0].deleted.is_empty());
}

/// Catches: the previous person's notes still readable after signing out.
#[test]
fn no_note_outlives_the_session() {
    let (runtime, server, core) = signed_in();
    notes(&runtime, &server);
    block_on(core.open_notes());
    block_on(core.open_note("n1".into()));
    let visit = core.notes_view(Locale::En).visit;

    block_on(core.logout());

    assert_eq!(core.gate(), Gate::SignIn);
    let view = core.notes_view(Locale::En);
    assert_ne!(view.visit, visit);
    assert!(view.rows.is_empty() && view.body.is_none() && view.open_id.is_none());
}
