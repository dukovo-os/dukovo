// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What Suit Yourself keeps between runs: `stats.json` with each game's
//! statistics and the choices last made in the menu, and `game.json` with
//! the game under way.
//!
//! Both types are saved through `game-kit`'s `Store`, which merges the file
//! it finds into what is saved. Two copies of the game keep the larger
//! counts and the better bests of the statistics, and of the two saved
//! games the one saved last.

use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};

use game_kit::scores::Records as Mergeable;
use serde::{Deserialize, Serialize};

use crate::cards::SuitCount;
use crate::klondike::{Draw, Options, Scoring};
use crate::look::Back;
use crate::rules::Move;
use crate::session::{Deal, Kind};

/// The name of the statistics file in the game's own folder.
pub const STATS_FILE: &str = "stats.json";
/// The name of the saved game's file in the game's own folder.
pub const GAME_FILE: &str = "game.json";

/// How one game with one set of choices went.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct Stat {
    /// Games started and moved in.
    pub played: u32,
    /// Games won.
    pub won: u32,
    /// Wins in a row up to now.
    pub streak: u32,
    /// The most wins in a row.
    pub longest: u32,
    /// The shortest winning time, in seconds.
    pub best_time: Option<u32>,
    /// The fewest moves of a win.
    pub fewest_moves: Option<u32>,
}

impl Stat {
    /// The share of games won, in whole percent.
    #[must_use]
    pub fn win_rate(&self) -> u32 {
        (self.won * 100).checked_div(self.played).unwrap_or(0)
    }
}

/// What a win beat.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Beaten {
    /// Whether the time is the shortest.
    pub time: bool,
    /// Whether the move count is the fewest.
    pub moves: bool,
}

/// The choices last made in the menu.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct Choices {
    /// The game the menu opens on.
    pub game: Kind,
    /// Klondike: one card or three.
    pub draw: Draw,
    /// Klondike: whether only deals that can be won are dealt.
    pub winnable: bool,
    /// Klondike: the standard score or none.
    pub scoring: Scoring,
    /// Spider: the suits.
    pub suits: SuitCount,
    /// FreeCell: how many cells, 2 to 4.
    pub cells: u8,
    /// FreeCell: the deal number to play next, or a random one.
    pub number: Option<u32>,
    /// Clock: whether it plays itself.
    pub auto: bool,
    /// The card back.
    pub back: Back,
    /// Whether the four suits have four colors.
    pub four_colour: bool,
    /// Whether moves slide.
    pub animations: bool,
}

impl Default for Choices {
    fn default() -> Choices {
        Choices {
            game: Kind::Klondike,
            draw: Draw::Three,
            winnable: true,
            scoring: Scoring::Standard,
            suits: SuitCount::One,
            cells: 4,
            number: None,
            auto: false,
            back: Back::Tide,
            four_colour: false,
            animations: true,
        }
    }
}

impl Choices {
    /// The Klondike options the choices name.
    #[must_use]
    pub fn klondike(&self) -> Options {
        Options { draw: self.draw, scoring: self.scoring }
    }

    /// The deal a game of the chosen kind would be with `seed`; a FreeCell
    /// game is the chosen number when there is one, else a number from
    /// `seed`.
    #[must_use]
    pub fn deal(&self, seed: u64) -> Deal {
        match self.game {
            Kind::Klondike => Deal::Klondike { seed, options: self.klondike() },
            Kind::Spider => Deal::Spider { seed, suits: self.suits },
            Kind::FreeCell => Deal::FreeCell {
                number: self.number.unwrap_or_else(|| {
                    crate::freecell::FIRST_DEAL
                        + u32::try_from(seed % u64::from(crate::freecell::LAST_DEAL))
                            .unwrap_or_default()
                }),
                cells: self.cells,
            },
            Kind::Clock => Deal::Clock { seed },
        }
    }

    /// The statistics key of the chosen game.
    #[must_use]
    pub fn stat_key(&self) -> String {
        self.deal(1).stat_key()
    }
}

