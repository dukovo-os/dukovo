// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What was done last, so that it can be undone, and what was undone, so
//! that it can be done again. There is one history for all windows: what
//! was dragged by mistake in one can be taken back in another.

use std::collections::{BTreeSet, HashMap, HashSet};

use file_work::ask::{Back, Doing};
use file_work::plan::{Moment, Seen, Step};
use file_work::{is_in, split};

/// How many acts are kept.
const ACTS_MAX: usize = 100;

/// How many bytes the steps of all acts take, about. One act of a hundred
/// thousand items may take more, and is kept as long as it is the last.
const BYTES_MAX: usize = 64 << 20;

/// Something that was done.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Done {
    /// What, with the number it is undone by.
    pub doing: Doing,
    /// Whether an administrator allowed it: then its undo takes one too.
    pub administrator: bool,
    /// Whether some of it is undone already, by an undo that was stopped.
    pub partly: bool,
    /// The steps to undo, or, of what was undone, to undo that.
    pub steps: Vec<Step>,
    /// Its place among all that was done.
    turn: u64,
}

impl Done {
    /// An act that was just done.
    #[must_use]
    pub fn new(doing: Doing, administrator: bool, steps: Vec<Step>) -> Done {
        Done { doing, administrator, partly: false, steps, turn: 0 }
    }

    /// The same act, with these steps left of it, or done of its undo.
    #[must_use]
    pub fn with(&self, steps: Vec<Step>, partly: bool) -> Done {
        let Done { ref doing, administrator, turn, .. } = *self;
        Done { doing: doing.clone(), administrator, partly, steps, turn }
    }

    fn size(&self) -> usize {
        self.steps.iter().map(Step::size).sum()
    }
}

/// What was done and what was undone, each the last one last.
#[derive(Debug, Default)]
pub struct History {
    done: Vec<Done>,
    undone: Vec<Done>,
    turns: u64,
}

impl History {
    /// Takes that `act` was done. What was undone before can no longer be
    /// done again.
    pub fn did(&mut self, act: Done) {
        self.turns += 1;
        self.undone.clear();
        self.redid(Done { turn: self.turns, ..act });
    }

    /// Takes that `act` was done again, or some more of it.
    pub fn redid(&mut self, act: Done) {
        // Something new may have been done while it was on its way.
        let at = self.done.partition_point(|other| other.turn < act.turn);
        match self.done.get_mut(at) {
            Some(rest) if rest.turn == act.turn => {
                rest.steps.extend(act.steps);
                rest.partly |= act.partly;
            }
            _ => self.done.insert(at, act),
        }
        let mut bytes = 0;
        let kept = self.done.iter().rev().take(ACTS_MAX).take_while(|act| {
            let is_last = bytes == 0;
            bytes += act.size();
            is_last || bytes <= BYTES_MAX
        });
        let kept = kept.count();
        self.done.drain(..self.done.len() - kept);
    }

    /// Takes that `act` was undone, or some more of it, by steps that do it
    /// again.
    pub fn undid(&mut self, act: Done) {
        if self.done.last().is_some_and(|last| last.turn > act.turn) {
            // Something new was done meanwhile.
            return;
        }
        match self.undone.last_mut() {
            Some(rest) if rest.turn == act.turn => {
                rest.steps.extend(act.steps);
                rest.partly |= act.partly;
            }
            _ => self.undone.push(act),
        }
    }

    /// The act that was done last, if it is the one with this `number`: it
    /// is about to be undone.
    pub fn undo(&mut self, number: u64) -> Option<Done> {
        self.done.pop_if(|act| act.doing.id == number)
    }

    /// The act that was undone last, likewise.
    pub fn redo(&mut self, number: u64) -> Option<Done> {
        self.undone.pop_if(|act| act.doing.id == number)
    }

    /// What undo and redo would do now.
    #[must_use]
    pub fn back(&self) -> Back {
        let last = |acts: &[Done]| acts.last().map(|act| act.doing.clone());
        Back { undo: last(&self.done), redo: last(&self.undone) }
    }

    /// The files that acts left at or beneath the `places`, each as it was.
    /// Something was put back there, which may have other numbers now.
    #[must_use]
    pub fn at(&self, places: &BTreeSet<String>) -> HashSet<(String, Seen)> {
        let mut at = HashSet::new();
        for step in self.done.iter().chain(&self.undone).flat_map(|act| &act.steps) {
            let (path, _) = step.paths();
            let mut above = Some(path);
            while let Some(one) = above {
                if places.contains(one) {
                    at.extend(step.seen().map(|seen| (path.to_owned(), *seen)));
                    break;
                }
                above = split(one).map(|(folder, _)| folder).filter(|folder| *folder != "/");
            }
        }
        at
    }

    /// Takes that something was put back in these `places` until `now`. An undo
    /// keeps a folder in which something was changed since it was made, and
    /// this is no such change.
    pub fn worked_in(&mut self, places: &BTreeSet<String>, now: Moment) {
        for step in self.done.iter_mut().chain(&mut self.undone).flat_map(|act| &mut act.steps) {
            if let Step::Made { path, seen } | Step::Back { path, seen, .. } = step
                && seen.folder
                && places.iter().any(|place| is_in(place, path))
            {
                seen.changed = seen.changed.max(now);
            }
        }
    }

