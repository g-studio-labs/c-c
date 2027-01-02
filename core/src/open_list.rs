//! The list whose board is on screen: which one, its cards, and moving them.
//!
//! [`ListBoardData`] knows what a board is and where a card may go; this keeps
//! the one being looked at, asks for it again when something happens to its
//! tasks, and puts a card back if the server does not take the move. Whoever
//! keeps its own copy (the native app) picks no list, and then nothing here
//! asks for anything.

use std::sync::atomic::Ordering;

use serde::{Deserialize, Serialize};

use crate::list_board::{ListBoardData, MovePlan};
use crate::task::TaskTag;
use crate::tree::{find_list, SpaceTree};
use crate::{ApiError, AskError, Core};

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(tsify::Tsify))]
#[serde(rename_all = "camelCase")]
pub struct OpenListState {
    pub list_id: Option<String>,
    pub board: Option<ListBoardData>,
    pub loading: bool,
    pub error: Option<String>,
    /// `error` whole: its code finds the phrase, its status says if it is the server.
    pub failure: Option<AskError>,
}

pub struct OpenList {
    core: Core,
}

impl Core {
    pub fn open_list(&self) -> OpenList {
        OpenList { core: self.seated() }
    }
}

impl OpenList {
    pub fn state(&self) -> OpenListState {
        self.core.own().open_list.lock().expect("open list lock").clone()
    }

    fn update(&self, change: impl FnOnce(&mut OpenListState)) {
        let state = {
            let mut state = self.core.own().open_list.lock().expect("open list lock");
            change(&mut state);
            state.clone()
        };
        self.core.tell(|to| to.open_list_changed(state));
    }

    fn next_turn(&self) -> u64 {
        self.core.own().open_list_turn.fetch_add(1, Ordering::SeqCst) + 1
    }

    fn is_turn(&self, turn: u64) -> bool {
        self.core.own().open_list_turn.load(Ordering::SeqCst) == turn
    }

    /// Looks at that list, or at none. Its board is not asked for yet: the
    /// list may be in focus for its document. The one there was goes away, so
    /// that it is never painted under another name.
    pub fn select(&self, list_id: Option<&str>) {
        self.next_turn();
        self.update(|state| *state = OpenListState { list_id: list_id.map(str::to_string), ..OpenListState::default() });
    }

    /// Asks for the board again. An answer that another reading, another list
    /// or a move has left behind is not painted.
    pub async fn refresh(&self) {
        let Some(list_id) = self.state().list_id else { return };
        let turn = self.next_turn();
        self.update(|state| {
            state.loading = true;
            state.error = None;
            state.failure = None;
        });
        let answer = self.core.my_work().list_board(&list_id).await;
        if !self.is_turn(turn) {
            return;
        }
        self.update(|state| {
            state.loading = false;
            match answer {
                Ok(board) => state.board = Some(board),
                Err(error) => {
                    state.error = Some(error.to_string());
                    state.failure = Some((&error).into());
                }
            }
        });
    }

    /// Moves a card of any list. If it is on this board it moves now, and goes
    /// back if the server says no. The open task is read again too: ticking a
    /// subtask changes its parent.
    pub async fn move_task(&self, plan: &MovePlan) -> Result<(), ApiError> {
        let turn = self.next_turn();
        let before = self.state().board.filter(|board| board.tasks.iter().any(|task| task.id == plan.task_id));
        if let Some(board) = &before {
            let moved = board.moved(plan);
            self.update(|state| state.board = Some(moved));
        }
        let answer = self.core.my_work().move_in_list(plan).await;
        if answer.is_err() && self.is_turn(turn) {
            // Before asking: without a network there is no board to ask for.
            self.update(|state| state.board = before.or_else(|| state.board.take()));
        }
        self.refresh().await;
        self.core.tasks().refresh().await;
        answer
    }

    /// The tree arrived: a list that is not in it was deleted, or is of
    /// another organization.
    pub(crate) fn tree_arrived(&self, spaces: &[SpaceTree]) {
        if self.state().list_id.is_some_and(|list_id| find_list(spaces, &list_id).is_none()) {
            self.select(None);
        }
    }

    /// Something happened to a task of that list (`None`: of some list).
    /// Whether it was of the one being looked at.
    pub(crate) fn concerns(&self, list_id: Option<&str>) -> bool {
        self.state().list_id.is_some_and(|open| list_id.is_none_or(|list_id| list_id == open))
    }

    pub(crate) fn recolor(&self, tag: &TaskTag) {
        self.update(|state| {
            let tags = state.board.iter_mut().flat_map(|board| board.tasks.iter_mut()).flat_map(|task| task.tags.iter_mut());
            tags.filter(|known| known.id == tag.id).for_each(|known| known.color = tag.color.clone());
        });
    }
}
