// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The results: the counts of each solitaire with its choices, the runs of
//! wins, today's deals and the last games. A game played with help is
//! counted apart and changes none of the others.

use dukui::prelude::*;
use serde::{Deserialize, Serialize};

use crate::rules::{Choice, FREECELL_DEALS, KINDS, Kind};

/// The days of today's deal that are kept.
const DAYS_MOST: i64 = 60;
/// The last games that are kept of each solitaire.
pub const LAST_MOST: usize = 20;
/// The choices there are: eight of Klondike, three each of Spider, FreeCell
/// and Pyramid, and two of TriPeaks.
const TALLIES_MOST: usize = 19;
/// The FreeCell deals that are remembered as won.
const DEALS_MOST: usize = 5_000;

/// The counts of one solitaire with its choices.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tally {
    /// The solitaire and its choices.
    pub choice: Choice,
    /// The games played.
    pub played: u32,
    /// Those of them that were won.
    pub won: u32,
    /// The time of the fastest win, in milliseconds.
    pub fastest_ms: Option<u64>,
    /// The moves of the shortest win.
    pub fewest: Option<u32>,
}

/// The wins of a solitaire one after another.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Streak {
    /// The solitaire.
    pub kind: Kind,
    /// Those up to the last game.
    pub now: u32,
    /// The most there were.
    pub best: u32,
}

/// One of the last games.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Last {
    /// The solitaire.
    pub kind: Kind,
    /// Whether it was won.
    pub won: bool,
}

/// Today's deal of one day.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Day {
    /// Which day's.
    pub day: Date,
    /// Whether it was won, with help or without.
    pub won: bool,
}

/// The games of a solitaire that were played with help.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Helped {
    /// The solitaire.
    pub kind: Kind,
    /// How many.
    pub games: u32,
}

/// A game that ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ended {
    /// The solitaire and its choices.
    pub choice: Choice,
    /// The deal's number.
    pub number: u64,
    /// Whether it was won. One that was given up was not.
    pub won: bool,
    /// The moves made.
    pub moves: u32,
    /// The time, in milliseconds.
    pub played_ms: u64,
    /// Whether it was played with help.
    pub helped: bool,
    /// The day whose deal it was.
    pub day: Option<Date>,
}

/// What a won game brought that is new.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Recorded {
    /// The time of the fastest win before it, in milliseconds.
    pub fastest_ms: Option<u64>,
    /// The moves of the shortest win before it.
    pub fewest: Option<u32>,
    /// Whether it was faster than all before it.
    pub is_fastest: bool,
    /// Whether it took fewer moves than all before it.
    pub is_shortest: bool,
}

/// Everything that is kept of the games that ended.
#[derive(Stored, Clone, Debug, Default, PartialEq, Eq)]
#[stored(name = "results", at_most = 256 << 10, yesterday, check = Results::is_sound)]
pub struct Results {
    /// The counts of the choices that were played.
    pub tallies: Vec<Tally>,
    /// The runs of wins.
    pub streaks: Vec<Streak>,
    /// The last games, the newest first.
    pub last: Vec<Last>,
    /// Today's deals, the oldest first.
    pub days: Vec<Day>,
    /// The numbers of the FreeCell deals that were won, the lowest first.
    pub deals_won: Vec<u32>,
    /// The games played with help.
    pub helped: Vec<Helped>,
}

impl Results {
    /// The counts of `choice`, if it was ever played.
    #[must_use]
    pub fn tally(&self, choice: Choice) -> Option<&Tally> {
        self.tallies.iter().find(|tally| tally.choice == choice)
    }

    /// The games of `kind` that were played and won, with all its choices.
    #[must_use]
    pub fn counts(&self, kind: Kind) -> (u32, u32) {
        let of = self.tallies.iter().filter(|tally| tally.choice.kind() == kind);
        of.fold((0, 0), |(played, won), tally| {
            (tally.played.saturating_add(played), tally.won.saturating_add(won))
        })
    }

    /// The runs of wins of `kind`.
    #[must_use]
    pub fn streak(&self, kind: Kind) -> Streak {
        let of = self.streaks.iter().find(|streak| streak.kind == kind);
        of.copied().unwrap_or(Streak { kind, now: 0, best: 0 })
    }

    /// Whether each of the last games of `kind` was won, the newest first.
    pub fn last(&self, kind: Kind) -> impl Iterator<Item = bool> {
        self.last.iter().filter(move |last| last.kind == kind).map(|last| last.won)
    }

    /// Today's deal of `day`, if it was played.
    #[must_use]
    pub fn day(&self, day: Date) -> Option<&Day> {
        self.days.iter().find(|kept| kept.day == day)
    }

