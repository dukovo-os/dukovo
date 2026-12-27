// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What Zenith Zappers keeps between runs: for each speed the best score
//! and the furthest stage reached, and the choices last made in the menu.
//!
//! [`Records`] is the type `game-kit`'s `Store` saves in `scores.json` in
//! the game's own folder. Two copies of the game that save at once keep
//! the better of each record; the menu choices are the saving copy's own.

use game_kit::scores::Records as Mergeable;
use serde::{Deserialize, Serialize};

use crate::game::Speed;

/// The name of the records file in the game's own folder.
pub const FILE_NAME: &str = "scores.json";

/// The stages a game may start at besides the first: the one after each
/// of the first three bosses.
pub const AFTER_BOSS: [u32; 3] = [6, 11, 16];

/// How much the screen moves and bursts.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Effects {
    /// The stars drift and a drone shot down bursts into shards.
    #[default]
    Full,
    /// The stars stay still and there are no bursts.
    Calm,
}

impl Effects {
    /// The two choices, in the order the menu shows them.
    pub const ALL: [Effects; 2] = [Effects::Full, Effects::Calm];

    /// The name the menu and the reader use.
    pub fn name(self) -> &'static str {
        match self {
            Effects::Full => "Full",
            Effects::Calm => "Calm",
        }
    }
}

/// The best a player did at one speed.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct Best {
    /// The highest score.
    pub score: u32,
    /// The furthest stage reached, numbered from 1.
    pub stage: u32,
}

impl Default for Best {
    fn default() -> Best {
        Best { score: 0, stage: 1 }
    }
}

/// The choices last made in the menu.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct Choices {
    /// The speed.
    pub speed: Speed,
    /// How much the screen moves and bursts.
    pub effects: Effects,
    /// The stage to start at, numbered from 1.
    pub start_stage: u32,
}

impl Default for Choices {
    fn default() -> Choices {
        Choices { speed: Speed::Normal, effects: Effects::Full, start_stage: 1 }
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
    /// The best score and furthest stage at `speed`.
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

    /// The stages a game at `speed` may start at, lowest first: stage 1,
    /// and the stage after each boss that was beaten at that speed. A
    /// boss is beaten when the stage after it was reached.
    pub fn starts(&self, speed: Speed) -> Vec<u32> {
        let furthest = self.best(speed).stage;
        let mut starts = vec![1];
        starts.extend(AFTER_BOSS.into_iter().filter(|&stage| furthest >= stage));
        starts
    }

    /// Notes that a game at `speed` reached the stage numbered `stage`.
    /// Returns whether that is further than any before.
    pub fn note_stage(&mut self, speed: Speed, stage: u32) -> bool {
        let best = self.best_mut(speed);
        let further = stage > best.stage;
        best.stage = best.stage.max(stage);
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
            ours.stage = ours.stage.max(theirs.stage);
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
            std::env::temp_dir().join(format!("zappers-records-{}-{name}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn a_new_player_has_no_score_and_may_start_only_at_stage_one() {
        let records = Records::default();
        for speed in Speed::ALL {
            assert_eq!(records.best(speed), Best { score: 0, stage: 1 });
            assert_eq!(records.starts(speed), vec![1]);
        }
        assert_eq!(
            records.last,
            Choices { speed: Speed::Normal, effects: Effects::Full, start_stage: 1 }
        );
    }

    #[test]
    fn each_speed_keeps_its_own_best_score_and_furthest_stage() {
        let mut records = Records::default();
        assert!(records.note_score(Speed::Fast, 900));
        assert!(records.note_stage(Speed::Relaxed, 7));
        assert_eq!(records.best(Speed::Fast), Best { score: 900, stage: 1 });
        assert_eq!(records.best(Speed::Relaxed), Best { score: 0, stage: 7 });
        assert_eq!(records.best(Speed::Normal), Best::default());
    }

    #[test]
    fn a_lower_score_or_an_earlier_stage_changes_nothing() {
        let mut records = Records::default();
        records.note_score(Speed::Normal, 500);
        records.note_stage(Speed::Normal, 5);
        assert!(!records.note_score(Speed::Normal, 500));
        assert!(!records.note_score(Speed::Normal, 100));
        assert!(!records.note_stage(Speed::Normal, 5));
        assert!(!records.note_stage(Speed::Normal, 2));
        assert_eq!(records.best(Speed::Normal), Best { score: 500, stage: 5 });
    }

    #[test]
    fn a_game_may_start_just_after_each_boss_already_beaten() {
        let mut records = Records::default();
        records.note_stage(Speed::Normal, 5);
        assert_eq!(records.starts(Speed::Normal), vec![1], "the boss of stage 5 stands");
        records.note_stage(Speed::Normal, 6);
        assert_eq!(records.starts(Speed::Normal), vec![1, 6]);
        records.note_stage(Speed::Normal, 12);
        assert_eq!(records.starts(Speed::Normal), vec![1, 6, 11]);
        records.note_stage(Speed::Normal, 99);
        assert_eq!(records.starts(Speed::Normal), vec![1, 6, 11, 16]);
        assert_eq!(records.starts(Speed::Fast), vec![1], "another speed has its own");
    }

    #[test]
    fn merging_keeps_the_better_of_each_record_and_our_own_choices() {
        let mut ours = Records::default();
        ours.note_score(Speed::Normal, 100);
        ours.note_stage(Speed::Fast, 9);
        ours.last.effects = Effects::Calm;
        let mut theirs = Records::default();
        theirs.note_score(Speed::Normal, 300);
        theirs.note_score(Speed::Relaxed, 40);
        theirs.note_stage(Speed::Fast, 4);
        theirs.last.speed = Speed::Fast;
        ours.merge(theirs);
        assert_eq!(ours.best(Speed::Normal).score, 300);
        assert_eq!(ours.best(Speed::Relaxed).score, 40);
        assert_eq!(ours.best(Speed::Fast).stage, 9);
        assert_eq!(ours.last.speed, Speed::Normal);
        assert_eq!(ours.last.effects, Effects::Calm);
    }

    #[test]
    fn records_survive_a_save_and_a_load_through_the_games_store() {
        let folder = folder("round-trip");
        let store = Store::at(&folder, FILE_NAME);
        let mut records = Records::default();
        records.note_score(Speed::Fast, 12_480);
        records.note_stage(Speed::Fast, 12);
        records.last = Choices { speed: Speed::Fast, effects: Effects::Calm, start_stage: 11 };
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
        assert_eq!(loaded.records.best(Speed::Normal), Best { score: 70, stage: 1 });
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
