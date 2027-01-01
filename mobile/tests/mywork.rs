//! «Hoy» and «All my work» as a phone uses them, against a fake server.

mod support;

use cac_core::{Locale, TaskFilter, TodayOpened, TodayPhase, TodayTarget};
use pollster::block_on;
use serde_json::{json, Value};
use support::{ok, signed_in};
use wiremock::matchers::{method, path};
use wiremock::Mock;

fn task(id: &str, seq: i64, space: &str, more: Value) -> Value {
    let mut task = json!({
        "id": id, "seq": seq, "title": format!("Task {id}"), "priority": "none", "status": "pending",
        "statusName": "Open", "statusKind": "open", "listId": "l1", "listName": "Backlog",
        "spaceId": space, "spaceName": space, "updatedAt": "2026-12-01T00:00:00Z",
    });
    task.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    task
}

/// Breaks it catches: the facade not passing the brief, the total, the filters
/// off the default, or the unfolded space to the core.
#[test]
fn today_and_the_list_come_from_the_core() {
    let (runtime, server, core) = signed_in();
    let tasks = json!([
        task("p", 1, "s1", json!({ "subtasksDone": 1, "subtasksTotal": 2 })),
        task("c", 2, "s1", json!({ "parentSeq": 1, "parentTitle": "Task p" })),
        task("o", 1, "s2", json!({})),
    ]);
    let line = json!({ "orgId": "o1", "title": "Answer", "taskId": "p", "ref": "d-1" });
    let brief = json!({
        "id": "b1", "day": "2026-12-14", "builtAt": "2026-12-14T14:00:00Z",
        "counts": { "due": 0, "staleHandoff": 0, "awaitingMe": 3, "blocked": 0, "basecampMine": 0, "basecampTeam": 0, "ciRed": 0, "reviews": 0 },
        "sections": { "awaitingMe": [line] },
    });
    for (route, body) in [("/api/v1/tasks/", tasks), ("/api/v1/me/brief", brief)] {
        runtime.block_on(Mock::given(method("GET")).and(path(route)).respond_with(ok(body)).with_priority(1).mount(&server));
    }
    block_on(core.reload_my_work());
    assert_eq!(core.today_screen(Locale::En, "2026-12-14".into()).view.phase, TodayPhase::Loading);
    block_on(core.load_today());

    let screen = core.today_screen(Locale::En, "2026-12-14".into());
    assert_eq!((screen.view.phase, screen.total, screen.filters), (TodayPhase::Ready, 3, 0));
    let block = &screen.view.blocks[0];
    assert_eq!((block.count, block.rows[0].label.as_str()), (3, "d-1 · Answer"));
    assert_eq!(block.rows[0].target, TodayTarget::Task { task_id: "p".into(), org_id: "o1".into() });
    assert_eq!(block_on(core.open_today(TodayTarget::External { url: "https://x.test".into() })), TodayOpened::Outside { url: "https://x.test".into() });

    let list = |filter: &TaskFilter| core.work_list(filter.clone(), Locale::En, false, "2026-12-14".into());
    let folded = list(&TaskFilter::default());
    assert_eq!((folded.shown, folded.total, folded.sections.len()), (3, 3, 2));
    assert!(folded.sections.iter().all(|section| !section.open));
    assert_eq!(folded.sections[0].rows[0].progress.as_deref(), Some("1 of 2"));
    assert!(folded.sections[0].rows[1].nested);
    let open = || list(&TaskFilter::default()).sections.iter().map(|section| section.open).collect::<Vec<_>>();
    core.toggle_work_space("s2".into());
    assert_eq!(open(), [false, true]);
    core.toggle_work_space("s1".into());
    assert_eq!(open(), [true, true]);
    core.fold_work_space("s1".into());
    let folded = || list(&TaskFilter::default()).sections.iter().map(|section| section.folded).collect::<Vec<_>>();
    assert_eq!(folded(), [true, false]);
    core.fold_work_space("s1".into());
    assert_eq!(folded(), [false, false]);

    let picked = list(&TaskFilter { priority: "high".into(), ..TaskFilter::default() });
    assert_eq!((picked.shown, picked.total, picked.filters), (0, 3, 1));
}

/// Breaks it catches: the screen of «Requests» forgetting, as it opens, which
/// request a line of «Hoy» came for.
#[test]
fn showing_the_requests_keeps_the_one_asked_for() {
    let (_runtime, _server, core) = signed_in();
    block_on(core.open_today(TodayTarget::Request { code: "req-2".into() }));
    assert!(core.show_requests());
    assert_eq!(core.requests_view(Locale::En).state.highlight.as_deref(), Some("req-2"));
}
