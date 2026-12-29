// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The results: best times and counts, the pictures found, today's boards
//! and the last games. A game played with help is counted apart and never
//! enters a best list.
//!
//! A game counts once, when it is first won or lost. One that goes on after
//! a loss has been counted as lost, and can still win its picture. A board
//! started again counts for nothing, but a day's clears its day.

use dukui::prelude::*;
use dukui::time::Date;
use serde::{Deserialize, Serialize};

use crate::pictures;
use crate::preferences::BoardSize;
use crate::rules::seen::Seen;
use crate::rules::{Kind, Size, Status};

/// The entries of a best list.
pub(super) const BEST_MOST: usize = 10;
/// The days of today's board that are kept.
const DAYS_MOST: i64 = 60;
/// The last games that are kept.
const LAST_MOST: usize = 20;
/// The lists there are: three sizes of two kinds.
const LISTS_MOST: usize = 6;

/// A time in a best list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Best {
    /// The time in milliseconds.
    pub ms: u32,
    /// The day it was played.
    pub day: Date,
}

/// What is counted of a size and kind.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Counts {
    /// The games that ended.
    pub played: u32,
    /// Those that were won.
    pub won: u32,
}

impl Counts {
    fn add(&mut self, won: bool) {
        self.played = self.played.saturating_add(1);
        self.won = self.won.saturating_add(u32::from(won));
    }
}

/// The best times and the counts of one size and kind.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct List {
    /// The size, which is none of one's own.
    pub size: BoardSize,
    /// The kind.
    pub kind: Kind,
    /// The games that ended.
    pub played: u32,
    /// Those that were won.
    pub won: u32,
    /// The best first.
    pub best: Vec<Best>,
}

/// Today's board of one day that was cleared.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Day {
    /// Which day's.
    pub day: Date,
    /// The best time in milliseconds, unless it was only cleared with help
    /// or after a loss.
    pub ms: Option<u32>,
}

/// A picture that was found.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Found {
    /// Its number, from 0.
    pub picture: u8,
    /// Whether it lay under a day's board, which frames it in gold.
    pub gold: bool,
}

/// One of the last games.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Played {
    /// When.
    pub day: Date,
    /// The board's size.
    pub size: BoardSize,
    /// Its kind.
    pub kind: Kind,
    /// Whether it was won.
    pub won: bool,
    /// The time in milliseconds.
    pub ms: u32,
    /// Whether it was played with help.
    pub helped: bool,
}

/// What a game that ended brought that is new.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Recorded {
    /// The best time before this game with its size and kind.
    pub before: Option<u32>,
    /// Whether this game is the best now.
    pub best: bool,
    /// Whether its picture was found for the first time.
    pub new_picture: bool,
}

/// Everything that is kept of the games that ended.
#[derive(Stored, Clone, Debug, Default, PartialEq, Eq)]
#[stored(name = "results", at_most = 256 << 10, yesterday, check = Results::is_sound)]
pub struct Results {
    /// The lists of the sizes and kinds that were played.
    pub lists: Vec<List>,
    /// The counts of boards of one's own sizes.
    pub yours: Counts,
    /// The games played with help.
    pub helped: Counts,
    /// The time of all counted games together, in milliseconds.
    pub played_ms: u64,
    /// The pictures found, the first found first.
    pub pictures: Vec<Found>,
    /// Today's boards that were cleared, the oldest first.
    pub days: Vec<Day>,
    /// The last games, the newest first.
    pub last: Vec<Played>,
}

/// The size of `size` as the lists name it.
fn named(size: Size) -> BoardSize {
    match size {
        Size::Small => BoardSize::Small,
        Size::Medium => BoardSize::Medium,
        Size::Large => BoardSize::Large,
        Size::Custom { .. } => BoardSize::Yours,
    }
}

impl Results {
    /// The list of `size` and `kind`, if one was played.
    #[must_use]
    pub fn list(&self, size: BoardSize, kind: Kind) -> Option<&List> {
        self.lists.iter().find(|list| (list.size, list.kind) == (size, kind))
    }

    /// The best times of `size` and `kind`, the best first.
    #[must_use]
    pub fn best(&self, size: BoardSize, kind: Kind) -> &[Best] {
        self.list(size, kind).map_or(&[], |list| &list.best)
    }

    /// The counts of `size` and `kind`. Sizes of one's own are counted
    /// together.
    #[must_use]
    pub fn counts(&self, size: BoardSize, kind: Kind) -> Counts {
        if size == BoardSize::Yours {
            return self.yours;
        }
        let counts = |list: &List| Counts { played: list.played, won: list.won };
        self.list(size, kind).map_or_else(Counts::default, counts)
    }

    /// The counts of all games without help.
    #[must_use]
    pub fn all(&self) -> Counts {
        self.lists.iter().fold(self.yours, |sum, list| Counts {
            played: sum.played.saturating_add(list.played),
            won: sum.won.saturating_add(list.won),
        })
    }