    /// Takes that each of these files, by its path and as it was known, is
    /// as the last says now.
    pub fn renew(&mut self, files: &[(String, Seen, Seen)]) {
        let mut known: HashMap<&str, Vec<(&Seen, &Seen)>> = HashMap::new();
        for (path, then, now) in files {
            known.entry(path).or_default().push((then, now));
        }
        for step in self.done.iter_mut().chain(&mut self.undone).flat_map(|act| &mut act.steps) {
            let Some(files) = known.get(step.paths().0) else { continue };
            if let Some(seen) = step.seen_mut()
                && let Some((_, now)) = files.iter().find(|(then, _)| **then == *seen)
            {
                *seen = **now;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeSet, HashSet};

    use file_work::ask::Doing;
    use file_work::plan::{Moment, Seen, Step};

    use super::{ACTS_MAX, BYTES_MAX, Done, History};

    fn seen(ino: u64) -> Seen {
        let then = Moment(1, 0);
        Seen { dev: 1, ino, folder: false, size: 1, modified: then, changed: then }
    }

    fn act(id: u64, steps: Vec<Step>) -> Done {
        let act = file_work::plan::Act::Copy;
        let doing =
            Doing { id, act, count: 1, first: "/a".into(), from: None, to: None, client: None };
        Done::new(doing, false, steps)
    }

    fn made(path: &str, ino: u64) -> Step {
        Step::Made { path: path.into(), seen: seen(ino) }
    }

    #[test]
    fn only_the_last_act_is_undone_and_only_the_last_undone_done_again() {
        let mut history = History::default();
        history.did(act(1, vec![made("/a", 1)]));
        history.did(act(2, vec![made("/b", 2)]));
        assert_eq!(history.undo(1), None);
        let two = history.undo(2).unwrap();
        assert_eq!(history.undo(1).unwrap().doing.id, 1);
        history.undid(two);
        assert_eq!(history.back().redo.unwrap().id, 2);
        assert_eq!(history.back().undo, None);
        history.did(act(3, vec![made("/c", 3)]));
        assert_eq!((history.redo(2), history.back().undo.unwrap().id), (None, 3));
    }

    #[test]
    fn what_is_done_while_an_undo_runs_comes_after_it() {
        let mut history = History::default();
        history.did(act(1, vec![made("/a", 1)]));
        let one = history.undo(1).unwrap();
        history.did(act(2, vec![made("/b", 2)]));
        history.undid(one.clone());
        assert_eq!(history.back().redo, None);
        // The undo was stopped before it did anything.
        history.redid(one);
        assert_eq!(history.undo(2).unwrap().doing.id, 2);
        assert_eq!(history.undo(1).unwrap().doing.id, 1);
    }

    #[test]
    fn an_undo_that_was_stopped_is_one_act_in_two_parts() {
        let mut history = History::default();
        history.did(act(1, vec![made("/a", 1), made("/b", 2)]));
        let one = history.undo(1).unwrap();
        history.undid(Done { steps: vec![made("/y", 2)], ..one.clone() });
        history.redid(Done { steps: vec![made("/a", 1)], partly: true, ..one });
        let rest = history.undo(1).unwrap();
        assert!(rest.partly);
        history.undid(Done { steps: vec![made("/x", 1)], partly: false, ..rest });
        assert_eq!(history.back().undo, None);
        assert_eq!(history.redo(1).unwrap().steps, [made("/y", 2), made("/x", 1)]);
        assert_eq!(history.back().redo, None);
    }

    #[test]
    fn old_acts_make_room_for_new_ones_and_the_last_always_stays() {
        let mut history = History::default();
        for id in 0..2 * ACTS_MAX as u64 {
            history.did(act(id, vec![made("/a", id)]));
        }
        assert_eq!(history.done.len(), ACTS_MAX);
        let steps = BYTES_MAX / made("/a", 1).size() + 1;
        history.did(act(1000, vec![made("/a", 1); steps]));
        assert_eq!(history.done.len(), 1);
        history.did(act(1001, vec![made("/a", 1)]));
        assert_eq!(history.done.len(), 1);
    }

    #[test]
    fn what_is_back_with_another_number_is_still_known() {
        let mut history = History::default();
        history.did(act(1, vec![made("/a/b/c", 5), made("/a/bc", 6), made("/d", 5)]));
        let places = BTreeSet::from(["/a/b".to_owned(), "/d".to_owned()]);
        let at = history.at(&places);
        assert_eq!(at, HashSet::from([("/a/b/c".to_owned(), seen(5)), ("/d".to_owned(), seen(5))]));
        history.renew(&[("/a/b/c".into(), seen(5), seen(9)), ("/d".into(), seen(4), seen(9))]);
        let steps = history.undo(1).unwrap().steps;
        assert_eq!(steps, [made("/a/b/c", 9), made("/a/bc", 6), made("/d", 5)]);
    }
}
