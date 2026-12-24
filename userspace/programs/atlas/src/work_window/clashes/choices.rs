// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the person chose for the names that are taken, and the answer docd
//! gets. Until they choose, each name has what is most likely meant: a file
//! that holds the same is left out, a newer one replaces the older one, and
//! else both stay.

use std::collections::{HashMap, HashSet};

use file_work::said::{Answer, Choice, Clash};

/// The choices so far.
#[derive(Clone, Debug)]
pub(in crate::work_window) struct Choices {
    /// What was chosen for all at once, if anything was.
    all: Option<Choice>,
    /// What was chosen for single ones since.
    own: HashMap<u32, Choice>,
    /// Whether files that hold the same are left out first.
    pub(super) leave_same: bool,
    /// The names whose files are known to.
    pub(super) same: HashSet<u32>,
}

impl Default for Choices {
    fn default() -> Choices {
        Choices { all: None, own: HashMap::new(), leave_same: true, same: HashSet::new() }
    }
}

impl Choices {
    /// What is chosen for `clash`: one of the three a row offers.
    pub(super) fn of(&self, clash: &Clash) -> Choice {
        if let Some(&choice) = self.own.get(&clash.id) {
            return choice;
        }
        match self.all {
            _ if self.leave_same && self.same.contains(&clash.id) => Choice::LeaveOut,
            Some(Choice::ReplaceOlder) => {
                if is_newer(clash) {
                    Choice::Replace
                } else {
                    Choice::LeaveOut
                }
            }
            Some(choice) => choice,
            // A file that would be gone for good is replaced only when the
            // person says so.
            None if is_newer(clash) && clash.trash => Choice::Replace,
            None => Choice::KeepBoth,
        }
    }

    pub(super) fn set(&mut self, id: u32, choice: Choice) {
        self.own.insert(id, choice);
    }

    pub(super) fn set_all(&mut self, choice: Choice) {
        self.all = Some(choice);
        self.own.clear();
    }

    /// The answer to `clashes`, as short as it can be said: what the person
    /// chose for single ones, what most of the rest have, and the others of
    /// them one by one.
    pub(super) fn answer(&self, clashes: &[Clash]) -> Answer {
        let (own, rest): (Vec<&Clash>, Vec<&Clash>) =
            clashes.iter().partition(|clash| self.own.contains_key(&clash.id));
        let chosen = |clashes: Vec<&Clash>| -> Vec<(u32, Choice)> {
            clashes.into_iter().map(|clash| (clash.id, self.of(clash))).collect()
        };
        let (rows, chosen) = (chosen(own), chosen(rest));
        let count = |of: Choice| chosen.iter().filter(|(_, choice)| *choice == of).count();
        let others = [Choice::LeaveOut, Choice::KeepBoth, Choice::Replace]
            .into_iter()
            .max_by_key(|&choice| count(choice))
            .unwrap_or(Choice::LeaveOut);
        let unchosen = chosen.into_iter().filter(|(_, choice)| *choice != others).collect();
        Answer { rows, unchosen, others, leave_same: self.leave_same }
    }
}

/// The answer that handles all names alike.
pub(super) fn for_all(choice: Choice) -> Answer {
    Answer { rows: Vec::new(), unchosen: Vec::new(), others: choice, leave_same: false }
}

/// Whether the file that comes was changed after the one that is there.
fn is_newer(clash: &Clash) -> bool {
    clash.from.modified > clash.to.modified
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use file_work::plan::Moment;
    use file_work::said::{Choice, Clash, Side};

    use super::Choices;

    fn clash(id: u32, coming: i64, there: i64, trash: bool) -> Clash {
        let side = |seconds| Side {
            path: format!("/a/{id}"),
            folder: false,
            size: 1,
            modified: Moment(seconds, 0),
        };
        Clash { id, from: side(coming), to: side(there), trash }
    }

    #[test]
    fn a_newer_file_replaces_until_something_else_is_chosen() {
        let choices = Choices::default();
        assert_eq!(choices.of(&clash(1, 9, 5, true)), Choice::Replace);
        assert_eq!(choices.of(&clash(1, 5, 9, true)), Choice::KeepBoth);
        assert_eq!(choices.of(&clash(1, 9, 5, false)), Choice::KeepBoth);
    }

    #[test]
    fn replace_older_ones_leaves_out_what_is_older() {
        let mut choices = Choices::default();
        choices.set_all(Choice::ReplaceOlder);
        assert_eq!(choices.of(&clash(1, 9, 5, true)), Choice::Replace);
        assert_eq!(choices.of(&clash(2, 5, 9, true)), Choice::LeaveOut);
    }

    #[test]
    fn the_answer_names_only_the_rows_that_differ_from_the_most() {
        let clashes = [clash(1, 1, 2, true), clash(2, 1, 2, true), clash(3, 3, 2, true)];
        let mut choices = Choices::default();
        let answer = choices.answer(&clashes);
        assert_eq!(answer.others, Choice::KeepBoth);
        assert_eq!((answer.rows, answer.unchosen), (Vec::new(), vec![(3, Choice::Replace)]));
        assert!(answer.leave_same);
        choices.set(1, Choice::LeaveOut);
        assert_eq!(choices.answer(&clashes).rows, [(1, Choice::LeaveOut)]);
        choices.set_all(Choice::Replace);
        choices.leave_same = false;
        let answer = choices.answer(&clashes);
        assert_eq!((answer.others, answer.rows), (Choice::Replace, Vec::new()));
        assert!(!answer.leave_same && answer.unchosen.is_empty());
    }

    #[test]
    fn what_holds_the_same_is_left_out_unless_the_person_says_otherwise() {
        let (one, other) = (clash(1, 9, 5, true), clash(2, 9, 5, true));
        let mut choices = Choices { same: HashSet::from([1, 2]), ..Choices::default() };
        choices.set(2, Choice::KeepBoth);
        assert_eq!(
            [&one, &other].map(|clash| choices.of(clash)),
            [Choice::LeaveOut, Choice::KeepBoth]
        );
        // What is said for all is about what differs, while the box is ticked.
        choices.set_all(Choice::Replace);
        assert_eq!(choices.of(&one), Choice::LeaveOut);
        choices.leave_same = false;
        assert_eq!(choices.of(&one), Choice::Replace);
    }
}
