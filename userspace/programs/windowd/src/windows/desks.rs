// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A screen's row of desktops (ADR 0726).
//!
//! Each screen has desktops of its own, side by side in a row, one of
//! which shows. A window is on one desktop of the screen it is on. A
//! desktop is known by its place in the row, which changes when one
//! before it is made, closed or put elsewhere: [`Row::change`] says how
//! ([`Moved`]). What is to stay with a desktop wherever it goes, as the
//! name that the person gave it, goes by the desktop's number
//! ([`Row::numbers`]).
//!
//! The rows, with where each desktop's zones meet, are the [`Desks`]:
//! what a window server that is started again in its desktop finds as
//! the one before it left it (ADR 0848).

use std::collections::BTreeMap;

use super::zones::Splits;

/// How many desktops a screen has at most.
pub const MOST: usize = 16;

/// What changes of a screen's desktops.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Desk {
    /// A desktop is made after the one that shows, and shows.
    New,
    /// One is made behind the last.
    Append,
    /// The one that shows closes: its windows are on the one before
    /// it, or on the one after for the first, which shows.
    Close,
    /// The one at this place closes, in the same way.
    CloseAt(usize),
    /// The one at the first place goes to the second.
    Carry(usize, usize),
    /// The one after shows, or the one before.
    Step {
        /// Whether the one before.
        back: bool,
    },
    /// The one at this place shows.
    Show(usize),
}

/// Where the desktops of a row are once it changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Moved {
    /// Where they were.
    None,
    /// One was made at this place.
    Made(usize),
    /// The one at this place closed.
    Closed(usize),
    /// The one at the first place is at the second.
    Carried(usize, usize),
}

impl Moved {
    /// Where the desktop that was at `desk` is, or for one that closed
    /// the desktop that has its windows: the one before it, or the one
    /// after for the first.
    pub fn now(self, desk: usize) -> usize {
        match self {
            Moved::Made(made) if desk >= made => desk + 1,
            Moved::Closed(closed) if desk > closed || (desk == closed && closed > 0) => desk - 1,
            Moved::Carried(from, to) if desk == from => to,
            Moved::Carried(from, to) if from < desk && desk <= to => desk - 1,
            Moved::Carried(from, to) if to <= desk && desk < from => desk + 1,
            _ => desk,
        }
    }

    /// Where the desktop that was at `desk` is, if it is there still.
    pub fn stays(self, desk: usize) -> Option<usize> {
        (self != Moved::Closed(desk)).then(|| self.now(desk))
    }
}

/// The desktops of every screen.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Desks {
    /// Each screen's desktops, by the screen's name. A screen with no
    /// entry has the one desktop, and one that went keeps its entry
    /// for when it is there again.
    pub rows: BTreeMap<String, Row>,
    /// Where the zones meet of a screen's desktop, by the screen's
    /// name and the desktop's place: in the middle with no entry.
    pub splits: BTreeMap<(String, usize), Splits>,
    /// What the person calls a screen's desktops, by the screen's name and
    /// the desktop's number ([`Row::numbers`]), as desktopd says it: it
    /// says so again to a window server that is started again.
    pub names: BTreeMap<(String, u32), String>,
}

/// A screen's desktops: which there are, and which shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row {
    /// Their numbers in their order, and 0 behind the last.
    numbers: [u32; MOST],
    count: usize,
    shown: usize,
    /// The number of the next that is made.
    next: u32,
}

impl Default for Row {
    fn default() -> Row {
        let mut numbers = [0; MOST];
        numbers[0] = 1;
        Row { numbers, count: 1, shown: 0, next: 2 }
    }
}

impl Desks {
    /// The desktops of the screen named `screen`.
    pub fn row(&self, screen: &str) -> Row {
        self.rows.get(screen).copied().unwrap_or_default()
    }

    /// What the desktop at `desk` of the screen named `screen` is called:
    /// the person's name for it, or its place, counted from 1.
    pub fn name(&self, screen: &str, desk: usize) -> String {
        let number = self.row(screen).numbers().get(desk).copied();
        let named = number.and_then(|number| self.names.get(&(screen.to_owned(), number)));
        named.cloned().unwrap_or_else(|| format!("Desktop {}", desk + 1))
    }

