// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What Mine Mosaic keeps between runs: for each of the three sizes and
//! each kind of board the five best times with their dates and the games
//! won and played, and the choices last made in the menu.
//!
//! [`Records`] is the type `game-kit`'s `Store` saves in `scores.json` in
//! the game's own folder. Two copies of the game that save at once keep
//! the union of their best times and the larger of each count, since two
//! copies cannot be told apart; the menu choices are the saving copy's
//! own. Custom boards keep no times, since their sizes vary.

use game_kit::scores::Records as Mergeable;
use serde::{Deserialize, Serialize};

use crate::board::{Kind, Size};

/// The name of the records file in the game's own folder.
pub const FILE_NAME: &str = "scores.json";

/// How many best times a size and kind keep.
pub const BEST_KEPT: usize = 5;

/// One finished game's time and the day it was won.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Time {
    /// The time in tenths of a second.
    pub tenths: u32,
    /// The day, counted in days since 1 January 1970.
    pub day: u32,
}

/// What is kept for one size and kind of board.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct Standing {
    /// The best times, fastest first, at most [`BEST_KEPT`].
    pub best: Vec<Time>,
    /// The games won.
    pub won: u32,
    /// The games played.
    pub played: u32,
}

impl Standing {
    /// Adds `time` among the best, keeping the fastest few and no
    /// duplicate.
    fn insert(&mut self, time: Time) {
        if !self.best.contains(&time) {
            self.best.push(time);
        }
        self.best.sort_by_key(|time| (time.tenths, time.day));
        self.best.truncate(BEST_KEPT);
    }
}

/// The size the menu has chosen.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SizeChoice {
    /// 9 by 9.
    Small,
    /// 16 by 16.
    #[default]
    Medium,
    /// 30 by 16.
    Large,
    /// A width, height and mine count of the player's own.
    Custom,
}

impl SizeChoice {
    /// The choices in the order the menu shows them.
    pub const ALL: [SizeChoice; 4] =
        [SizeChoice::Small, SizeChoice::Medium, SizeChoice::Large, SizeChoice::Custom];

    /// The choice's name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            SizeChoice::Small => "Small",
            SizeChoice::Medium => "Medium",
            SizeChoice::Large => "Large",
            SizeChoice::Custom => "Custom",
        }
    }

    /// The size that keeps times, or `None` for Custom.
    #[must_use]
    pub const fn size(self) -> Option<Size> {
        match self {
            SizeChoice::Small => Some(Size::Small),
            SizeChoice::Medium => Some(Size::Medium),
            SizeChoice::Large => Some(Size::Large),
            SizeChoice::Custom => None,
        }
    }
}

/// The choices last made in the menu.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct Choices {
    /// The size.
    pub size: SizeChoice,
    /// The width Custom has.
    pub width: usize,
    /// The height Custom has.
    pub height: usize,
    /// The mines Custom has.
    pub mines: usize,
    /// Whether boards are No-guess rather than Classic.
    pub no_guess: bool,
    /// Whether the effects are Calm rather than Full.
    pub calm: bool,
}

impl Default for Choices {
    fn default() -> Choices {
        Choices {
            size: SizeChoice::Medium,
            width: 16,
            height: 16,
            mines: 40,
            no_guess: true,
            calm: false,
        }
    }
}

impl Choices {
    /// The kind of board the choices make.
    #[must_use]
    pub const fn kind(&self) -> Kind {
        if self.no_guess { Kind::NoGuess } else { Kind::Classic }
    }
}

/// Everything the game keeps.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct Records {
    small_classic: Standing,
    small_no_guess: Standing,
    medium_classic: Standing,
    medium_no_guess: Standing,
    large_classic: Standing,
    large_no_guess: Standing,
    /// The menu's last choices.
    pub last: Choices,
}

impl Records {
    /// What is kept for `size` and `kind`.
    #[must_use]
    pub fn standing(&self, size: Size, kind: Kind) -> &Standing {
        match (size, kind) {
            (Size::Small, Kind::Classic) => &self.small_classic,
            (Size::Small, Kind::NoGuess) => &self.small_no_guess,
            (Size::Medium, Kind::Classic) => &self.medium_classic,
            (Size::Medium, Kind::NoGuess) => &self.medium_no_guess,
            (Size::Large, Kind::Classic) => &self.large_classic,
            (Size::Large, Kind::NoGuess) => &self.large_no_guess,
        }
    }

