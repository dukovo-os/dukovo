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
//!
//! Files an older version wrote still load. A menu that last chose a game
//! the program no longer has opens on Klondike, the statistics of such a
//! game stay in the file untouched, fields the program does not know are
//! ignored, and a saved game of such a game reads as no saved game: none
//! of these sets the file aside as unreadable.

use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};

use game_kit::scores::Records as Mergeable;
use serde::de::value::StrDeserializer;
use serde::de::{IgnoredAny, IntoDeserializer};
use serde::{Deserialize, Deserializer, Serialize};

use crate::cards::SuitCount;
use crate::klondike::{Draw, Options, Scoring};
use crate::look::Back;
use crate::pyramid::Passes;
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
    #[serde(deserialize_with = "kind_or_klondike")]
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
    /// TriPeaks: whether king and ace are neighbors.
    pub wrap: bool,
    /// Pyramid: how many times the stock is gone through.
    pub passes: Passes,
    /// The card back.
    pub back: Back,
    /// Whether the four suits have four colors. Files written before
    /// the name was spelled the American way keep the old key.
    #[serde(alias = "four_colour")]
    pub four_color: bool,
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
            wrap: true,
            passes: Passes::Three,
            back: Back::Tide,
            four_color: false,
            animations: true,
        }
    }
}

/// Reads the game a menu last chose, and Klondike for a name of a game
/// that is gone.
fn kind_or_klondike<'de, D: Deserializer<'de>>(reader: D) -> Result<Kind, D::Error> {
    let name = String::deserialize(reader)?;
    let named: StrDeserializer<'_, serde::de::value::Error> = name.as_str().into_deserializer();
    Ok(Kind::deserialize(named).unwrap_or(Kind::Klondike))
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
            Kind::TriPeaks => Deal::TriPeaks { seed, wrap: self.wrap },
            Kind::Pyramid => Deal::Pyramid { seed, passes: self.passes },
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
    #[serde(deserialize_with = "game_or_none")]
    pub game: Option<Game>,
    /// When it was saved, in seconds since 1970, so that of two copies
    /// the one saved last wins.
    pub at: u64,
}

