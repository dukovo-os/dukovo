// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What Meander keeps between runs, in `scores.json` in the app's own
//! folder: the best score for each of the 18 Classic combinations, the
//! best maze score for each speed, the furthest maze level reached and
//! the last choices made in the menu.
//!
//! The file is read and written through `game_kit::scores::Store`, which
//! merges what is on disk into [`Records`] on every save, so two copies of
//! the game at once lose nothing. A score that vanishes after a restart
//! is a file that could not be read: look for `scores.json.bad` beside it.

use std::collections::BTreeMap;

use game_kit::scores;
use serde::{Deserialize, Serialize};

use crate::game::{BoardSize, Edges, Speed};
use crate::mazes;

/// The file's name in the app's folder.
pub const FILE_NAME: &str = "scores.json";

/// Which kind of game the menu starts.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Mode {
    /// One board, with options and a best score for each set of them.
    #[default]
    Classic,
    /// A run through the ten levels.
    Mazes,
}

impl Mode {
    /// The modes in the order the menu lists them.
    pub const ALL: [Mode; 2] = [Mode::Classic, Mode::Mazes];

    /// The mode's name as the menu shows it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Mode::Classic => "Classic",
            Mode::Mazes => "Mazes",
        }
    }
}

/// What the menu has chosen.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct Choices {
    /// Classic or Mazes.
    pub mode: Mode,
    /// The speed to start at.
    pub speed: Speed,
    /// What the board's edge does, in Classic.
    pub edges: Edges,
    /// How big the board is, in Classic.
    pub board: BoardSize,
    /// The level a maze run starts at, from 1.
    pub start_level: u8,
}

impl Default for Choices {
    fn default() -> Choices {
        Choices {
            mode: Mode::Classic,
            speed: Speed::Normal,
            edges: Edges::Walls,
            board: BoardSize::Medium,
            start_level: 1,
        }
    }
}

/// Meander's records.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct Records {
    classic: BTreeMap<String, u32>,
    mazes: BTreeMap<String, u32>,
    furthest_level: u8,
    last: Choices,
}

/// The name a Classic combination's best score has in the file.
fn classic_key(speed: Speed, edges: Edges, board: BoardSize) -> String {
    format!("{}-{}-{}", speed.name(), edges.name(), board.name()).to_ascii_lowercase()
}

impl Records {
    /// The best Classic score for the combination, 0 for none yet.
    #[must_use]
    pub fn best_classic(&self, speed: Speed, edges: Edges, board: BoardSize) -> u32 {
        self.classic.get(&classic_key(speed, edges, board)).copied().unwrap_or(0)
    }

    /// The best maze score at `speed`, 0 for none yet.
    #[must_use]
    pub fn best_maze(&self, speed: Speed) -> u32 {
        self.mazes.get(&speed.name().to_ascii_lowercase()).copied().unwrap_or(0)
    }

    /// The best score for what `choices` ask for.
    #[must_use]
    pub fn best_for(&self, choices: &Choices) -> u32 {
        match choices.mode {
            Mode::Classic => self.best_classic(choices.speed, choices.edges, choices.board),
            Mode::Mazes => self.best_maze(choices.speed),
        }
    }

    /// Keeps `score` as the best for the combination if it beats the
    /// old one, and says whether it did.
    pub fn record_classic(
        &mut self,
        speed: Speed,
        edges: Edges,
        board: BoardSize,
        score: u32,
    ) -> bool {
        keep_higher(&mut self.classic, classic_key(speed, edges, board), score)
    }

    /// Keeps `score` as the best maze score at `speed` if it beats the old
    /// one, and says whether it did.
    pub fn record_maze(&mut self, speed: Speed, score: u32) -> bool {
        keep_higher(&mut self.mazes, speed.name().to_ascii_lowercase(), score)
    }

    /// The furthest level a maze run has reached, at least 1.
    #[must_use]
    pub fn furthest_level(&self) -> u8 {
        self.furthest_level.clamp(1, mazes::COUNT)
    }

    /// Notes that a run has reached level `number`.
    pub fn reach_level(&mut self, number: u8) {
        self.furthest_level = self.furthest_level.max(number.min(mazes::COUNT));
    }

    /// The choices made last, with a start level that is still allowed.
    #[must_use]
    pub fn last_choices(&self) -> Choices {
        Choices { start_level: self.last.start_level.clamp(1, self.furthest_level()), ..self.last }
    }

    /// Notes the choices a game was started with.
    pub fn remember(&mut self, choices: Choices) {
        self.last = choices;
    }
}

/// Sets `scores[key]` to `score` if that is more than it holds, and says
/// whether it was.
fn keep_higher(scores: &mut BTreeMap<String, u32>, key: String, score: u32) -> bool {
    let kept = scores.entry(key).or_insert(0);
    if score <= *kept {
        return false;
    }
    *kept = score;
    true
}

impl scores::Records for Records {
    fn merge(&mut self, other: Records) {
        for (key, score) in other.classic {
            keep_higher(&mut self.classic, key, score);
        }
        for (key, score) in other.mazes {
            keep_higher(&mut self.mazes, key, score);
        }
        self.furthest_level = self.furthest_level.max(other.furthest_level);
    }
}

#[cfg(test)]
mod tests {
    use game_kit::scores::{Records as _, Store};

    use super::*;

    #[test]
    fn a_new_best_is_kept_and_a_lower_score_is_not() {
        let mut records = Records::default();
        assert!(records.record_classic(Speed::Normal, Edges::Walls, BoardSize::Medium, 120));
        assert!(!records.record_classic(Speed::Normal, Edges::Walls, BoardSize::Medium, 120));
        assert!(!records.record_classic(Speed::Normal, Edges::Walls, BoardSize::Medium, 90));
        assert_eq!(records.best_classic(Speed::Normal, Edges::Walls, BoardSize::Medium), 120);
    }

