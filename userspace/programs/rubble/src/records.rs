// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What Rubble Rebound keeps between runs: for each speed the best score
//! and the furthest level reached, and the choices last made in the menu.
//!
//! [`Records`] is the type `game-kit`'s `Store` saves in `scores.json` in
//! the game's own folder. Two copies of the game that save at once keep
//! the better of each record; the menu choices are the saving copy's own.

use game_kit::scores::Records as Mergeable;
use serde::{Deserialize, Serialize};

use crate::game::Speed;
use crate::levels;

/// The name of the records file in the game's own folder.
pub const FILE_NAME: &str = "scores.json";

/// The best a player did at one speed.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct Best {
    /// The highest score.
    pub score: u32,
    /// The furthest level reached, numbered from 1.
    pub level: u32,
}

impl Default for Best {
    fn default() -> Best {
        Best { score: 0, level: 1 }
    }
}

/// The choices last made in the menu.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct Choices {
    /// The speed.
    pub speed: Speed,
    /// The level to start at, numbered from 1.
    pub start_level: u32,
    /// Whether broken bricks burst into shards.
    pub shards: bool,
}

impl Default for Choices {
    fn default() -> Choices {
        Choices { speed: Speed::Normal, start_level: 1, shards: true }
    }
}

/// Everything the game keeps.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct Records {
    relaxed: Best,
    normal: Best,
    fast: Best,
    /// The menu's last choices.
    pub last: Choices,
}

impl Records {
    /// The best score and furthest level at `speed`.
    pub fn best(&self, speed: Speed) -> Best {
        match speed {
            Speed::Relaxed => self.relaxed,
            Speed::Normal => self.normal,
            Speed::Fast => self.fast,
        }
    }

    fn best_mut(&mut self, speed: Speed) -> &mut Best {
        match speed {
            Speed::Relaxed => &mut self.relaxed,
            Speed::Normal => &mut self.normal,
            Speed::Fast => &mut self.fast,
        }
    }

    /// The furthest level a game at `speed` may start at, numbered from
    /// 1, which is never past the last level.
    pub fn reached(&self, speed: Speed) -> u32 {
        self.best(speed).level.clamp(1, levels::all().len() as u32)
    }

    /// Notes that a game at `speed` reached the level numbered `level`.
    /// Returns whether that is further than any before.
    pub fn note_level(&mut self, speed: Speed, level: u32) -> bool {
        let best = self.best_mut(speed);
        let further = level > best.level;
        best.level = best.level.max(level);
        further
    }

    /// Notes a score at `speed`. Returns whether it beats the best.
    pub fn note_score(&mut self, speed: Speed, score: u32) -> bool {
        let best = self.best_mut(speed);
        let better = score > best.score;
        best.score = best.score.max(score);
        better
    }
}

impl Mergeable for Records {
    fn merge(&mut self, other: Records) {
        for speed in Speed::ALL {
            let theirs = other.best(speed);
            let ours = self.best_mut(speed);
            ours.score = ours.score.max(theirs.score);
            ours.level = ours.level.max(theirs.level);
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
            std::env::temp_dir().join(format!("rubble-records-{}-{name}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn a_new_player_has_no_score_and_has_reached_level_one_at_every_speed() {
        let records = Records::default();
        for speed in Speed::ALL {
            assert_eq!(records.best(speed), Best { score: 0, level: 1 });
            assert_eq!(records.reached(speed), 1);
        }
        assert_eq!(records.last, Choices { speed: Speed::Normal, start_level: 1, shards: true });
    }

    #[test]
    fn each_speed_keeps_its_own_best_score_and_furthest_level() {
        let mut records = Records::default();
        assert!(records.note_score(Speed::Fast, 900));
        assert!(records.note_level(Speed::Relaxed, 7));
        assert_eq!(records.best(Speed::Fast), Best { score: 900, level: 1 });
        assert_eq!(records.best(Speed::Relaxed), Best { score: 0, level: 7 });
        assert_eq!(records.best(Speed::Normal), Best::default());
    }

    #[test]
    fn a_lower_score_or_an_earlier_level_changes_nothing() {
        let mut records = Records::default();
        records.note_score(Speed::Normal, 500);
        records.note_level(Speed::Normal, 5);
        assert!(!records.note_score(Speed::Normal, 500));
        assert!(!records.note_score(Speed::Normal, 100));
        assert!(!records.note_level(Speed::Normal, 5));
        assert!(!records.note_level(Speed::Normal, 2));
        assert_eq!(records.best(Speed::Normal), Best { score: 500, level: 5 });
    }

    #[test]
    fn the_level_a_game_may_start_at_is_never_past_the_last() {
        let mut records = Records::default();
        records.note_level(Speed::Normal, 99);
        assert_eq!(records.reached(Speed::Normal), 20);
    }

    #[test]
    fn merging_keeps_the_better_of_each_record_and_our_own_choices() {
        let mut ours = Records::default();
        ours.note_score(Speed::Normal, 100);
        ours.note_level(Speed::Fast, 9);
        ours.last.shards = false;
        let mut theirs = Records::default();
        theirs.note_score(Speed::Normal, 300);
        theirs.note_score(Speed::Relaxed, 40);
        theirs.note_level(Speed::Fast, 4);
        theirs.last.speed = Speed::Fast;
        ours.merge(theirs);
        assert_eq!(ours.best(Speed::Normal).score, 300);
        assert_eq!(ours.best(Speed::Relaxed).score, 40);
        assert_eq!(ours.best(Speed::Fast).level, 9);
        assert_eq!(ours.last.speed, Speed::Normal);
        assert!(!ours.last.shards);
    }

    #[test]
    fn records_survive_a_save_and_a_load_through_the_games_store() {
        let folder = folder("round-trip");
        let store = Store::at(&folder, FILE_NAME);
        let mut records = Records::default();
        records.note_score(Speed::Fast, 12_480);
        records.note_level(Speed::Fast, 12);
        records.last = Choices { speed: Speed::Fast, start_level: 12, shards: false };
        assert!(store.save(&mut records).unwrap().is_none());
        let loaded = store.load::<Records>().unwrap();
        assert_eq!(loaded.records, records);
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_file_with_fields_missing_reads_with_the_defaults_for_them() {
        let folder = folder("missing");
        fs::write(folder.join(FILE_NAME), "{\"normal\": {\"score\": 70}}").unwrap();
        let loaded = Store::at(&folder, FILE_NAME).load::<Records>().unwrap();
        assert_eq!(loaded.records.best(Speed::Normal), Best { score: 70, level: 1 });
        assert_eq!(loaded.records.last, Choices::default());
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_file_that_is_not_records_is_set_aside() {
        let folder = folder("bad");
        fs::write(folder.join(FILE_NAME), "not json").unwrap();
        let loaded = Store::at(&folder, FILE_NAME).load::<Records>().unwrap();
        assert_eq!(loaded.records, Records::default());
        assert!(loaded.set_aside.unwrap().ends_with("scores.json.bad"));
        fs::remove_dir_all(&folder).unwrap();
    }
}