    /// Today's board of `day`, if it was cleared.
    #[must_use]
    pub fn day(&self, day: Date) -> Option<&Day> {
        self.days.iter().find(|kept| kept.day == day)
    }

    /// The pictures found, a bit for each, as [`crate::rules::Game::new`]
    /// takes them.
    #[must_use]
    pub fn found(&self) -> u32 {
        self.pictures.iter().fold(0, |bits, found| bits | 1 << found.picture)
    }

    /// Takes a game that was won or lost, on `day`.
    pub fn record(&mut self, seen: &Seen, day: Date) -> Recorded {
        let won = seen.status == Status::Won;
        let new_picture = won && self.find(seen);
        if won {
            self.record_day(seen);
        }
        if seen.went_on || seen.again {
            return Recorded { new_picture, ..Recorded::default() };
        }
        let (size, kind) = (named(seen.size), seen.kind);
        let ms = u32::try_from(seen.played_ms).unwrap_or(u32::MAX);
        self.last.insert(0, Played { day, size, kind, won, ms, helped: seen.helped });
        self.last.truncate(LAST_MOST);
        if seen.helped {
            self.helped.add(won);
            return Recorded { new_picture, ..Recorded::default() };
        }
        self.played_ms = self.played_ms.saturating_add(seen.played_ms);
        if size == BoardSize::Yours {
            self.yours.add(won);
            return Recorded { new_picture, ..Recorded::default() };
        }
        let best = won.then_some(Best { ms, day });
        Recorded { new_picture, ..self.record_time(size, kind, best) }
    }

    /// Counts a game of `size` and `kind`, which was won in the time `best`
    /// if there is one.
    fn record_time(&mut self, size: BoardSize, kind: Kind, best: Option<Best>) -> Recorded {
        let of = |list: &List| (list.size, list.kind) == (size, kind);
        let at = self.lists.iter().position(of).unwrap_or_else(|| {
            self.lists.push(List { size, kind, played: 0, won: 0, best: Vec::new() });
            self.lists.len() - 1
        });
        let list = &mut self.lists[at];
        list.played = list.played.saturating_add(1);
        let before = list.best.first().map(|best| best.ms);
        let Some(new) = best else { return Recorded { before, ..Recorded::default() } };
        list.won = list.won.saturating_add(1);
        // Of equal times the earlier stays ahead.
        let place = list.best.partition_point(|best| best.ms <= new.ms);
        list.best.insert(place, new);
        list.best.truncate(BEST_MOST);
        Recorded { before, best: place == 0, new_picture: false }
    }

    /// Takes the picture of a won board, and answers whether it is new.
    fn find(&mut self, seen: &Seen) -> bool {
        if !seen.gives_picture() || seen.picture >= pictures::COUNT {
            return false;
        }
        let gold = seen.day.is_some();
        match self.pictures.iter_mut().find(|found| found.picture == seen.picture) {
            Some(found) => {
                found.gold |= gold;
                false
            }
            None => {
                self.pictures.push(Found { picture: seen.picture, gold });
                true
            }
        }
    }

    /// Takes note of a day's board that was cleared.
    fn record_day(&mut self, seen: &Seen) {
        let Some(day) = seen.day else { return };
        let ms = u32::try_from(seen.played_ms).unwrap_or(u32::MAX);
        let ms = seen.gives_time().then_some(ms);
        if let Some(kept) = self.days.iter_mut().find(|kept| kept.day == day) {
            kept.ms = [kept.ms, ms].into_iter().flatten().min();
            return;
        }
        let at = self.days.partition_point(|kept| kept.day < day);
        self.days.insert(at, Day { day, ms });
        if let Some(newest) = self.days.last().map(|kept| kept.day) {
            self.days.retain(|kept| kept.day.days_until(newest) < DAYS_MOST);
        }
    }

    /// Whether the lists are within their bounds and hold what games bring:
    /// the file may have been edited.
    pub(super) fn is_sound(&self) -> bool {
        let once = |at: usize, list: &List| {
            self.lists[..at].iter().all(|other| (other.size, other.kind) != (list.size, list.kind))
        };
        let is_list = |(at, list): (usize, &List)| {
            list.size != BoardSize::Yours
                && once(at, list)
                && list.won <= list.played
                && list.best.len() <= BEST_MOST
                && list.best.is_sorted_by_key(|best| best.ms)
        };
        let is_found = |(at, found): (usize, &Found)| {
            found.picture < pictures::COUNT
                && self.pictures[..at].iter().all(|other| other.picture != found.picture)
        };
        self.lists.len() <= LISTS_MOST
            && self.lists.iter().enumerate().all(is_list)
            && self.pictures.iter().enumerate().all(is_found)
            && self.days.len() <= DAYS_MOST as usize
            && self.days.is_sorted_by(|one, next| one.day < next.day)
            && self.last.len() <= LAST_MOST
    }
}
