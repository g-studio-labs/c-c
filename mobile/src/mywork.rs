//! «Hoy» and «All my work» as a phone shows them. What goes where, in what
//! order and what is folded are the core's.

use cac_core::{Locale, TaskFilter, TodayOpened, TodayTarget, TodayView, WorkSection};

use crate::CacCore;

/// What the first screen of «My work» paints, read at once.
#[derive(Debug, Clone, uniffi::Record)]
pub struct TodayScreen {
    /// The visit it belongs to (`Workspace.visit`): one of another is not to
    /// be painted.
    pub visit: u64,
    pub view: TodayView,
    /// How many tasks «All my work» has.
    pub total: u32,
    /// How many choices are off what it shows by default.
    pub filters: u32,
}

/// The list and what its header says, read at once.
#[derive(Debug, Clone, uniffi::Record)]
pub struct WorkList {
    pub sections: Vec<WorkSection>,
    /// Tasks shown, and tasks there are before filtering.
    pub shown: u32,
    pub total: u32,
    pub filters: u32,
    /// Catalog key that explains a list without rows.
    pub empty_reason: String,
}

fn filters(core: &cac_core::Core, filter: &TaskFilter) -> u32 {
    let state = core.my_work().state();
    cac_core::filters_set(state.lens, state.scope.is_some(), state.include_closed, filter)
}

#[uniffi::export]
impl CacCore {
    /// `today` is the phone's day, as `YYYY-MM-DD`.
    pub fn today_screen(&self, locale: Locale, today: String) -> TodayScreen {
        let today = today.parse().unwrap_or_else(|_| chrono::Local::now().date_naive());
        let (visit, mut screen) = self.within(|core| {
            core.at_once(|core| TodayScreen {
                visit: 0,
                view: core.my_work().today_brief(locale, today),
                total: core.my_work().visible().len() as u32,
                filters: filters(core, &TaskFilter::default()),
            })
        });
        screen.visit = visit;
        screen
    }

    /// Asks for today's brief; what came of it is read with `today_screen`.
    pub async fn load_today(&self) {
        self.run(|core| async move { core.my_work().load_brief().await }).await
    }

    /// Follows a line of «Hoy»: the core brings what is there, changing
    /// organization if it is of another one.
    pub async fn open_today(&self, target: TodayTarget) -> TodayOpened {
        self.run(|core| async move { core.my_work().open_today(target).await }).await
    }

    /// `today` is the phone's day, as `YYYY-MM-DD`.
    pub fn work_list(&self, filter: TaskFilter, locale: Locale, by_date: bool, today: String) -> WorkList {
        let today = today.parse().unwrap_or_else(|_| chrono::Local::now().date_naive());
        self.within(|core| {
            let work = core.my_work();
            let sections = work.outline(&filter, locale, by_date, today);
            WorkList {
                shown: sections.iter().map(|section| section.count as u32).sum(),
                sections,
                total: work.visible().len() as u32,
                filters: filters(core, &filter),
                empty_reason: work.empty_reason().into(),
            }
        })
    }

    /// Folds that space in «All my work» down to its name, or unfolds it.
    pub fn fold_work_space(&self, space_id: String) {
        self.within(|core| {
            if let Some(org) = core.orgs().state().current_org_id {
                let _ = core.fold_work_space(&org, &space_id);
            }
        });
    }

    /// Shows every task of that space in «All my work», or only its first ones.
    pub fn toggle_work_space(&self, space_id: String) {
        self.within(|core| {
            // Not being able to remember it only means tapping again.
            if let Some(org) = core.orgs().state().current_org_id {
                let _ = core.toggle_work_space(&org, &space_id);
            }
        });
    }

    /// The lens, where it looks and finished work, back to the default.
    pub async fn clear_work_filters(&self) {
        self.run(|core| async move { core.clear_work_filters().await }).await
    }
}

/// Why a line of «Hoy» did not open.
#[uniffi::export]
pub fn today_refusal(locale: Locale, code: String) -> String {
    cac_core::today_refusal_phrase(locale, &code)
}