/// Everything `stats.json` keeps.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct Records {
    stats: BTreeMap<String, Stat>,
    /// The menu's last choices.
    pub last: Choices,
}

impl Records {
    /// The statistics under `key`, all zero for a game never played.
    #[must_use]
    pub fn stat(&self, key: &str) -> Stat {
        self.stats.get(key).copied().unwrap_or_default()
    }

    /// Notes that a game under `key` has its first move.
    pub fn note_started(&mut self, key: &str) {
        self.stats.entry(key.to_owned()).or_default().played += 1;
    }

    /// Notes that a game under `key` that had moves ended without a win,
    /// which ends the streak.
    pub fn note_lost(&mut self, key: &str) {
        self.stats.entry(key.to_owned()).or_default().streak = 0;
    }

    /// Notes a win under `key` in `seconds` and `moves`; what it beat.
    pub fn note_won(&mut self, key: &str, seconds: u32, moves: u32) -> Beaten {
        let stat = self.stats.entry(key.to_owned()).or_default();
        stat.won += 1;
        stat.streak += 1;
        stat.longest = stat.longest.max(stat.streak);
        let time = stat.best_time.is_none_or(|best| seconds < best);
        let fewer = stat.fewest_moves.is_none_or(|best| moves < best);
        if time {
            stat.best_time = Some(seconds);
        }
        if fewer {
            stat.fewest_moves = Some(moves);
        }
        Beaten { time, moves: fewer }
    }
}

impl Mergeable for Records {
    fn merge(&mut self, other: Records) {
        for (key, theirs) in other.stats {
            let ours = self.stats.entry(key).or_default();
            let ahead = theirs.played > ours.played;
            ours.played = ours.played.max(theirs.played);
            ours.won = ours.won.max(theirs.won);
            ours.longest = ours.longest.max(theirs.longest);
            if ahead {
                ours.streak = theirs.streak;
            }
            ours.best_time = better(ours.best_time, theirs.best_time);
            ours.fewest_moves = better(ours.fewest_moves, theirs.fewest_moves);
        }
    }
}

/// The smaller of two bests, where `None` is no best yet.
fn better(ours: Option<u32>, theirs: Option<u32>) -> Option<u32> {
    match (ours, theirs) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

/// A game under way, as `game.json` keeps it.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Game {
    /// How it was dealt.
    pub deal: Deal,
    /// The moves made, the first first.
    pub done: Vec<Move>,
    /// The moves that redo would do, the next first.
    pub undone: Vec<Move>,
    /// The seconds played so far.
    pub seconds: u32,
}

/// What `game.json` keeps: the game under way, if there is one.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct Saved {
    /// The game under way.
    pub game: Option<Game>,
    /// When it was saved, in seconds since 1970, so that of two copies
    /// the one saved last wins.
    pub at: u64,
}

impl Saved {
    /// `game` saved now, or an empty file for no game.
    #[must_use]
    pub fn now(game: Option<Game>) -> Saved {
        let at = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs());
        Saved { game, at }
    }
}

