//! «All my work» on a phone: folded by space, subtasks inside their task
//! (command-and-control-794).

use std::collections::{BTreeSet, HashMap};

use chrono::{NaiveDate, Utc};

use crate::dates::today_in;
use crate::mywork::list::{agenda_groups, work_groups, WorkGroup, WorkRow};
use crate::mywork::{MyWork, OpenTask, TaskFilter};
use crate::texts::{text_with, Locale};

#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct OutlineRow {
    pub row: WorkRow,
    /// «2 of 5»: its subtasks, all of them, whether or not they are in the list.
    pub progress: Option<String>,
    /// It sits under the task right above it that is not nested.
    pub nested: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "uniffi", derive(uniffi::Record))]
pub struct WorkSection {
    /// The space, or the date bucket.
    pub id: String,
    pub name: String,
    /// Tasks in it, subtasks included.
    pub count: i64,
    /// All of it is in view. If not, and not `folded`, only `first` is.
    pub open: bool,
    /// Only its name is in view.
    pub folded: bool,
    /// Whether a tap folds or unfolds it.
    pub foldable: bool,
    pub rows: Vec<OutlineRow>,
    /// Its first tasks, without their subtasks.
    pub first: Vec<OutlineRow>,
    /// Tasks left out of `first`: what «see more» counts.
    pub hidden: i64,
}

/// Tasks of each space in view before asking for more, so that one with many
/// does not push the others out of reach.
const FIRST_TASKS: usize = 3;

/// What a person left folded or unfolded, by space.
#[derive(Debug, Clone, Default)]
pub struct WorkFolds {
    /// Those showing all their tasks.
    pub open: BTreeSet<String>,
    pub folded: BTreeSet<String>,
}

fn progress(task: &OpenTask, locale: Locale) -> Option<String> {
    (task.subtasks_total > 0).then(|| {
        text_with(locale, "work:myWork.progress", &[("done", &task.subtasks_done.to_string()), ("total", &task.subtasks_total.to_string())])
    })
}

/// The task a subtask hangs from, when it came in the list. The server names it
/// by number and title only, so it takes both, in the same space and only once:
/// a client's task and one of ours can share a number.
fn parent_of<'a>(task: &OpenTask, tasks: &'a [OpenTask]) -> Option<&'a OpenTask> {
    let seq = task.parent_seq?;
    let title = task.parent_title.as_deref()?;
    let mut found = tasks
        .iter()
        .filter(|other| other.id != task.id && other.space_id == task.space_id && other.seq == seq && other.title == title);
    found.next().filter(|_| found.next().is_none())
}

fn outline(group: WorkGroup, tasks: &HashMap<&str, &OpenTask>, parents: &HashMap<&str, &str>, locale: Locale) -> Vec<OutlineRow> {
    let mut children: HashMap<&str, Vec<WorkRow>> = HashMap::new();
    let mut top: Vec<WorkRow> = Vec::new();
    for mut row in group.rows {
        match parents.get(row.id.as_str()) {
            Some(parent) => {
                // Where it sits already says whose it is.
                row.parent = None;
                children.entry(parent).or_default().push(row);
            }
            None => top.push(row),
        }
    }
    let line = |row: WorkRow, nested: bool| OutlineRow { progress: tasks.get(row.id.as_str()).and_then(|task| progress(task, locale)), row, nested };
    let mut rows = Vec::new();
    for row in top {
        let under = children.remove(row.id.as_str()).unwrap_or_default();
        rows.push(line(row, false));
        rows.extend(under.into_iter().map(|row| line(row, true)));
    }
    rows
}

/// Grouped by space in the tree's order, each with its first tasks. While
/// filtering, or with a single space, nothing is left out: a match hidden
/// inside a folded space would read as none.
pub fn work_outline(
    tasks: &[OpenTask],
    space_order: &[String],
    folds: &WorkFolds,
    filtering: bool,
    locale: Locale,
    today: NaiveDate,
) -> Vec<WorkSection> {
    let by_id: HashMap<&str, &OpenTask> = tasks.iter().map(|task| (task.id.as_str(), task)).collect();
    let found: HashMap<&str, &str> =
        tasks.iter().filter_map(|task| parent_of(task, tasks).map(|parent| (task.id.as_str(), parent.id.as_str()))).collect();
    // One level: under a task that is itself nested, a subtask stays by itself
    // and keeps saying whose it is.
    let parents: HashMap<&str, &str> = found.iter().filter(|(_, parent)| !found.contains_key(*parent)).map(|(a, b)| (*a, *b)).collect();
    let groups = work_groups(tasks, space_order, locale, today);
    let foldable = !filtering && groups.len() > 1;
    groups
        .into_iter()
        .map(|group| {
            let (id, name, count) = (group.space_id.clone(), group.name.clone(), group.rows.len() as i64);
            let rows = outline(group, &by_id, &parents, locale);
            let first: Vec<OutlineRow> = rows.iter().filter(|line| !line.nested).take(FIRST_TASKS).cloned().collect();
            WorkSection {
                open: !foldable || folds.open.contains(&id),
                folded: foldable && folds.folded.contains(&id),
                foldable,
                hidden: count - first.len() as i64,
                id,
                name,
                count,
                rows,
                first,
            }
        })
        .collect()
}

