// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The places one folder view was at, for Back and Forward: each with how
//! it was left, so that coming back finds the same files chosen at the same
//! height.

use file_kit::places::Where;

use crate::network::settled;

/// How many places the menu of Back or Forward lists.
pub const LISTED: usize = 15;

/// How many places a view goes back at most: what is before them is
/// forgotten.
const KEPT: usize = 200;

/// The place a view is at and those before and after it. `L` is how a place
/// was left.
#[derive(Clone, Debug, PartialEq)]
pub struct History<L> {
    /// The oldest first.
    before: Vec<Visit<L>>,
    now: Where,
    /// The next one last.
    after: Vec<Visit<L>>,
}

/// A place that was left.
#[derive(Clone, Debug, PartialEq)]
struct Visit<L> {
    place: Where,
    left: L,
}

/// Which way to go along the places a view was at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Along {
    /// To the one before.
    Back,
    /// To the one that Back left.
    Forward,
}

impl<L> History<L> {
    /// At `place`, with nothing before it.
    #[must_use]
    pub fn at(place: Where) -> History<L> {
        History { before: Vec::new(), now: settled(place), after: Vec::new() }
    }

    /// Where the view is.
    #[must_use]
    pub fn now(&self) -> &Where {
        &self.now
    }

    /// Goes to `place`, from one that is left as `left`. Forward is at its
    /// end then. Going where the view is already changes nothing, and
    /// answers false.
    pub fn go(&mut self, place: Where, left: L) -> bool {
        let place = settled(place);
        if place == self.now {
            return false;
        }
        self.after.clear();
        self.before.push(Visit { place: std::mem::replace(&mut self.now, place), left });
        if self.before.len() > KEPT {
            self.before.remove(0);
        }
        true
    }

    /// Has `place` be the one where the view is, in its stead, as one step
    /// of the way. Answers whether that is another.
    pub fn instead(&mut self, place: Where) -> bool {
        let is_other = place != self.now;
        self.now = place;
        is_other
    }

    /// The nearest places `along` the way, the next one first.
    pub fn list(&self, along: Along) -> impl Iterator<Item = &Where> {
        let way = match along {
            Along::Back => &self.before,
            Along::Forward => &self.after,
        };
        way.iter().rev().take(LISTED).map(|visit| &visit.place)
    }

    /// Goes `steps` places `along` the way, 1 for the next, from one that is
    /// left as `left`, and gives how the place it comes to was left. None
    /// when there are not as many.
    pub fn step(&mut self, along: Along, steps: usize, left: L) -> Option<L> {
        let (from, to) = match along {
            Along::Back => (&mut self.before, &mut self.after),
            Along::Forward => (&mut self.after, &mut self.before),
        };
        let at = from.len().checked_sub(steps).filter(|_| steps > 0)?;
        let mut passed = from.split_off(at);
        let there = passed.remove(0);
        to.push(Visit { place: std::mem::replace(&mut self.now, there.place), left });
        to.extend(passed.into_iter().rev());
        Some(there.left)
    }
}

impl<L> History<L> {
    /// Changes the places before and after with `change`.
    pub fn others(&mut self, change: impl Fn(&mut Where)) {
        self.before.iter_mut().chain(&mut self.after).for_each(|visit| change(&mut visit.place));
    }

    /// Changes every place with `change`, the one where the view is too.
    pub fn all(&mut self, change: impl Fn(&mut Where)) {
        change(&mut self.now);
        self.others(change);
    }
}

#[cfg(test)]
mod tests {
    use super::{Along, History, KEPT, LISTED};
    use file_kit::places::Where;

    fn folder(name: &str) -> Where {
        Where::Folder(format!("/{name}"))
    }

    fn along(history: &History<u32>, way: Along) -> Vec<String> {
        history.list(way).map(|place| format!("{place:?}")).collect()
    }

    /// At d, from a by b and c, each left with its number.
    fn walked() -> History<u32> {
        let mut history = History::at(folder("a"));
        for (left, name) in [(1, "b"), (2, "c"), (3, "d")] {
            assert!(history.go(folder(name), left));
        }
        history
    }

    #[test]
    fn back_and_forward_find_each_place_as_it_was_left() {
        let mut history = walked();
        assert_eq!(history.step(Along::Back, 1, 4), Some(3));
        assert_eq!(history.now(), &folder("c"));
        assert_eq!(history.step(Along::Back, 1, 5), Some(2));
        assert_eq!(history.step(Along::Forward, 1, 6), Some(5));
        assert_eq!(history.step(Along::Forward, 1, 7), Some(4));
        assert_eq!(history.now(), &folder("d"));
        assert_eq!(history.step(Along::Forward, 1, 8), None);
    }

    #[test]
    fn a_place_of_the_menu_is_gone_to_in_one_step() {
        let mut history = walked();
        assert_eq!(history.step(Along::Back, 3, 4), Some(1));
        assert_eq!(history.now(), &folder("a"));
        assert_eq!(along(&history, Along::Back), Vec::<String>::new());
        let names = ["b", "c", "d"].map(|name| format!("{:?}", folder(name)));
        assert_eq!(along(&history, Along::Forward), names);
        assert_eq!(history.step(Along::Forward, 2, 9), Some(3));
        assert_eq!(history.now(), &folder("c"));
        assert_eq!(history.step(Along::Back, 5, 0), None);
        assert_eq!(history.step(Along::Back, 0, 0), None);
        assert_eq!(history.now(), &folder("c"));
    }

    #[test]
    fn going_elsewhere_ends_forward_and_going_nowhere_does_not() {
        let mut history = walked();
        history.step(Along::Back, 1, 4);
        assert!(!history.go(folder("c"), 0));
        assert_eq!(along(&history, Along::Forward).len(), 1);
        assert!(history.go(folder("e"), 5));
        assert_eq!(along(&history, Along::Forward).len(), 0);
        assert_eq!(history.step(Along::Back, 1, 6), Some(5));
    }

    #[test]
    fn a_long_walk_is_listed_and_kept_in_part() {
        let mut history = History::at(folder("start"));
        for at in 0..300 {
            history.go(folder(&at.to_string()), at);
        }
        assert_eq!(history.list(Along::Back).count(), LISTED);
        assert_eq!(history.step(Along::Back, KEPT, 0), Some(100));
        assert_eq!(history.step(Along::Back, 1, 0), None);
    }
}