impl Mergeable for Saved {
    fn merge(&mut self, other: Saved) {
        if other.at > self.at {
            *self = other;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use game_kit::scores::Store;

    use super::*;

    fn folder(name: &str) -> PathBuf {
        let path =
            std::env::temp_dir().join(format!("suits-records-{}-{name}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn a_new_player_has_played_nothing_and_has_a_rate_of_zero() {
        let records = Records::default();
        assert_eq!(records.stat("klondike-draw3-standard"), Stat::default());
        assert_eq!(Stat::default().win_rate(), 0);
        assert_eq!(records.last.game, Kind::Klondike);
        assert!(records.last.winnable && records.last.animations);
    }

    #[test]
    fn a_win_adds_to_the_streak_and_a_game_ended_without_one_ends_it() {
        let mut records = Records::default();
        for _ in 0..3 {
            records.note_started("clock");
            records.note_won("clock", 60, 40);
        }
        assert_eq!(records.stat("clock").streak, 3);
        records.note_started("clock");
        records.note_lost("clock");
        let stat = records.stat("clock");
        assert_eq!((stat.played, stat.won, stat.streak, stat.longest), (4, 3, 0, 3));
        assert_eq!(stat.win_rate(), 75);
    }

    #[test]
    fn a_win_says_what_it_beat_and_a_slower_one_beats_nothing() {
        let mut records = Records::default();
        records.note_started("a");
        assert_eq!(records.note_won("a", 100, 50), Beaten { time: true, moves: true });
        records.note_started("a");
        assert_eq!(records.note_won("a", 120, 40), Beaten { time: false, moves: true });
        records.note_started("a");
        assert_eq!(records.note_won("a", 90, 60), Beaten { time: true, moves: false });
        let stat = records.stat("a");
        assert_eq!((stat.best_time, stat.fewest_moves), (Some(90), Some(40)));
    }

    #[test]
    fn each_game_and_choice_has_statistics_of_its_own() {
        let mut records = Records::default();
        records.note_started("spider-1");
        assert_eq!(records.stat("spider-1").played, 1);
        assert_eq!(records.stat("spider-2").played, 0);
        let mut choices = Choices::default();
        assert_eq!(choices.stat_key(), "klondike-draw3-standard");
        choices.draw = Draw::One;
        assert_eq!(choices.stat_key(), "klondike-draw1-standard");
    }

    #[test]
    fn merging_keeps_the_larger_counts_the_better_bests_and_our_choices() {
        let mut ours = Records::default();
        ours.note_started("a");
        ours.note_won("a", 100, 50);
        ours.last.back = Back::Slate;
        let mut theirs = Records::default();
        for _ in 0..3 {
            theirs.note_started("a");
            theirs.note_won("a", 150, 30);
        }
        theirs.note_started("b");
        theirs.last.back = Back::Ember;
        ours.merge(theirs);
        let a = ours.stat("a");
        assert_eq!((a.played, a.won, a.longest, a.streak), (3, 3, 3, 3));
        assert_eq!((a.best_time, a.fewest_moves), (Some(100), Some(30)));
        assert_eq!(ours.stat("b").played, 1);
        assert_eq!(ours.last.back, Back::Slate);
    }

    #[test]
    fn the_saved_game_that_was_saved_last_wins_a_merge() {
        let deal = Deal::Clock { seed: 1 };
        let game = |seconds| Game { deal, done: Vec::new(), undone: Vec::new(), seconds };
        let mut older = Saved { game: Some(game(5)), at: 10 };
        older.merge(Saved { game: Some(game(9)), at: 20 });
        assert_eq!(older.game.unwrap().seconds, 9);
        let mut newer = Saved { game: None, at: 30 };
        newer.merge(Saved { game: Some(game(9)), at: 20 });
        assert!(newer.game.is_none());
    }

    #[test]
    fn statistics_and_a_game_survive_a_save_and_a_load_through_the_store() {
        let folder = folder("round-trip");
        let mut records = Records::default();
        records.note_started("clock");
        records.note_won("clock", 70, 44);
        records.last.game = Kind::Spider;
        let store = Store::at(&folder, STATS_FILE);
        assert!(store.save(&mut records).unwrap().is_none());
        assert_eq!(store.load::<Records>().unwrap().records, records);
        let game = Game {
            deal: Deal::Clock { seed: 4 },
            done: vec![Move::Turn],
            undone: Vec::new(),
            seconds: 3,
        };
        let mut saved = Saved::now(Some(game));
        let store = Store::at(&folder, GAME_FILE);
        store.save(&mut saved).unwrap();
        assert_eq!(store.load::<Saved>().unwrap().records, saved);
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_file_that_is_not_statistics_is_set_aside() {
        let folder = folder("bad");
        fs::write(folder.join(STATS_FILE), "not json").unwrap();
        let loaded = Store::at(&folder, STATS_FILE).load::<Records>().unwrap();
        assert_eq!(loaded.records, Records::default());
        assert!(loaded.set_aside.unwrap().ends_with("stats.json.bad"));
        fs::remove_dir_all(&folder).unwrap();
    }
}
