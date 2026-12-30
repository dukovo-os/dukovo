// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! When a build is due.
//!
//! Two sets say it: the files that differ from what they held when the last
//! build began, and those that differ from the last build that ended well.
//! A change that is taken back leaves both. A build that runs is not
//! stopped for another change, since what it gives is newer than what runs;
//! the next begins when it ends. It is stopped when the files are again
//! what the running program was built from.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::SystemTime;

use crate::files::{Change, Content};

/// What to do now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Next {
    /// Nothing, or wait for the build that runs.
    Wait,
    /// Begin this build.
    Build(Build),
    /// The files are as they were built: stop the build that runs, if one
    /// does.
    AsBuilt,
}

/// A build that begins.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Build {
    /// The files that changed since the last began.
    pub(crate) files: Vec<PathBuf>,
    /// When the first of them was saved.
    pub(crate) saved: SystemTime,
    /// Whether it was asked for.
    pub(crate) asked: bool,
}

/// The files that differ from what they held at one time, each with what it
/// held then and when it was first saved since.
#[derive(Clone, Debug, Default)]
struct Differences(BTreeMap<PathBuf, (Option<Content>, SystemTime)>);

impl Differences {
    fn add(&mut self, change: &Change) {
        let first = self.0.get(&change.path).map(|(held, _)| *held);
        if first == Some(change.after) {
            self.0.remove(&change.path);
        } else if first.is_none() {
            self.0.insert(change.path.clone(), (change.before, change.saved));
        }
    }

    fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// Where the builds stand.
#[derive(Debug, Default)]
pub(crate) struct Turn {
    /// What differs from when the last build began.
    begun: Differences,
    /// What differs from the last build that ended well; none before there
    /// is one.
    built: Option<Differences>,
    building: bool,
    /// When a build was asked for though nothing changed.
    asked: Option<SystemTime>,
}

impl Turn {
    /// Files changed.
    pub(crate) fn changed(&mut self, changes: &[Change]) -> Next {
        if changes.is_empty() {
            return Next::Wait;
        }
        for change in changes {
            self.begun.add(change);
            self.settled(change);
        }
        if self.is_built() && !self.begun.is_empty() && self.asked.is_none() {
            self.begun = Differences::default();
            self.building = false;
            return Next::AsBuilt;
        }
        self.next()
    }

    /// A file changed that the build which runs has as it is now.
    pub(crate) fn settled(&mut self, change: &Change) {
        if let Some(built) = &mut self.built {
            built.add(change);
        }
    }

    /// A build was asked for `now`.
    pub(crate) fn ask(&mut self, now: SystemTime) -> Next {
        self.asked.get_or_insert(now);
        self.next()
    }

    /// The build that ran ended, and `good` says how.
    pub(crate) fn ended(&mut self, good: bool) -> Next {
        self.building = false;
        if good {
            self.built = Some(self.begun.clone());
        }
        self.next()
    }

    /// Whether the files are what the last build that ended well was of.
    pub(crate) fn is_built(&self) -> bool {
        self.built.as_ref().is_some_and(Differences::is_empty)
    }

    /// Whether a build runs.
    pub(crate) fn is_building(&self) -> bool {
        self.building
    }

    /// Whether files changed since the build that runs, or ran last, began.
    pub(crate) fn is_behind(&self) -> bool {
        !self.begun.is_empty()
    }

    /// The build that is due, which begins with this.
    fn next(&mut self) -> Next {
        if self.building || (self.begun.is_empty() && self.asked.is_none()) {
            return Next::Wait;
        }
        self.building = true;
        let begun = std::mem::take(&mut self.begun).0;
        let asked = self.asked.take();
        let first = begun.values().map(|(_, saved)| *saved).chain(asked).min();
        Next::Build(Build {
            files: begun.into_keys().collect(),
            saved: first.unwrap_or_else(SystemTime::now),
            asked: asked.is_some(),
        })
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, UNIX_EPOCH};

    use super::*;

    fn at(second: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(second)
    }

    /// The change of `path` from holding `before` to `after`, where 0 is
    /// that it is not there.
    fn change(path: &str, before: u8, after: u8, second: u64) -> Change {
        let content = |held: u8| (held != 0).then_some(Content::Sum([held; 32]));
        let (before, after) = (content(before), content(after));
        Change { path: path.into(), before, after, saved: at(second) }
    }

    fn build(paths: &[&str], second: u64) -> Next {
        let files = paths.iter().map(PathBuf::from).collect();
        Next::Build(Build { files, saved: at(second), asked: false })
    }

    fn asked(paths: &[&str], second: u64) -> Next {
        let files = paths.iter().map(PathBuf::from).collect();
        Next::Build(Build { files, saved: at(second), asked: true })
    }

