//! Which tasks meet each section of a page or a home tab
//! (command-and-control-766).

use crate::docs::{kind_segment, Docs};
use crate::mywork::BoardStatus;
use crate::task::{CoverageTask, DocCoverage, LinkRelation};
use crate::texts::{text, text_count, Locale};
use crate::ApiError;

#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct CoverageRow {
    pub task_id: String,
    pub reference: Option<String>,
    pub title: String,
    pub status: Option<BoardStatus>,
    pub status_name: String,
    /// «cambió desde que se enlazó».
    pub changed: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct CoverageBlock {
    /// Empty for the whole page.
    pub id: String,
    pub heading: String,
    pub level: i64,
    pub rows: Vec<CoverageRow>,
    /// «Ninguna tarea», on a section nobody meets.
    pub empty: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct CoverageSheet {
    /// How many sections have no task, or that all have one.
    pub summary: String,
    pub blocks: Vec<CoverageBlock>,
}

/// Only what *satisfies* counts: a plan or a result does not meet anything.
pub fn coverage_sheet(coverage: &DocCoverage, locale: Locale) -> CoverageSheet {
    let rows = |tasks: &[CoverageTask]| -> Vec<CoverageRow> {
        tasks
            .iter()
            .filter(|task| task.rel == LinkRelation::Requirement.wire())
            .map(|task| {
                let status = BoardStatus::of(&task.status);
                CoverageRow {
                    task_id: task.task_id.clone(),
                    reference: task.reference.clone().filter(|reference| !reference.is_empty()),
                    title: task.title.clone(),
                    status,
                    status_name: status.map(|status| text(locale, &format!("work:status.{}", status.key()))).unwrap_or_default(),
                    changed: task.changed.then(|| text(locale, "work:docs.coverage.changed")),
                }
            })
            .collect()
    };
    let whole = rows(&coverage.tasks);
    let mut blocks = Vec::new();
    if !whole.is_empty() {
        blocks.push(CoverageBlock {
            id: String::new(),
            heading: text(locale, "work:docs.coverage.wholePage"),
            level: 1,
            rows: whole,
            empty: None,
        });
    }
    let mut uncovered = 0;
    for section in &coverage.sections {
        let rows = rows(&section.tasks);
        if rows.is_empty() {
            uncovered += 1;
        }
        blocks.push(CoverageBlock {
            id: section.section_id.clone(),
            heading: section.heading.clone(),
            level: section.level,
            empty: rows.is_empty().then(|| text(locale, "work:docs.coverage.none")),
            rows,
        });
    }
    let summary = if coverage.sections.is_empty() {
        text(locale, "work:docs.coverage.noSections")
    } else if uncovered == 0 {
        text(locale, "work:docs.coverage.allCovered")
    } else {
        text_count(locale, "work:docs.coverage.uncovered", uncovered)
    };
    CoverageSheet { summary, blocks }
}

impl Docs {
    /// The coverage of what is being read: the open page, or else the tab.
    pub async fn coverage(&self) -> Result<DocCoverage, ApiError> {
        let state = self.state();
        let Some(target) = state.target else { return Ok(DocCoverage::default()) };
        let base = format!("/api/v1/docs/{}/{}", kind_segment(target.kind), target.id);
        let path = match state.page_id {
            Some(page) => format!("{base}/pages/{page}/coverage"),
            None => format!("{base}/tabs/{}/coverage", state.tab),
        };
        self.core.get(&path).await
    }
}