    fn standing_mut(&mut self, size: Size, kind: Kind) -> &mut Standing {
        match (size, kind) {
            (Size::Small, Kind::Classic) => &mut self.small_classic,
            (Size::Small, Kind::NoGuess) => &mut self.small_no_guess,
            (Size::Medium, Kind::Classic) => &mut self.medium_classic,
            (Size::Medium, Kind::NoGuess) => &mut self.medium_no_guess,
            (Size::Large, Kind::Classic) => &mut self.large_classic,
            (Size::Large, Kind::NoGuess) => &mut self.large_no_guess,
        }
    }

    /// Notes that a game of `size` and `kind` was begun.
    pub fn note_played(&mut self, size: Size, kind: Kind) {
        self.standing_mut(size, kind).played += 1;
    }

    /// Notes a win in `tenths` on `day`. Returns whether it is the best
    /// time so far, which a first win is.
    pub fn note_won(&mut self, size: Size, kind: Kind, tenths: u32, day: u32) -> bool {
        let standing = self.standing_mut(size, kind);
        standing.won += 1;
        let fastest = standing.best.first().is_none_or(|best| tenths < best.tenths);
        standing.insert(Time { tenths, day });
        fastest
    }
}

impl Mergeable for Records {
    fn merge(&mut self, other: Records) {
        let theirs = [
            other.small_classic,
            other.small_no_guess,
            other.medium_classic,
            other.medium_no_guess,
            other.large_classic,
            other.large_no_guess,
        ];
        let ours = [
            &mut self.small_classic,
            &mut self.small_no_guess,
            &mut self.medium_classic,
            &mut self.medium_no_guess,
            &mut self.large_classic,
            &mut self.large_no_guess,
        ];
        for (ours, theirs) in ours.into_iter().zip(theirs) {
            for time in theirs.best {
                ours.insert(time);
            }
            ours.won = ours.won.max(theirs.won);
            ours.played = ours.played.max(theirs.played);
        }
    }
}