    /// Builds that began and ended well once.
    fn built() -> Turn {
        let mut turn = Turn::default();
        assert_eq!(turn.ask(at(0)), asked(&[], 0));
        assert_eq!(turn.ended(true), Next::Wait);
        turn
    }

    #[test]
    fn a_change_is_built_from_when_the_first_file_of_it_was_saved() {
        let mut turn = built();
        let changes = [change("a", 1, 2, 9), change("b", 0, 1, 7)];
        assert_eq!(turn.changed(&changes), build(&["a", "b"], 7));
        assert_eq!(turn.changed(&[]), Next::Wait);
        assert_eq!(turn.ended(true), Next::Wait);
    }

    #[test]
    fn a_change_during_a_build_is_built_when_it_ends_and_one_that_was_taken_back_is_not() {
        let mut turn = built();
        assert_eq!(turn.changed(&[change("a", 1, 2, 1)]), build(&["a"], 1));
        assert_eq!(turn.changed(&[change("a", 2, 3, 2)]), Next::Wait);
        assert_eq!(turn.changed(&[change("a", 3, 4, 3)]), Next::Wait);
        assert!(turn.is_behind());
        assert_eq!(turn.ended(true), build(&["a"], 2));
        assert_eq!(turn.changed(&[change("a", 4, 5, 4)]), Next::Wait);
        assert_eq!(turn.changed(&[change("a", 5, 4, 5)]), Next::Wait);
        assert_eq!(turn.ended(true), Next::Wait, "it holds what was built");
    }

    #[test]
    fn files_that_are_again_as_they_were_built_stop_the_build() {
        let mut turn = built();
        assert_eq!(turn.changed(&[change("a", 1, 2, 1)]), build(&["a"], 1));
        assert_eq!(turn.changed(&[change("b", 0, 1, 2)]), Next::Wait);
        assert_eq!(turn.changed(&[change("a", 2, 1, 3)]), Next::Wait, "b is still new");
        assert_eq!(turn.changed(&[change("b", 1, 0, 4)]), Next::AsBuilt);
        assert_eq!(turn.changed(&[change("a", 1, 2, 5)]), build(&["a"], 5), "no build runs");
    }

    #[test]
    fn code_that_does_not_build_and_is_taken_back_is_as_it_was_built() {
        let mut turn = built();
        assert_eq!(turn.changed(&[change("a", 1, 2, 1)]), build(&["a"], 1));
        assert_eq!(turn.ended(false), Next::Wait);
        assert_eq!(turn.changed(&[change("b", 0, 1, 2)]), build(&["b"], 2));
        assert_eq!(turn.ended(false), Next::Wait);
        let back = [change("a", 2, 1, 3), change("b", 1, 0, 3)];
        assert_eq!(turn.changed(&back), Next::AsBuilt);
        assert_eq!(turn.changed(&[change("a", 1, 2, 4)]), build(&["a"], 4));
    }

    #[test]
    fn before_a_build_ended_well_nothing_is_as_it_was_built() {
        let mut turn = Turn::default();
        turn.ask(at(0));
        assert_eq!(turn.ended(false), Next::Wait);
        assert_eq!(turn.changed(&[change("a", 1, 2, 1)]), build(&["a"], 1));
        assert_eq!(turn.changed(&[change("a", 2, 1, 2)]), Next::Wait);
        assert_eq!(turn.ended(false), build(&["a"], 2));
    }

    #[test]
    fn a_build_that_is_asked_for_comes_though_nothing_changed() {
        let mut turn = built();
        assert_eq!(turn.changed(&[change("a", 1, 2, 1)]), build(&["a"], 1));
        assert_eq!(turn.ask(at(2)), Next::Wait);
        assert_eq!(turn.changed(&[change("a", 2, 1, 3)]), Next::Wait, "it was asked for");
        assert_eq!(turn.ended(true), asked(&["a"], 2));
        assert_eq!(turn.ended(true), Next::Wait);
        assert_eq!(turn.ask(at(4)), asked(&[], 4));
    }

    #[test]
    fn what_the_build_itself_wrote_is_no_change_after_it_began() {
        let mut turn = built();
        assert_eq!(turn.changed(&[change("Cargo.toml", 1, 2, 1)]), build(&["Cargo.toml"], 1));
        turn.settled(&change("Cargo.lock", 1, 2, 2));
        assert!(!turn.is_behind());
        // With the lock as it is now, the program would not be the same.
        assert_eq!(turn.changed(&[change("Cargo.toml", 2, 1, 3)]), Next::Wait);
        assert_eq!(turn.ended(true), build(&["Cargo.toml"], 3));
    }
}
