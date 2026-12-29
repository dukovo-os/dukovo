// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `scores.json`, the best times and counts of the version before: read
//! until there are results of this one, within a limit, and left as it is, so
//! that going back to that version finds them.

use std::fs::File;
use std::io::Read;
use std::path::Path;

use dukui::time::Date;
use serde::Deserialize;

use super::results::{BEST_MOST, Best, List, Results};
use crate::preferences::BoardSize;
use crate::rules::Kind;

/// The most that is read of the old file, which had a few hundred bytes.
const MOST: u64 = 64 << 10;
/// The last day that is taken over, counted from the first of 1970: the end
/// of the year 2199. A later one was written by hand.
const LAST_DAY: u32 = 84_005;

/// The parts of the old file that are taken over. A classic board there is
/// any board here.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Old {
    small_classic: Standing,
    small_no_guess: Standing,
    medium_classic: Standing,
    medium_no_guess: Standing,
    large_classic: Standing,
    large_no_guess: Standing,
}

/// The times and counts of one size and kind.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Standing {
    best: Vec<Time>,
    won: u32,
    played: u32,
}

/// A time in tenths of a second, and its day counted from the first of 1970.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Time {
    tenths: u32,
    day: u32,
}

/// The results that the old file in `folder` begins with, or none where
/// there is no such file or it cannot be read.
pub(super) fn read(folder: &Path) -> Option<Results> {
    let file = File::open(folder.join("scores.json")).ok()?;
    // One that is longer is cut and does not read.
    let old: Old = serde_json::from_reader(file.take(MOST)).ok()?;
    let lists = [
        list(BoardSize::Small, Kind::NoGuess, &old.small_no_guess),
        list(BoardSize::Small, Kind::Any, &old.small_classic),
        list(BoardSize::Medium, Kind::NoGuess, &old.medium_no_guess),
        list(BoardSize::Medium, Kind::Any, &old.medium_classic),
        list(BoardSize::Large, Kind::NoGuess, &old.large_no_guess),
        list(BoardSize::Large, Kind::Any, &old.large_classic),
    ];
    Some(Results { lists: lists.into_iter().flatten().collect(), ..Results::default() })
}

/// The list of `size` and `kind` that `old` becomes, if it has anything.
fn list(size: BoardSize, kind: Kind, old: &Standing) -> Option<List> {
    let first = Date::new(1970, 1, 1)?;
    let mut best: Vec<Best> = old
        .best
        .iter()
        .filter(|time| time.tenths > 0 && time.day <= LAST_DAY)
        .map(|time| Best {
            ms: time.tenths.saturating_mul(100),
            day: first.plus_days(i64::from(time.day)),
        })
        .collect();
    best.sort_by_key(|best| best.ms);
    best.truncate(BEST_MOST);
    let played = old.played.max(old.won);
    (played > 0 || !best.is_empty()).then_some(List { size, kind, best, played, won: old.won })
}
