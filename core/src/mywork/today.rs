//! «Hoy»: the morning brief on top of «Mi trabajo» (command-and-control-601).
//!
//! The server builds the brief; this only reads it, decides which sections
//! show and in what order, and where each line leads. Mirrors
//! `domain.BriefView`, held by `tests/contract.rs`.

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

use crate::mywork::list::{day_and_month, due_label};
use crate::texts::{text, text_with, Locale};

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[serde(rename_all = "camelCase")]
pub struct BriefLine {
    pub org_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub r#ref: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub class: Option<i16>,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub who: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub due: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub overdue: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[serde(rename_all = "camelCase")]
pub struct BriefSections {
    #[serde(default, deserialize_with = "null_is_empty")]
    pub due: Vec<BriefLine>,
    #[serde(default, deserialize_with = "null_is_empty")]
    pub stale_handoff: Vec<BriefLine>,
    #[serde(default, deserialize_with = "null_is_empty")]
    pub awaiting_me: Vec<BriefLine>,
    #[serde(default, deserialize_with = "null_is_empty")]
    pub blocked: Vec<BriefLine>,
    #[serde(default, deserialize_with = "null_is_empty")]
    pub basecamp_mine: Vec<BriefLine>,
    #[serde(default, deserialize_with = "null_is_empty")]
    pub basecamp_team: Vec<BriefLine>,
    #[serde(default, deserialize_with = "null_is_empty", rename = "ciRed")]
    pub ci_red: Vec<BriefLine>,
    #[serde(default, deserialize_with = "null_is_empty")]
    pub reviews: Vec<BriefLine>,
}

// Go writes an empty slice as `null`.
fn null_is_empty<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<BriefLine>, D::Error> {
    Ok(Option::<Vec<BriefLine>>::deserialize(d)?.unwrap_or_default())
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[serde(rename_all = "camelCase")]
pub struct BriefCounts {
    pub due: i64,
    pub stale_handoff: i64,
    pub awaiting_me: i64,
    pub blocked: i64,
    pub basecamp_mine: i64,
    pub basecamp_team: i64,
    #[serde(rename = "ciRed")]
    pub ci_red: i64,
    pub reviews: i64,
}

/// What `GET /api/v1/me/brief` answers.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[serde(rename_all = "camelCase")]
pub struct Brief {
    pub id: String,
    pub day: String,
    pub built_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seen_at: Option<String>,
    pub counts: BriefCounts,
    pub sections: BriefSections,
}

/// Where a line leads when clicked.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Enum))]
pub enum TodayTarget {
    /// «Por atender», on that request: linked, never copied here.
    Request { code: String },
    Task { task_id: String, org_id: String },
    /// Outside cac: a Basecamp thread, a pull request, a CI run.
    External { url: String },
    Nowhere,
}

/// What following a line of «Hoy» came to.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Enum))]
pub enum TodayOpened {
    /// Opened inside the app, or nothing to open.
    Here,
    /// Open this address outside the app.
    Outside { url: String },
    /// It could not open; say why (`today_refusal_phrase`).
    Refused { code: String },
}

/// A line's task lives in an organization this person no longer has.
pub const TODAY_ORG_GONE: &str = "org-gone";
/// Documentation is half written; leaving it is asked first.
pub const TODAY_DOC_UNSAVED: &str = "doc-unsaved";

/// Why a line of «Hoy» did not open, for whoever clicked it.
pub fn today_refusal_phrase(locale: Locale, code: &str) -> String {
    match code {
        TODAY_DOC_UNSAVED => text(locale, "work:brief.refused.docUnsaved"),
        _ => text(locale, "work:brief.refused.orgGone"),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct TodaySection {
    /// Stable id and the catalog key's last part (`work:today.<key>`).
    pub key: String,
    /// The real total: the server sends at most seven lines.
    pub count: i64,
    pub lines: Vec<BriefLine>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Opens {
    Task,
    Outside,
}

/// The order they are read in: what waits on me before what I wait on.
const ORDER: [(&str, Opens); 8] = [
    ("awaitingMe", Opens::Task),
    ("due", Opens::Task),
    ("blocked", Opens::Task),
    ("basecampMine", Opens::Outside),
    ("ciRed", Opens::Outside),
    ("reviews", Opens::Outside),
    ("staleHandoff", Opens::Task),
    ("basecampTeam", Opens::Outside),
];

fn section<'a>(brief: &'a Brief, key: &str) -> (i64, &'a [BriefLine]) {
    let (c, s) = (&brief.counts, &brief.sections);
    match key {
        "awaitingMe" => (c.awaiting_me, &s.awaiting_me),
        "due" => (c.due, &s.due),
        "blocked" => (c.blocked, &s.blocked),
        "basecampMine" => (c.basecamp_mine, &s.basecamp_mine),
        "ciRed" => (c.ci_red, &s.ci_red),
        "reviews" => (c.reviews, &s.reviews),
        "staleHandoff" => (c.stale_handoff, &s.stale_handoff),
        "basecampTeam" => (c.basecamp_team, &s.basecamp_team),
        _ => (0, &[]),
    }
}

/// The sections to paint, in a fixed order, leaving out the empty ones.
pub fn today_sections(brief: &Brief) -> Vec<TodaySection> {
    ORDER
        .iter()
        .filter_map(|(key, _)| {
            let (count, lines) = section(brief, key);
            let count = count.max(lines.len() as i64);
            (count > 0).then(|| TodaySection { key: key.to_string(), count, lines: lines.to_vec() })
        })
        .collect()
}

fn present(value: &Option<String>) -> Option<&str> {
    value.as_deref().filter(|v| !v.is_empty())
}

/// Where a line of `section` leads. A request always opens in «Por atender»;
/// a Basecamp thread, a PR or a run opens outside, falling back to its task.
pub fn today_target(section: &str, line: &BriefLine) -> TodayTarget {
    if let Some(code) = present(&line.code) {
        return TodayTarget::Request { code: code.to_string() };
    }
    let opens = ORDER.iter().find(|(key, _)| *key == section).map(|(_, opens)| *opens).unwrap_or(Opens::Task);
    let task = present(&line.task_id).map(|id| TodayTarget::Task { task_id: id.to_string(), org_id: line.org_id.clone() });
    let outside = present(&line.link)
        .filter(|url| url.starts_with("https://") || url.starts_with("http://"))
        .map(|url| TodayTarget::External { url: url.to_string() });
    let found = match opens {
        Opens::Outside => outside.or(task),
        Opens::Task => task.or(outside),
    };
    found.unwrap_or(TodayTarget::Nowhere)
}

/// What a phone says instead of the sections when there are none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Enum))]
pub enum TodayPhase {
    Loading,
    /// It could not be asked and there is nothing from before.
    Failed,
    /// The server has built none yet.
    NoBrief,
    /// There is a brief and nothing in it.
    Empty,
    Ready,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct TodayRow {
    /// «cc-7 · Title», as on the desktop.
    pub label: String,
    /// Who and when, if the line says.
    pub note: Option<String>,
    pub overdue: bool,
    pub target: TodayTarget,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct TodayBlock {
    pub key: String,
    pub title: String,
    pub count: i64,
    pub rows: Vec<TodayRow>,
    /// «4 more», when the server sent fewer lines than there are.
    pub more: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct TodayView {
    pub phase: TodayPhase,
    /// The day the brief is of: it is built once, and may be yesterday's.
    pub day: Option<String>,
    /// The last ask failed: what is shown is from before.
    pub stale: bool,
    pub blocks: Vec<TodayBlock>,
}

fn today_row(section: &str, line: &BriefLine, locale: Locale, today: NaiveDate) -> TodayRow {
    let label = match present(&line.r#ref).or(present(&line.code)) {
        Some(tag) => format!("{tag} · {}", line.title),
        None => line.title.clone(),
    };
    let due = present(&line.due).map(|day| due_label(locale, Some(&format!("{day}T00:00:00Z")), today).map_or_else(|| day.to_string(), |due| due.text));
    let note = [present(&line.who).map(str::to_string), due].into_iter().flatten().collect::<Vec<_>>().join(" · ");
    TodayRow { label, note: (!note.is_empty()).then_some(note), overdue: line.overdue, target: today_target(section, line) }
}

/// «Hoy» worded for a screen that only paints. `answered` is how the last ask
/// ended; `today` is the day of whoever reads.
pub fn today_view(brief: Option<&Brief>, answered: Option<bool>, locale: Locale, today: NaiveDate) -> TodayView {
    let blocks: Vec<TodayBlock> = brief
        .map(today_sections)
        .unwrap_or_default()
        .into_iter()
        .map(|section| {
            let more = section.count - section.lines.len() as i64;
            TodayBlock {
                title: text(locale, &format!("work:brief.sections.{}", section.key)),
                count: section.count,
                rows: section.lines.iter().map(|line| today_row(&section.key, line, locale, today)).collect(),
                more: (more > 0).then(|| text_with(locale, "work:brief.more", &[("count", &more.to_string())])),
                key: section.key,
            }
        })
        .collect();
    let phase = match (brief, answered) {
        (Some(_), _) if !blocks.is_empty() => TodayPhase::Ready,
        (Some(_), _) => TodayPhase::Empty,
        (None, None) => TodayPhase::Loading,
        (None, Some(false)) => TodayPhase::Failed,
        (None, Some(true)) => TodayPhase::NoBrief,
    };
    let day = brief.map(|brief| NaiveDate::parse_from_str(&brief.day, "%Y-%m-%d").map_or_else(|_| brief.day.clone(), |day| day_and_month(locale, day)));
    TodayView { phase, day, stale: brief.is_some() && answered == Some(false), blocks }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(title: &str) -> BriefLine {
        BriefLine { org_id: "o1".into(), title: title.into(), ..BriefLine::default() }
    }

    /// Empty sections are not painted and the order never follows the
    /// server's field order. Breaks it catches: painting a header with
    /// nothing under it, reordering, or showing the seven lines as the count.
    #[test]
    fn empty_sections_are_left_out_and_the_order_is_fixed() {
        let mut brief = Brief::default();
        brief.sections.basecamp_team = vec![line("t")];
        brief.counts.basecamp_team = 1;
        brief.sections.due = vec![line("d")];
        brief.counts.due = 12;
        brief.sections.awaiting_me = vec![line("a")];
        brief.counts.awaiting_me = 1;
        let keys: Vec<(String, i64)> = today_sections(&brief).into_iter().map(|s| (s.key, s.count)).collect();
        assert_eq!(keys, [("awaitingMe".to_string(), 1), ("due".to_string(), 12), ("basecampTeam".to_string(), 1)]);
        assert!(today_sections(&Brief::default()).is_empty());
    }

    /// Breaks it catches: a request line opening its task instead of «Por
    /// atender», a Basecamp line opening the task before the thread, a task
    /// line leaving cac, or a non-web link handed to the browser.
    #[test]
    fn each_line_leads_where_it_belongs() {
        let request = BriefLine { code: Some("Q-7".into()), task_id: Some("t1".into()), ..line("q") };
        assert_eq!(today_target("blocked", &request), TodayTarget::Request { code: "Q-7".into() });

        let thread = BriefLine { task_id: Some("t1".into()), link: Some("https://3.basecamp.com/x".into()), ..line("h") };
        assert_eq!(today_target("basecampMine", &thread), TodayTarget::External { url: "https://3.basecamp.com/x".into() });
        assert_eq!(today_target("due", &thread), TodayTarget::Task { task_id: "t1".into(), org_id: "o1".into() });

        let odd = BriefLine { task_id: Some("t2".into()), link: Some("javascript:alert(1)".into()), ..line("x") };
        assert_eq!(today_target("ciRed", &odd), TodayTarget::Task { task_id: "t2".into(), org_id: "o1".into() });
        assert_eq!(today_target("ciRed", &line("none")), TodayTarget::Nowhere);
    }

    /// Breaks it catches: saying «nothing for today» while it loads or after a
    /// failure, hiding the brief from before because the last ask failed, or
    /// not saying that it did.
    #[test]
    fn the_view_tells_apart_loading_failed_none_and_empty() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 14).unwrap();
        let view = |brief: Option<&Brief>, answered| {
            let view = today_view(brief, answered, Locale::Es, today);
            (view.phase, view.stale)
        };
        assert_eq!(view(None, None), (TodayPhase::Loading, false));
        assert_eq!(view(None, Some(false)), (TodayPhase::Failed, false));
        assert_eq!(view(None, Some(true)), (TodayPhase::NoBrief, false));
        let mut brief = Brief { day: "2026-12-13".into(), ..Brief::default() };
        assert_eq!(view(Some(&brief), Some(true)), (TodayPhase::Empty, false));
        brief.sections.due = vec![line("d")];
        assert_eq!(view(Some(&brief), Some(true)), (TodayPhase::Ready, false));
        assert_eq!(view(Some(&brief), Some(false)), (TodayPhase::Ready, true));
    }

    /// Breaks it catches: a title or a «more» not from the catalog, a count
    /// that is the lines sent, a date left as `2026-12-14`, a line that loses
    /// its ref, its person or its destination.
    #[test]
    fn the_view_words_each_line_as_the_desktop_does() {
        let mut brief = Brief { day: "2026-12-13".into(), ..Brief::default() };
        brief.sections.due = vec![BriefLine {
            r#ref: Some("cc-7".into()),
            who: Some("Bea".into()),
            due: Some("2026-12-14".into()),
            overdue: true,
            task_id: Some("t1".into()),
            ..line("Renew")
        }];
        brief.counts.due = 5;
        let view = today_view(Some(&brief), Some(true), Locale::Es, NaiveDate::from_ymd_opt(2026, 12, 14).unwrap());
        assert_eq!(view.day.as_deref(), Some("13 dic"));
        let block = &view.blocks[0];
        assert_eq!((block.title.as_str(), block.count, block.more.as_deref()), ("Vence hoy o ya venció", 5, Some("y 4 más")));
        assert_eq!(
            block.rows[0],
            TodayRow {
                label: "cc-7 · Renew".into(),
                note: Some("Bea · hoy".into()),
                overdue: true,
                target: TodayTarget::Task { task_id: "t1".into(), org_id: "o1".into() },
            }
        );
    }

    /// Go writes an empty section as `null`; that is an empty one, not a
    /// brief that cannot be read.
    #[test]
    fn a_null_section_is_an_empty_one() {
        let brief: Brief = serde_json::from_str(
            r#"{"id":"b","day":"2026-12-14","builtAt":"2026-12-14T14:00:00Z","counts":{"due":0,"staleHandoff":0,"awaitingMe":0,"blocked":0,"basecampMine":0,"basecampTeam":0,"ciRed":0,"reviews":0},
               "sections":{"due":null,"staleHandoff":null,"awaitingMe":null,"blocked":null,"basecampMine":null,"basecampTeam":null,"ciRed":null,"reviews":null}}"#,
        )
        .unwrap();
        assert!(brief.sections.due.is_empty());
    }
}