/// Reads the game under way, and none for a game of a kind that is gone.
fn game_or_none<'de, D: Deserializer<'de>>(reader: D) -> Result<Option<Game>, D::Error> {
    /// A saved game of Clock, which the program no longer has. Only its
    /// shape is checked, so that a file that is not a game at all is still
    /// refused.
    #[derive(Deserialize)]
    #[allow(dead_code, reason = "deserialized to check the shape of the file, never read")]
    struct Gone {
        deal: GoneDeal,
    }
    #[derive(Deserialize)]
    #[allow(dead_code, reason = "deserialized to check the shape of the file, never read")]
    enum GoneDeal {
        Clock(IgnoredAny),
    }
    #[derive(Deserialize)]
    #[serde(untagged)]
    #[allow(dead_code, reason = "deserialized to check the shape of the file, never read")]
    enum Kept {
        Game(Game),
        Gone(Gone),
    }
    Ok(match Option::<Kept>::deserialize(reader)? {
        Some(Kept::Game(game)) => Some(game),
        Some(Kept::Gone(_)) | None => None,
    })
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
            records.note_started("freecell-4");
            records.note_won("freecell-4", 60, 40);
        }
        assert_eq!(records.stat("freecell-4").streak, 3);
        records.note_started("freecell-4");
        records.note_lost("freecell-4");
        let stat = records.stat("freecell-4");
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
        let deal = Deal::TriPeaks { seed: 1, wrap: true };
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
        records.note_started("freecell-4");
        records.note_won("freecell-4", 70, 44);
        records.last.game = Kind::Spider;
        let store = Store::at(&folder, STATS_FILE);
        assert!(store.save(&mut records).unwrap().is_none());
        assert_eq!(store.load::<Records>().unwrap().records, records);
        let game = Game {
            deal: Deal::Pyramid { seed: 4, passes: Passes::Three },
            done: vec![Move::Stock],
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
    fn statistics_an_older_version_wrote_with_clock_in_them_load_whole() {
        let folder = folder("clock-stats");
        let old = r#"{
            "stats": {
                "klondike-draw3-standard": {"played": 12, "won": 5, "streak": 2, "longest": 3,
                    "best_time": 210, "fewest_moves": 95},
                "clock": {"played": 4, "won": 1, "streak": 0, "longest": 1,
                    "best_time": 120, "fewest_moves": 52}
            },
            "last": {"game": "Clock", "draw": "One", "winnable": false, "scoring": "None",
                "suits": "Two", "cells": 3, "number": 77, "auto": true, "back": "Ember",
                "four_colour": true, "animations": false}
        }"#;
        fs::write(folder.join(STATS_FILE), old).unwrap();
        let store = Store::at(&folder, STATS_FILE);
        let loaded = store.load::<Records>().unwrap();
        assert!(loaded.set_aside.is_none(), "the file is read, not set aside");
        assert!(!folder.join("stats.json.bad").exists());
        let mut records = loaded.records;
        let last = records.last;
        assert_eq!(last.game, Kind::Klondike, "a game that is gone opens the menu on Klondike");
        assert_eq!((last.draw, last.winnable, last.scoring), (Draw::One, false, Scoring::None));
        assert_eq!((last.suits, last.cells, last.number), (SuitCount::Two, 3, Some(77)));
        assert_eq!((last.back, last.four_color, last.animations), (Back::Ember, true, false));
        assert_eq!((last.wrap, last.passes), (true, Passes::Three), "new choices have defaults");
        let klondike = records.stat("klondike-draw3-standard");
        assert_eq!((klondike.played, klondike.won, klondike.best_time), (12, 5, Some(210)));
        assert_eq!(records.stat("clock").played, 4, "what the file keeps is kept");
        assert!(store.save(&mut records).unwrap().is_none());
        assert_eq!(store.load::<Records>().unwrap().records, records);
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_menu_that_last_chose_a_game_nobody_knows_opens_on_klondike() {
        let folder = folder("unknown-game");
        fs::write(folder.join(STATS_FILE), r#"{"last": {"game": "Chess", "cells": 2}}"#).unwrap();
        let loaded = Store::at(&folder, STATS_FILE).load::<Records>().unwrap();
        assert!(loaded.set_aside.is_none());
        assert_eq!((loaded.records.last.game, loaded.records.last.cells), (Kind::Klondike, 2));
        fs::write(folder.join(STATS_FILE), r#"{"last": {"game": "Pyramid", "passes": "One"}}"#)
            .unwrap();
        let loaded = Store::at(&folder, STATS_FILE).load::<Records>().unwrap();
        assert_eq!(
            (loaded.records.last.game, loaded.records.last.passes),
            (Kind::Pyramid, Passes::One)
        );
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_saved_game_of_clock_reads_as_no_saved_game_and_is_not_set_aside() {
        let folder = folder("clock-game");
        let old = r#"{"game": {"deal": {"Clock": {"seed": 4}}, "done": ["Turn", "Turn"],
            "undone": [], "seconds": 3}, "at": 99}"#;
        fs::write(folder.join(GAME_FILE), old).unwrap();
        let loaded = Store::at(&folder, GAME_FILE).load::<Saved>().unwrap();
        assert!(loaded.set_aside.is_none(), "nothing is renamed and nothing is told");
        assert!(!folder.join("game.json.bad").exists());
        assert!(loaded.records.game.is_none());
        assert_eq!(loaded.records.at, 99);
        assert_eq!(fs::read_to_string(folder.join(GAME_FILE)).unwrap(), old, "the file is left");
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_saved_game_that_is_not_a_game_at_all_is_still_set_aside() {
        let folder = folder("not-a-game");
        let odd = r#"{"game": {"deal": {"Chess": {"seed": 4}}, "done": [], "undone": [],
            "seconds": 3}}"#;
        fs::write(folder.join(GAME_FILE), odd).unwrap();
        let loaded = Store::at(&folder, GAME_FILE).load::<Saved>().unwrap();
        assert!(loaded.set_aside.unwrap().ends_with("game.json.bad"));
        assert!(loaded.records.game.is_none());
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn the_choices_of_the_new_games_are_kept_and_make_their_deals() {
        let mut choices = Choices { game: Kind::TriPeaks, ..Choices::default() };
        assert_eq!(choices.deal(9), Deal::TriPeaks { seed: 9, wrap: true });
        choices.wrap = false;
        assert_eq!(choices.stat_key(), "tripeaks-nowrap");
        choices.game = Kind::Pyramid;
        choices.passes = Passes::Unlimited;
        assert_eq!(choices.deal(9), Deal::Pyramid { seed: 9, passes: Passes::Unlimited });
        assert_eq!(choices.stat_key(), "pyramid-unlimited");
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