    /// The games of `kind` that were played with help.
    #[must_use]
    pub fn helped(&self, kind: Kind) -> u32 {
        self.helped.iter().find(|helped| helped.kind == kind).map_or(0, |helped| helped.games)
    }

    /// Whether the FreeCell deal of `number` was won without help.
    #[must_use]
    pub fn is_won(&self, number: u32) -> bool {
        self.deals_won.binary_search(&number).is_ok()
    }

    /// Takes a game that ended.
    pub fn record(&mut self, ended: &Ended) -> Recorded {
        let kind = ended.choice.kind();
        if let Some(day) = ended.day {
            self.record_day(day, ended.won);
        }
        if ended.helped {
            match self.helped.iter_mut().find(|helped| helped.kind == kind) {
                Some(helped) => helped.games = helped.games.saturating_add(1),
                None => self.helped.push(Helped { kind, games: 1 }),
            }
            return Recorded::default();
        }
        self.last.insert(0, Last { kind, won: ended.won });
        let mut kept = 0;
        self.last.retain(|last| {
            kept += usize::from(last.kind == kind);
            last.kind != kind || kept <= LAST_MOST
        });
        let mut streak = self.streak(kind);
        streak.now = if ended.won { streak.now.saturating_add(1) } else { 0 };
        streak.best = streak.best.max(streak.now);
        self.streaks.retain(|streak| streak.kind != kind);
        self.streaks.push(streak);
        if ended.won
            && kind == Kind::FreeCell
            && let Ok(number) = u32::try_from(ended.number)
            && let Err(at) = self.deals_won.binary_search(&number)
            && self.deals_won.len() < DEALS_MOST
        {
            self.deals_won.insert(at, number);
        }
        self.count(ended)
    }

    fn count(&mut self, ended: &Ended) -> Recorded {
        let choice = ended.choice;
        let at =
            self.tallies.iter().position(|tally| tally.choice == choice).unwrap_or_else(|| {
                self.tallies.push(Tally {
                    choice,
                    played: 0,
                    won: 0,
                    fastest_ms: None,
                    fewest: None,
                });
                self.tallies.len() - 1
            });
        let tally = &mut self.tallies[at];
        let Tally { fastest_ms, fewest, .. } = *tally;
        tally.played = tally.played.saturating_add(1);
        if !ended.won {
            return Recorded { fastest_ms, fewest, ..Recorded::default() };
        }
        tally.won = tally.won.saturating_add(1);
        tally.fastest_ms = Some(fastest_ms.map_or(ended.played_ms, |ms| ms.min(ended.played_ms)));
        tally.fewest = Some(fewest.map_or(ended.moves, |moves| moves.min(ended.moves)));
        Recorded {
            fastest_ms,
            fewest,
            is_fastest: fastest_ms.is_some_and(|ms| ended.played_ms < ms),
            is_shortest: fewest.is_some_and(|moves| ended.moves < moves),
        }
    }

    fn record_day(&mut self, day: Date, won: bool) {
        if let Some(kept) = self.days.iter_mut().find(|kept| kept.day == day) {
            kept.won |= won;
            return;
        }
        let at = self.days.partition_point(|kept| kept.day < day);
        self.days.insert(at, Day { day, won });
        if let Some(newest) = self.days.last().map(|kept| kept.day) {
            self.days.retain(|kept| kept.day.days_until(newest) < DAYS_MOST);
        }
    }

    /// Whether the lists are within their bounds and hold what games bring:
    /// the file may have been edited.
    fn is_sound(&self) -> bool {
        let once = |count: &dyn Fn(Kind) -> usize| KINDS.into_iter().all(|kind| count(kind) <= 1);
        let choices = self.tallies.iter().enumerate().all(|(at, tally)| {
            tally.won <= tally.played
                && self.tallies[..at].iter().all(|other| other.choice != tally.choice)
        });
        let deals = self.deals_won.iter().all(|&deal| (1..=FREECELL_DEALS).contains(&deal.into()));
        self.tallies.len() <= TALLIES_MOST
            && choices
            && once(&|kind| self.streaks.iter().filter(|streak| streak.kind == kind).count())
            && once(&|kind| self.helped.iter().filter(|helped| helped.kind == kind).count())
            && KINDS.into_iter().all(|kind| self.last(kind).count() <= LAST_MOST)
            && self.days.len() <= DAYS_MOST as usize
            && self.days.is_sorted_by(|one, next| one.day < next.day)
            && self.deals_won.len() <= DEALS_MOST
            && self.deals_won.is_sorted_by(|one, next| one < next)
            && deals
    }
}
