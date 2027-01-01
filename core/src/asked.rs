//! Whose an answer is, and from when.
//!
//! An answer can come back to somebody else's session, or to a group one left
//! and came back to since. So whatever is asked for takes a stamp before
//! asking ([`Core::asked`]), and the stamp is looked at when the answer is
//! applied, with the lock of what it writes held:
//!
//! - the **visit**: [`Core::is_theirs`]. `Core::request` already refuses the
//!   answer of another visit; what is written on a failure, or after a second
//!   step, has to ask again;
//! - the **stay** in a group: [`Stays::holds`] for what an answer brings of it,
//!   [`Stays::same_stay`] for one that says it is not there.
//!
//! Both only go forward. A mark that is erased on coming back would make good
//! again what was asked before.

use std::collections::HashMap;
use std::sync::atomic::Ordering;

use crate::Core;

/// When something was asked for, and in whose visit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Asked {
    visit: u64,
    tick: u64,
}

#[derive(Debug, Clone, Copy, Default)]
struct Stay {
    /// When one was last out of it. Zero: never.
    left: u64,
    /// When one last came in or out.
    moved: u64,
    out: bool,
}

/// The comings and goings in the private groups.
#[derive(Debug, Default)]
pub(crate) struct Stays {
    clock: u64,
    groups: HashMap<String, Stay>,
}

impl Stays {
    pub(crate) fn left(&mut self, conversation_id: &str) {
        self.clock += 1;
        self.groups.insert(conversation_id.to_string(), Stay { left: self.clock, moved: self.clock, out: true });
    }

    pub(crate) fn entered(&mut self, conversation_id: &str) {
        self.clock += 1;
        let stay = self.groups.entry(conversation_id.to_string()).or_default();
        stay.moved = self.clock;
        stay.out = false;
    }

    /// Nobody left that group since it was asked: what the answer has of it is
    /// theirs to see.
    pub(crate) fn holds(&self, conversation_id: &str, asked: Asked) -> bool {
        self.groups.get(conversation_id).is_none_or(|stay| stay.left <= asked.tick)
    }

    /// One has neither left nor come in since it was asked: «not there» speaks
    /// of now.
    pub(crate) fn same_stay(&self, conversation_id: &str, asked: Asked) -> bool {
        self.groups.get(conversation_id).is_none_or(|stay| !stay.out && stay.moved <= asked.tick)
    }

    pub(crate) fn is_out(&self, conversation_id: &str) -> bool {
        self.groups.get(conversation_id).is_some_and(|stay| stay.out)
    }

    /// The groups left since, also the ones one is back in.
    pub(crate) fn left_since(&self, asked: Asked) -> Vec<String> {
        self.groups.iter().filter(|(_, stay)| stay.left > asked.tick).map(|(id, _)| id.clone()).collect()
    }

    /// For the next person. The clock stays: a stamp may already have read it.
    pub(crate) fn forget(&mut self) {
        self.groups.clear();
    }

    pub(crate) fn clock(&self) -> u64 {
        self.clock
    }
}

impl Core {
    /// The stamp of what is about to be asked for.
    pub(crate) fn asked(&self) -> Asked {
        // The visit first: changing in between only refuses the answer.
        let visit = self.visit();
        Asked { visit, tick: self.counters().clock() }
    }

    /// Who asked is still who is in.
    pub(crate) fn is_theirs(&self, asked: Asked) -> bool {
        self.visit() == asked.visit
    }

    /// How many times somebody left, or another person came in on top. It
    /// changes with the session, under its lock (`Core::hold`).
    pub(crate) fn visit(&self) -> u64 {
        self.inner.visit.load(Ordering::SeqCst)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now(stays: &Stays) -> Asked {
        Asked { visit: 0, tick: stays.clock() }
    }

    /// Breakages it catches: coming back erasing that one left; a 404 asked for
    /// while out believed once back; what was asked for while out, and brings
    /// one back, refused; one group's comings told as another's.
    #[test]
    fn what_was_asked_in_another_stay_is_never_good_again() {
        let mut stays = Stays::default();
        let before = now(&stays);
        assert!(stays.holds("g1", before) && stays.same_stay("g1", before));
        stays.left("g1");
        let out = now(&stays);
        assert!(stays.is_out("g1") && !stays.holds("g1", before) && !stays.same_stay("g1", before));
        assert!(stays.holds("g1", out) && !stays.same_stay("g1", out));
        stays.entered("g1");
        let back = now(&stays);
        assert!(!stays.is_out("g1") && !stays.holds("g1", before) && !stays.same_stay("g1", before));
        assert!(stays.holds("g1", out) && !stays.same_stay("g1", out));
        assert!(stays.holds("g1", back) && stays.same_stay("g1", back));
        assert_eq!((stays.left_since(before), stays.left_since(out)), (vec!["g1".to_string()], vec![]));
        assert!(stays.holds("g2", before) && stays.same_stay("g2", before));

        stays.forget();
        assert!(now(&stays) == back, "the clock went back");
    }
}
