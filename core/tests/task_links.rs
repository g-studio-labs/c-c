//! Typed links and page coverage, from the contract fixtures.

use cac_core::{coverage_sheet, task_sheet_with_access, DocCoverage, LinkRelation, DocLinkTarget, Locale, TaskDetail, TaskSheet};
use chrono::NaiveDate;

fn detail(edit: impl FnOnce(&mut serde_json::Value)) -> TaskDetail {
    let mut value: serde_json::Value = serde_json::from_str(include_str!("fixtures/task_detail.json")).unwrap();
    edit(&mut value);
    serde_json::from_value(value).unwrap()
}

fn sheet(detail: &TaskDetail, can_edit: bool) -> TaskSheet {
    let today = NaiveDate::from_ymd_opt(2026, 11, 14).unwrap();
    task_sheet_with_access(detail, &[], Locale::Es, today, None, can_edit)
}

#[test]
fn links_are_grouped_by_what_they_are_for_and_say_what_happened_to_them() {
    let links = sheet(&detail(|_| {}), true).links;

    let relations: Vec<LinkRelation> = links.groups.iter().map(|group| group.relation).collect();
    assert_eq!(relations, [LinkRelation::Requirement, LinkRelation::Plan]);
    assert_eq!(links.groups[0].label, "Requisito");

    let changed = &links.groups[0].links[0];
    assert_eq!(changed.changed.as_deref(), Some("La sección cambió desde que se enlazó"));
    assert_eq!(changed.retarget, Some(DocLinkTarget::Section { id: "sec1".into() }));
    assert!(changed.can_review && changed.can_remove);
    assert!(changed.url.contains("section=sec1"));
    assert_eq!(changed.reviewed, None, "a review is stale once the section changed again");

    let settled = sheet(&detail(|detail| detail["links"][0]["changed"] = false.into()), true).links;
    assert!(!settled.groups[0].links[0].can_review, "nothing changed, nothing to review");

    let gone = &links.groups[1].links[0];
    assert_eq!(gone.removed.as_deref(), Some("Esta sección ya no existe"));
    assert_eq!(gone.inherited.as_deref(), Some("Del entregable command-and-control-1"));
    assert_eq!((gone.url.as_str(), gone.retarget.as_ref()), ("", None));
    assert!(!gone.can_remove && !gone.can_review);
}

#[test]
fn whoever_only_reads_gets_no_control() {
    let links = sheet(&detail(|_| {}), false).links;
    for link in links.groups.iter().flat_map(|group| &group.links) {
        assert!(!link.can_remove && !link.can_review && link.retarget.is_none(), "{link:?}");
    }
    assert!(!links.can_edit);
}

#[test]
fn an_inherited_requirement_can_be_reviewed_but_not_changed() {
    let links = sheet(
        &detail(|value| {
            value["links"][0]["inherited"] = true.into();
        }),
        true,
    )
    .links;
    let link = &links.groups[0].links[0];
    assert!(link.can_review && !link.can_remove && link.retarget.is_none());
}

#[test]
fn a_typed_page_is_not_listed_again_as_mentioned() {
    let links = sheet(
        &detail(|value| {
            value["pages"] = serde_json::json!([
                { "pageId": "pg1", "title": "Typed", "ownerKind": "space", "ownerId": "sp1", "path": "", "url": "" },
                { "pageId": "pg9", "title": "Loose", "ownerKind": "space", "ownerId": "sp1", "path": "", "url": "" },
            ]);
        }),
        true,
    )
    .links;
    let mentioned: Vec<&str> = links.mentioned.iter().map(|page| page.page_id.as_str()).collect();
    assert_eq!(mentioned, ["pg9"]);
}

#[test]
fn only_a_deliverable_without_a_requirement_is_warned() {
    let warned = |edit: &dyn Fn(&mut serde_json::Value)| sheet(&detail(|value| edit(value)), true).links.missing_requirement.is_some();
    let top = |value: &mut serde_json::Value| value["task"]["parentId"] = "".into();

    assert!(!warned(&top), "it has one");
    assert!(warned(&|value| {
        top(value);
        value["links"] = serde_json::json!([]);
    }));
    assert!(warned(&|value| {
        top(value);
        value["links"][0]["removed"] = true.into();
    }), "a removed requirement is none");
    assert!(!warned(&|value| {
        value["task"]["parentId"] = "t0".into();
        value["links"] = serde_json::json!([]);
    }), "a subtask inherits, it is not warned");
}

#[test]
fn coverage_counts_only_what_satisfies() {
    let mut coverage: DocCoverage = serde_json::from_str(include_str!("fixtures/doc_coverage.json")).unwrap();
    let sheet = coverage_sheet(&coverage, Locale::Es);
    assert_eq!(sheet.summary, "1 sección sin ninguna tarea");
    let said: Vec<(&str, usize, Option<&str>)> =
        sheet.blocks.iter().map(|block| (block.heading.as_str(), block.rows.len(), block.empty.as_deref())).collect();
    assert_eq!(said, [("Toda la página", 1, None), ("Overtime", 1, None), ("Holidays", 0, Some("Ninguna tarea"))]);
    assert_eq!(sheet.blocks[1].rows[0].status_name, "En curso");
    assert!(sheet.blocks[1].rows[0].changed.is_some());

    coverage.sections[0].tasks[0].rel = "planned_in".into();
    assert_eq!(coverage_sheet(&coverage, Locale::Es).summary, "2 secciones sin ninguna tarea");
}