/// By date nothing folds and nothing nests: a subtask is due on its own day.
pub fn agenda_outline(tasks: &[OpenTask], locale: Locale, today: NaiveDate) -> Vec<WorkSection> {
    let by_id: HashMap<&str, &OpenTask> = tasks.iter().map(|task| (task.id.as_str(), task)).collect();
    agenda_groups(tasks, locale, today)
        .into_iter()
        .map(|group| WorkSection {
            id: group.space_id,
            name: group.name,
            count: group.rows.len() as i64,
            open: true,
            folded: false,
            foldable: false,
            first: Vec::new(),
            hidden: 0,
            rows: group
                .rows
                .into_iter()
                .map(|row| OutlineRow { progress: by_id.get(row.id.as_str()).and_then(|task| progress(task, locale)), row, nested: false })
                .collect(),
        })
        .collect()
}

impl MyWork {
    /// What «All my work» paints. `phone_day` dates the agenda; by space, «today»
    /// is the organization's, as in `groups`.
    pub fn outline(&self, filter: &TaskFilter, locale: Locale, by_date: bool, phone_day: NaiveDate) -> Vec<WorkSection> {
        let tasks = self.filtered(filter);
        if by_date {
            return agenda_outline(&tasks, locale, phone_day);
        }
        let orgs = self.core.orgs().state();
        let today = today_in(orgs.current_zone(), Utc::now(), &chrono::Local);
        let order: Vec<String> = self.core.tree().state().spaces.into_iter().map(|space| space.id).collect();
        let folds = orgs.current_org_id.as_deref().map(|org| self.core.work_folds(org)).unwrap_or_default();
        work_outline(&tasks, &order, &folds, filter.is_filtering(), locale, today)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task(seq: i64, space: &str, title: &str, more: serde_json::Value) -> OpenTask {
        let mut raw = serde_json::json!({
            "id": format!("{space}-{seq}-{title}"), "seq": seq, "title": title, "priority": "none",
            "status": "pending", "statusName": "Open", "statusKind": "open",
            "listId": "l", "listName": "L", "spaceId": space, "spaceName": space,
            "updatedAt": "2026-12-01T00:00:00Z",
        });
        raw.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        serde_json::from_value(raw).unwrap()
    }

    fn sub(seq: i64, space: &str, title: &str, parent: i64, parent_title: &str) -> OpenTask {
        task(seq, space, title, serde_json::json!({ "parentSeq": parent, "parentTitle": parent_title }))
    }

    fn day() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, 14).unwrap()
    }

    fn lines(section: &WorkSection) -> Vec<(&str, bool, Option<&str>, Option<&str>)> {
        section.rows.iter().map(|line| (line.row.title.as_str(), line.nested, line.progress.as_deref(), line.row.parent.as_deref())).collect()
    }

    /// Breaks it catches: a subtask left loose though its task is there, nested
    /// under the wrong one of two with its number, keeping a crumb it no longer
    /// needs, losing the crumb when its task is not there, or no «2 de 5».
    #[test]
    fn subtasks_sit_inside_their_task_when_it_is_in_the_list() {
        let tasks = [
            sub(3, "a", "child", 1, "Parent"),
            task(2, "a", "other", serde_json::json!({})),
            task(1, "a", "Parent", serde_json::json!({ "subtasksDone": 2, "subtasksTotal": 5 })),
            task(1, "a", "A client's one", serde_json::json!({})),
            sub(4, "a", "orphan", 9, "Gone"),
            sub(5, "a", "same number, other title", 1, "Renamed"),
        ];
        let sections = work_outline(&tasks, &[], &WorkFolds::default(), false, Locale::Es, day());
        assert_eq!(
            lines(&sections[0]),
            [
                ("other", false, None, None),
                ("Parent", false, Some("2 de 5"), None),
                ("child", true, None, None),
                ("A client's one", false, None, None),
                ("orphan", false, None, Some("› #9 Gone")),
                ("same number, other title", false, None, Some("› #1 Renamed")),
            ]
        );
        assert_eq!(sections[0].count, 6);
    }

    /// Breaks it catches: matching a parent of another space, or picking one of
    /// two that cannot be told apart; a second level vanishing.
    #[test]
    fn an_unclear_parent_is_no_parent_and_nothing_is_lost() {
        let other_space = [task(1, "b", "Parent", serde_json::json!({})), sub(2, "a", "child", 1, "Parent")];
        let sections = work_outline(&other_space, &[], &WorkFolds::default(), true, Locale::Es, day());
        assert_eq!(sections.iter().flat_map(|s| &s.rows).filter(|line| !line.nested).count(), 2);
        assert_eq!(lines(&sections[1]), [("child", false, None, Some("› #1 Parent"))]);

        let mut twin = task(1, "a", "Parent", serde_json::json!({}));
        twin.id = "twin".into();
        let twins = [task(1, "a", "Parent", serde_json::json!({})), twin, sub(2, "a", "child", 1, "Parent")];
        assert!(work_outline(&twins, &[], &WorkFolds::default(), false, Locale::Es, day())[0].rows.iter().all(|line| !line.nested));

        let deep = [task(1, "a", "Top", serde_json::json!({})), sub(2, "a", "mid", 1, "Top"), sub(3, "a", "leaf", 2, "mid")];
        assert_eq!(
            lines(&work_outline(&deep, &[], &WorkFolds::default(), false, Locale::Es, day())[0]),
            [("Top", false, None, None), ("mid", true, None, None), ("leaf", false, None, Some("› #2 mid"))]
        );
    }

    /// Breaks it catches: a space with many tasks showing them all unasked, a
    /// folded one still showing some, a search hiding its matches, or a lone
    /// space that needs a tap.
    #[test]
    fn each_space_shows_its_first_tasks_until_asked() {
        let tasks = [task(1, "a", "x", serde_json::json!({})), task(1, "b", "y", serde_json::json!({}))];
        let order = ["b".to_string(), "a".to_string()];
        let states = |open: &[&str], folded: &[&str], filtering| {
            let folds = WorkFolds { open: open.iter().map(|id| id.to_string()).collect(), folded: folded.iter().map(|id| id.to_string()).collect() };
            work_outline(&tasks, &order, &folds, filtering, Locale::Es, day()).into_iter().map(|s| (s.id, s.open, s.folded, s.foldable)).collect::<Vec<_>>()
        };
        let (a, b) = ("a".to_string(), "b".to_string());
        assert_eq!(states(&[], &[], false), [(b.clone(), false, false, true), (a.clone(), false, false, true)]);
        assert_eq!(states(&["a", "b"], &[], false), [(b.clone(), true, false, true), (a.clone(), true, false, true)]);
        assert_eq!(states(&["a"], &["b"], false), [(b.clone(), false, true, true), (a.clone(), true, false, true)]);
        assert_eq!(states(&[], &["a", "b"], true), [(b, true, false, false), (a, true, false, false)]);
        let folds = WorkFolds { folded: ["a".to_string()].into(), ..WorkFolds::default() };
        let lone = work_outline(&tasks[..1], &[], &folds, false, Locale::Es, day());
        assert!(lone[0].open && !lone[0].foldable && !lone[0].folded);
    }

    /// Breaks it catches: more or fewer than three, a subtask taking the place of
    /// a task, or «see more» not counting what is out of view.
    #[test]
    fn the_first_tasks_are_three_and_the_rest_is_counted() {
        let plain = |seq| task(seq, "a", &format!("t{seq}"), serde_json::json!({}));
        let tasks = [plain(1), sub(2, "a", "child", 1, "t1"), plain(3), plain(4), plain(5), task(1, "b", "only", serde_json::json!({}))];
        let sections = work_outline(&tasks, &[], &WorkFolds::default(), false, Locale::Es, day());
        let first = |at: usize| sections[at].first.iter().map(|line| line.row.title.as_str()).collect::<Vec<_>>();
        assert_eq!((first(0), sections[0].hidden, sections[0].rows.len()), (vec!["t1", "t3", "t4"], 2, 5));
        assert_eq!((first(1), sections[1].hidden), (vec!["only"], 0));
    }

    /// Breaks it catches: by date, a subtask moved away from its own day, or a
    /// bucket folded out of sight.
    #[test]
    fn by_date_nothing_nests_and_nothing_folds() {
        let tasks = [
            task(1, "a", "Parent", serde_json::json!({ "subtasksDone": 0, "subtasksTotal": 1 })),
            task(2, "a", "child", serde_json::json!({ "parentSeq": 1, "parentTitle": "Parent", "dueAt": "2026-12-14T00:00:00Z" })),
        ];
        let sections = agenda_outline(&tasks, Locale::Es, day());
        assert!(sections.iter().all(|s| s.open && !s.foldable && s.rows.iter().all(|line| !line.nested)));
        assert_eq!(lines(&sections[0]), [("child", false, None, Some("› #1 Parent"))]);
        assert_eq!(sections[1].rows[0].progress.as_deref(), Some("0 de 1"));
    }
}
