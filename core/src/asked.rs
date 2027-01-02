//! Whose an answer is, and from when.
//!
//! Whose: `person.rs` says it, for everything that is asked for. From when is
//! said here, for the private groups: an answer can come back to a group one
//! left and came back to since. So whatever is asked for of one takes a stamp
//! before asking ([`Core::asked`]), and the stamp is looked at when the answer
//! is applied: [`Stays::holds`] for what it brings of the group,
//! [`Stays::same_stay`] for one that says it is not there.
//!
//! The clock only goes forward. A mark that is erased on coming back would make
//! good again what was asked before.

use std::collections::HashMap;

use crate::Core;

/// When something was asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Asked {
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

    pub(crate) fn clock(&self) -> u64 {
        self.clock
    }
}

impl Core {
    /// The stamp of what is about to be asked for.
    pub(crate) fn asked(&self) -> Asked {
        Asked { tick: self.counters().clock() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now(stays: &Stays) -> Asked {
        Asked { tick: stays.clock() }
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
    }
}