    /// Calls the desktop at `desk` of the screen named `screen` by `name`,
    /// or by its place for an empty one. A desktop that is not there gets
    /// no name.
    pub fn call(&mut self, screen: &str, desk: usize, name: &str) {
        let Some(&number) = self.row(screen).numbers().get(desk) else { return };
        let its = (screen.to_owned(), number);
        if name.is_empty() {
            self.names.remove(&its);
        } else {
            self.names.insert(its, name.to_owned());
        }
    }

    /// The desktops of the screen named `screen` are those of `row`, which
    /// are where `moved` says. What there is of each goes with it, and what
    /// there was of a closed one is let go of.
    pub fn follow(&mut self, screen: &str, row: Row, moved: Moved) {
        self.rows.insert(screen.to_owned(), row);
        let splits = core::mem::take(&mut self.splits).into_iter();
        let kept = splits.filter_map(|((name, desk), splits)| {
            let desk = if name == screen { moved.stays(desk)? } else { desk };
            Some(((name, desk), splits))
        });
        self.splits = kept.collect();
        self.names.retain(|(name, number), _| name != screen || row.numbers().contains(number));
    }
}

impl Row {
    /// The place of the desktop that shows.
    pub fn shown(self) -> usize {
        self.shown
    }

    /// How many desktops there are.
    pub fn count(self) -> usize {
        self.count
    }

    /// The desktops' numbers in their order: each has one of its own that
    /// it keeps wherever it goes in the row, and none is 0.
    pub fn numbers(&self) -> &[u32] {
        &self.numbers[..self.count]
    }

    /// The place of the desktop of the number `number`, if the row has it
    /// still.
    pub fn place_of(&self, number: u32) -> Option<usize> {
        self.numbers().iter().position(|other| *other == number)
    }

    /// A row of `count` desktops of which the one at `shown` shows, if
    /// a screen can have such a row.
    pub fn of(count: usize, shown: usize) -> Option<Row> {
        let numbers: Vec<u32> = (1..).take(count.min(MOST + 1)).collect();
        Row::numbered(&numbers, shown)
    }

    /// A row of the desktops of `numbers`, of which the one at `shown`
    /// shows, if a screen can have such a row.
    pub fn numbered(numbers: &[u32], shown: usize) -> Option<Row> {
        let count = numbers.len();
        let next = numbers.iter().max()?.checked_add(1)?;
        let own = |(at, number): (usize, &u32)| *number > 0 && !numbers[..at].contains(number);
        if count > MOST || shown >= count || !numbers.iter().enumerate().all(own) {
            return None;
        }
        let mut row = Row { numbers: [0; MOST], count, shown, next };
        row.numbers[..count].copy_from_slice(numbers);
        Some(row)
    }

    /// Changes as `change` says. Returns where the desktops are then, or
    /// `None` if nothing changed: the row is full or at its end, the only
    /// desktop would close, or the row has no such desktop.
    pub fn change(&mut self, change: Desk) -> Option<Moved> {
        match change {
            Desk::New => {
                let made = self.make(self.shown + 1)?;
                self.shown += 1;
                Some(made)
            }
            Desk::Append => self.make(self.count),
            Desk::Close => self.close(self.shown),
            Desk::CloseAt(desk) => self.close(desk),
            Desk::Carry(from, to) => self.carry(from, to),
            Desk::Step { back } => {
                self.show(if back { self.shown.checked_sub(1)? } else { self.shown + 1 })
            }
            Desk::Show(desk) => self.show(desk),
        }
    }

    /// Makes a desktop at the place `at`, up to one behind the last.
    fn make(&mut self, at: usize) -> Option<Moved> {
        if self.count == MOST {
            return None;
        }
        self.numbers.copy_within(at..self.count, at + 1);
        self.numbers[at] = self.next;
        // No person makes as many as there are numbers.
        self.next = self.next.wrapping_add(1).max(1);
        self.count += 1;
        Some(Moved::Made(at))
    }