/// A day counted from 1 January 1970 as month and day: "Nov 30".
#[must_use]
pub fn date_words(day: u32) -> String {
    const MONTHS: [&str; 12] =
        ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    // The civil calendar from a day count, as the proleptic Gregorian
    // calendar has it, counting years from March.
    let shifted = i64::from(day) + 719_468;
    let of_era = shifted % 146_097;
    let year_of_era = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let day_of_year = of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_from_march = (5 * day_of_year + 2) / 153;
    let day_of_month = day_of_year - (153 * month_from_march + 2) / 5 + 1;
    let month = if month_from_march < 10 { month_from_march + 3 } else { month_from_march - 9 };
    // The month is 1 to 12 by construction.
    format!("{} {day_of_month}", MONTHS[month as usize - 1])
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use game_kit::scores::Store;

    use super::*;

    fn folder(name: &str) -> PathBuf {
        let path =
            std::env::temp_dir().join(format!("mosaic-records-{}-{name}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        path
    }

    fn tenths(standing: &Standing) -> Vec<u32> {
        standing.best.iter().map(|time| time.tenths).collect()
    }

    #[test]
    fn a_new_player_has_no_times_and_the_default_choices() {
        let records = Records::default();
        for size in [Size::Small, Size::Medium, Size::Large] {
            for kind in [Kind::Classic, Kind::NoGuess] {
                assert_eq!(records.standing(size, kind), &Standing::default());
            }
        }
        assert_eq!(records.last.size, SizeChoice::Medium);
        assert_eq!(records.last.kind(), Kind::NoGuess);
        assert!(!records.last.calm);
    }

    #[test]
    fn each_size_and_kind_keeps_its_own_times_and_counts() {
        let mut records = Records::default();
        records.note_played(Size::Small, Kind::Classic);
        assert!(records.note_won(Size::Small, Kind::Classic, 500, 1));
        assert_eq!(tenths(records.standing(Size::Small, Kind::Classic)), [500]);
        assert!(records.standing(Size::Small, Kind::NoGuess).best.is_empty());
        assert_eq!(records.standing(Size::Small, Kind::Classic).won, 1);
        assert_eq!(records.standing(Size::Small, Kind::Classic).played, 1);
        assert_eq!(records.standing(Size::Large, Kind::Classic).played, 0);
    }

    #[test]
    fn only_a_faster_time_is_a_new_best_and_five_times_are_kept() {
        let mut records = Records::default();
        let mut note = |tenths| records.note_won(Size::Medium, Kind::NoGuess, tenths, 9);
        assert!(note(900));
        assert!(!note(900));
        assert!(!note(1000));
        assert!(note(800));
        for slower in [1100, 1200, 1300, 1400] {
            note(slower);
        }
        let kept = tenths(records.standing(Size::Medium, Kind::NoGuess));
        assert_eq!(kept, [800, 900, 1000, 1100, 1200]);
    }

    #[test]
    fn merging_takes_the_union_of_times_without_duplicates_and_the_larger_counts() {
        let mut ours = Records::default();
        ours.note_won(Size::Small, Kind::NoGuess, 400, 3);
        ours.note_won(Size::Small, Kind::NoGuess, 600, 4);
        ours.note_played(Size::Small, Kind::NoGuess);
        ours.last.calm = true;
        let mut theirs = Records::default();
        theirs.note_won(Size::Small, Kind::NoGuess, 400, 3);
        theirs.note_won(Size::Small, Kind::NoGuess, 500, 5);
        for _ in 0..4 {
            theirs.note_played(Size::Small, Kind::NoGuess);
        }
        theirs.last.size = SizeChoice::Large;
        ours.merge(theirs);
        let standing = ours.standing(Size::Small, Kind::NoGuess);
        assert_eq!(tenths(standing), [400, 500, 600]);
        assert_eq!(standing.won, 2);
        assert_eq!(standing.played, 4);
        assert_eq!(ours.last.size, SizeChoice::Medium);
        assert!(ours.last.calm);
    }

    #[test]
    fn merging_keeps_only_the_five_fastest() {
        let mut ours = Records::default();
        let mut theirs = Records::default();
        for tenths in [100, 300, 500] {
            ours.note_won(Size::Large, Kind::Classic, tenths, 1);
        }
        for tenths in [200, 400, 600] {
            theirs.note_won(Size::Large, Kind::Classic, tenths, 1);
        }
        ours.merge(theirs);
        assert_eq!(tenths(ours.standing(Size::Large, Kind::Classic)), [100, 200, 300, 400, 500]);
    }

    #[test]
    fn dates_read_as_month_and_day() {
        assert_eq!(date_words(0), "Jan 1");
        assert_eq!(date_words(59), "Mar 1");
        assert_eq!(date_words(11_016), "Feb 29");
        assert_eq!(date_words(20_789), "Dec 2");
        assert_eq!(date_words(20_769), "Nov 12");
    }

    #[test]
    fn records_survive_a_save_and_a_load_through_the_games_store() {
        let folder = folder("round-trip");
        let store = Store::at(&folder, FILE_NAME);
        let mut records = Records::default();
        records.note_won(Size::Medium, Kind::NoGuess, 1023, 20_000);
        records.last = Choices {
            size: SizeChoice::Custom,
            width: 20,
            height: 10,
            mines: 33,
            no_guess: false,
            calm: true,
        };
        assert!(store.save(&mut records).unwrap().is_none());
        let loaded = store.load::<Records>().unwrap();
        assert_eq!(loaded.records, records);
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_file_with_fields_missing_reads_with_the_defaults_for_them() {
        let folder = folder("missing");
        fs::write(folder.join(FILE_NAME), "{\"small_classic\": {\"won\": 3}}").unwrap();
        let loaded = Store::at(&folder, FILE_NAME).load::<Records>().unwrap();
        assert_eq!(loaded.records.standing(Size::Small, Kind::Classic).won, 3);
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