    #[test]
    fn each_of_the_eighteen_combinations_has_a_best_of_its_own() {
        let mut records = Records::default();
        let mut score = 0;
        for speed in Speed::ALL {
            for edges in Edges::ALL {
                for board in BoardSize::ALL {
                    score += 10;
                    records.record_classic(speed, edges, board, score);
                }
            }
        }
        assert_eq!(records.classic.len(), 18);
        let mut expected = 0;
        for speed in Speed::ALL {
            for edges in Edges::ALL {
                for board in BoardSize::ALL {
                    expected += 10;
                    assert_eq!(records.best_classic(speed, edges, board), expected);
                }
            }
        }
    }

    #[test]
    fn a_score_of_zero_is_no_new_best() {
        let mut records = Records::default();
        assert!(!records.record_classic(Speed::Fast, Edges::Wrap, BoardSize::Large, 0));
        assert!(!records.record_maze(Speed::Fast, 0));
    }

    #[test]
    fn maze_scores_are_kept_for_each_speed() {
        let mut records = Records::default();
        records.record_maze(Speed::Relaxed, 300);
        records.record_maze(Speed::Fast, 900);
        assert_eq!(records.best_maze(Speed::Relaxed), 300);
        assert_eq!(records.best_maze(Speed::Normal), 0);
        assert_eq!(records.best_maze(Speed::Fast), 900);
    }

    #[test]
    fn the_best_for_the_choices_follows_the_mode() {
        let mut records = Records::default();
        records.record_classic(Speed::Normal, Edges::Walls, BoardSize::Medium, 320);
        records.record_maze(Speed::Normal, 1460);
        let mut choices = Choices::default();
        assert_eq!(records.best_for(&choices), 320);
        choices.edges = Edges::Wrap;
        assert_eq!(records.best_for(&choices), 0);
        choices.mode = Mode::Mazes;
        assert_eq!(records.best_for(&choices), 1460);
    }

    #[test]
    fn the_furthest_level_starts_at_one_and_only_goes_up() {
        let mut records = Records::default();
        assert_eq!(records.furthest_level(), 1);
        records.reach_level(4);
        records.reach_level(2);
        assert_eq!(records.furthest_level(), 4);
        records.reach_level(200);
        assert_eq!(records.furthest_level(), mazes::COUNT);
    }

    #[test]
    fn merging_keeps_the_higher_of_each_and_the_furthest_level() {
        let mut ours = Records::default();
        ours.record_classic(Speed::Normal, Edges::Walls, BoardSize::Small, 100);
        ours.record_classic(Speed::Fast, Edges::Walls, BoardSize::Small, 20);
        ours.record_maze(Speed::Normal, 500);
        ours.reach_level(3);
        let mut theirs = Records::default();
        theirs.record_classic(Speed::Normal, Edges::Walls, BoardSize::Small, 60);
        theirs.record_classic(Speed::Fast, Edges::Walls, BoardSize::Small, 80);
        theirs.record_classic(Speed::Relaxed, Edges::Wrap, BoardSize::Large, 10);
        theirs.record_maze(Speed::Normal, 700);
        theirs.reach_level(6);

        ours.merge(theirs);

        assert_eq!(ours.best_classic(Speed::Normal, Edges::Walls, BoardSize::Small), 100);
        assert_eq!(ours.best_classic(Speed::Fast, Edges::Walls, BoardSize::Small), 80);
        assert_eq!(ours.best_classic(Speed::Relaxed, Edges::Wrap, BoardSize::Large), 10);
        assert_eq!(ours.best_maze(Speed::Normal), 700);
        assert_eq!(ours.furthest_level(), 6);
    }

    #[test]
    fn merging_keeps_the_choices_of_the_copy_that_saves() {
        let mut ours = Records::default();
        ours.remember(Choices { speed: Speed::Fast, ..Choices::default() });
        let mut theirs = Records::default();
        theirs.remember(Choices { speed: Speed::Relaxed, ..Choices::default() });
        ours.merge(theirs);
        assert_eq!(ours.last_choices().speed, Speed::Fast);
    }

    #[test]
    fn the_last_start_level_is_never_beyond_the_furthest() {
        let mut records = Records::default();
        records.remember(Choices { start_level: 7, ..Choices::default() });
        assert_eq!(records.last_choices().start_level, 1);
        records.reach_level(7);
        assert_eq!(records.last_choices().start_level, 7);
    }

    #[test]
    fn a_file_with_fewer_keys_still_reads() {
        let folder = std::env::temp_dir().join(format!("meander-sparse-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join(FILE_NAME), r#"{ "furthest_level": 5 }"#).unwrap();
        let loaded = Store::at(&folder, FILE_NAME).load::<Records>().unwrap();
        std::fs::remove_dir_all(&folder).unwrap();
        assert!(loaded.set_aside.is_none());
        assert_eq!(loaded.records.furthest_level(), 5);
        assert_eq!(loaded.records.last_choices(), Choices { start_level: 1, ..Choices::default() });
    }

    #[test]
    fn the_records_survive_a_trip_through_the_store() {
        let folder = std::env::temp_dir().join(format!("meander-records-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let store = Store::at(&folder, FILE_NAME);
        let mut records = Records::default();
        records.record_classic(Speed::Normal, Edges::Wrap, BoardSize::Medium, 470);
        records.reach_level(3);
        records.remember(Choices { mode: Mode::Mazes, start_level: 2, ..Choices::default() });
        store.save(&mut records).unwrap();
        let loaded = store.load::<Records>().unwrap().records;
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(loaded, records);
    }
}