    /// Closes the desktop at `desk`.
    fn close(&mut self, desk: usize) -> Option<Moved> {
        if self.count == 1 || desk >= self.count {
            return None;
        }
        self.numbers.copy_within(desk + 1..self.count, desk);
        self.count -= 1;
        self.numbers[self.count] = 0;
        let moved = Moved::Closed(desk);
        self.shown = moved.now(self.shown);
        Some(moved)
    }

    /// Puts the desktop at `from` at the place `to`.
    fn carry(&mut self, from: usize, to: usize) -> Option<Moved> {
        if from == to || from.max(to) >= self.count {
            return None;
        }
        if from < to {
            self.numbers[from..=to].rotate_left(1);
        } else {
            self.numbers[to..=from].rotate_right(1);
        }
        let moved = Moved::Carried(from, to);
        self.shown = moved.now(self.shown);
        Some(moved)
    }

    /// Shows the desktop at `desk`.
    fn show(&mut self, desk: usize) -> Option<Moved> {
        if desk == self.shown || desk >= self.count {
            return None;
        }
        self.shown = desk;
        Some(Moved::None)
    }

    /// The desktop nearest to the one at `desk` that the row has.
    pub fn nearest(self, desk: usize) -> usize {
        desk.min(self.count - 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A row of three of which the first shows.
    fn three() -> Row {
        Row::of(3, 0).unwrap()
    }

    #[test]
    fn a_row_starts_with_one_desktop_and_grows_after_the_one_that_shows() {
        let mut row = Row::default();
        assert_eq!((row.count(), row.shown()), (1, 0));
        assert_eq!(row.change(Desk::New), Some(Moved::Made(1)));
        assert_eq!(row.change(Desk::Step { back: true }), Some(Moved::None));
        // Between the first and what was the second.
        let made = row.change(Desk::New).unwrap();
        assert_eq!((row.count(), row.shown(), row.numbers()), (3, 1, &[1, 3, 2][..]));
        assert_eq!([0, 1, 2].map(|desk| made.now(desk)), [0, 2, 3]);
    }

    #[test]
    fn one_behind_the_last_leaves_what_shows() {
        let mut row = three();
        assert_eq!(row.change(Desk::Append), Some(Moved::Made(3)));
        assert_eq!((row.count(), row.shown(), row.numbers()), (4, 0, &[1, 2, 3, 4][..]));
    }

    #[test]
    fn a_row_is_full_at_the_most() {
        let mut row = Row::default();
        for place in 1..MOST {
            assert_eq!(row.change(Desk::New), Some(Moved::Made(place)));
        }
        assert_eq!((row.change(Desk::New), row.change(Desk::Append)), (None, None));
        assert_eq!((row.count(), row.shown()), (MOST, MOST - 1));
    }

    #[test]
    fn a_step_stops_at_the_row_s_ends() {
        let (on, back) = (Desk::Step { back: false }, Desk::Step { back: true });
        let mut row = Row::default();
        assert_eq!((row.change(on), row.change(back)), (None, None));
        row.change(Desk::New);
        assert_eq!(row.change(on), None);
        assert_eq!(row.change(back), Some(Moved::None));
        assert_eq!((row.change(back), row.shown()), (None, 0));
        assert_eq!((row.change(on), row.shown()), (Some(Moved::None), 1));
    }

    #[test]
    fn one_is_shown_by_its_place_if_the_row_has_it() {
        let mut row = three();
        assert_eq!((row.change(Desk::Show(2)), row.shown()), (Some(Moved::None), 2));
        assert_eq!((row.change(Desk::Show(2)), row.change(Desk::Show(3))), (None, None));
    }

    #[test]
    fn closing_shows_the_one_before_and_its_windows_go_there() {
        let mut row = Row::of(3, 2).unwrap();
        let closed = row.change(Desk::Close).unwrap();
        assert_eq!((row.count(), row.shown(), row.numbers()), (2, 1, &[1, 2][..]));
        assert_eq!([0, 1, 2].map(|desk| closed.now(desk)), [0, 1, 1]);
        assert_eq!([0, 1, 2].map(|desk| closed.stays(desk)), [Some(0), Some(1), None]);
        row.change(Desk::Step { back: true });
        // The first closes: what was the second is the first.
        let closed = row.change(Desk::Close).unwrap();
        assert_eq!((row.count(), row.shown(), row.numbers()), (1, 0, &[2][..]));
        assert_eq!([0, 1].map(|desk| closed.now(desk)), [0, 0]);
        assert_eq!(row.change(Desk::Close), None);
    }

    #[test]
    fn one_that_does_not_show_closes_under_the_one_that_does() {
        let mut row = Row::of(3, 2).unwrap();
        assert_eq!(row.change(Desk::CloseAt(0)), Some(Moved::Closed(0)));
        assert_eq!((row.shown(), row.numbers()), (1, &[2, 3][..]));
        assert_eq!(row.change(Desk::CloseAt(2)), None);
        // A number that was given is not given again.
        row.change(Desk::CloseAt(1));
        row.change(Desk::Append);
        assert_eq!(row.numbers(), [2, 4]);
    }

    #[test]
    fn one_goes_elsewhere_and_the_others_close_up() {
        let mut row = Row::of(4, 1).unwrap();
        let on = row.change(Desk::Carry(0, 2)).unwrap();
        assert_eq!((row.shown(), row.numbers()), (0, &[2, 3, 1, 4][..]));
        assert_eq!([0, 1, 2, 3].map(|desk| on.now(desk)), [2, 0, 1, 3]);
        let back = row.change(Desk::Carry(3, 0)).unwrap();
        assert_eq!((row.shown(), row.numbers()), (1, &[4, 2, 3, 1][..]));
        assert_eq!([0, 1, 2, 3].map(|desk| back.stays(desk)), [Some(1), Some(2), Some(3), Some(0)]);
        assert_eq!((row.change(Desk::Carry(1, 1)), row.change(Desk::Carry(0, 4))), (None, None));
    }

    #[test]
    fn a_name_and_the_splits_stay_with_their_desktop() {
        let mut desks = Desks::default();
        let mut row = Row::of(3, 0).unwrap();
        desks.rows.insert("One".to_owned(), row);
        let split = Splits::of_shares([20000, 32768, 32768]).unwrap();
        for screen in ["One", "Two"] {
            desks.splits.insert((screen.to_owned(), 2), split);
        }
        desks.call("One", 2, "Work");
        desks.call("One", 3, "There is none");
        assert_eq!([0, 2].map(|desk| desks.name("One", desk)), ["Desktop 1", "Work"]);
        let moved = row.change(Desk::Carry(2, 0)).unwrap();
        desks.follow("One", row, moved);
        assert_eq!([0, 1].map(|desk| desks.name("One", desk)), ["Work", "Desktop 2"]);
        let places: Vec<_> = desks.splits.keys().map(|(name, desk)| (&name[..], *desk)).collect();
        assert_eq!(places, [("One", 0), ("Two", 2)]);
        let moved = row.change(Desk::CloseAt(0)).unwrap();
        desks.follow("One", row, moved);
        assert_eq!((desks.names.len(), desks.splits.len()), (0, 1));
        desks.call("One", 0, "Music");
        desks.call("One", 0, "");
        assert_eq!(desks.name("One", 0), "Desktop 1");
    }

    #[test]
    fn a_row_is_made_of_one_to_sixteen_desktops_one_of_which_shows() {
        let row = three();
        assert_eq!((row.count(), row.shown()), (3, 0));
        assert_eq!(Row::of(1, 0), Some(Row::default()));
        assert!(Row::of(MOST, MOST - 1).is_some());
        for (count, shown) in [(0, 0), (3, 3), (MOST + 1, 0), (usize::MAX, 0), (1, usize::MAX)] {
            assert_eq!(Row::of(count, shown), None, "{count} {shown}");
        }
        for numbers in [&[1, 1][..], &[0], &[1, u32::MAX]] {
            assert_eq!(Row::numbered(numbers, 0), None, "{numbers:?}");
        }
    }

    #[test]
    fn the_nearest_desktop_is_the_last_for_one_past_the_end() {
        let row = Row::of(2, 0).unwrap();
        assert_eq!([0, 1, 5].map(|desk| row.nearest(desk)), [0, 1, 1]);
    }
}
