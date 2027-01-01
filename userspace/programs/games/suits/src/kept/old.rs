// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `stats.json`, the counts of the version before: read until there are
//! results of this one, within a limit, and left as it is, so that going back
//! to that version finds them.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::Read;
use std::path::Path;

use serde::Deserialize;

use super::results::{Results, Streak, Tally};
use crate::rules::{Cells, Choice, Draw, KINDS, Passes, SpiderSuits};

/// The most that is read of the old file, which had a few hundred bytes.
const MOST: u64 = 64 << 10;

/// The parts of the old file that are taken over.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Old {
    stats: BTreeMap<String, Stat>,
}

/// The counts of one solitaire with its choices.
#[derive(Clone, Copy, Default, Deserialize)]
#[serde(default)]
struct Stat {
    played: u32,
    won: u32,
    streak: u32,
    longest: u32,
    /// In seconds.
    best_time: Option<u32>,
    fewest_moves: Option<u32>,
}

/// The choices that the old file's names stand for. It did not say whether a
/// deal of Klondike was one that can be won.
fn choice(name: &str) -> Option<Choice> {
    let klondike = |draw, points| Choice::Klondike { draw, winnable: false, points };
    Some(match name {
        "klondike-draw1-standard" => klondike(Draw::One, true),
        "klondike-draw1-none" => klondike(Draw::One, false),
        "klondike-draw3-standard" => klondike(Draw::Three, true),
        "klondike-draw3-none" => klondike(Draw::Three, false),
        "spider-1" => Choice::Spider { suits: SpiderSuits::One },
        "spider-2" => Choice::Spider { suits: SpiderSuits::Two },
        "spider-4" => Choice::Spider { suits: SpiderSuits::Four },
        "freecell-4" => Choice::FreeCell { cells: Cells::Four },
        "freecell-3" => Choice::FreeCell { cells: Cells::Three },
        "freecell-2" => Choice::FreeCell { cells: Cells::Two },
        "tripeaks-wrap" => Choice::TriPeaks { wrap: true },
        "tripeaks-nowrap" => Choice::TriPeaks { wrap: false },
        "pyramid-1" => Choice::Pyramid { passes: Passes::One },
        "pyramid-3" => Choice::Pyramid { passes: Passes::Three },
        "pyramid-unlimited" => Choice::Pyramid { passes: Passes::Unlimited },
        _ => return None,
    })
}

/// The results that the old file in `folder` begins with, or none where
/// there is no such file or it cannot be read.
pub(super) fn read(folder: &Path) -> Option<Results> {
    let file = File::open(folder.join("stats.json")).ok()?;
    // One that is longer is cut and does not read.
    let old: Old = serde_json::from_reader(file.take(MOST)).ok()?;
    let mut results = Results::default();
    let stats = old.stats.iter().filter_map(|(name, stat)| Some((choice(name)?, *stat)));
    let stats: Vec<(Choice, Stat)> = stats.filter(|(_, stat)| stat.played > 0).collect();
    for kind in KINDS {
        let of = || stats.iter().filter(|(choice, _)| choice.kind() == kind).map(|(_, stat)| stat);
        let now = of().map(|stat| stat.streak).max().unwrap_or(0);
        let best = of().map(|stat| stat.longest).max().unwrap_or(0).max(now);
        if best > 0 {
            results.streaks.push(Streak { kind, now, best });
        }
    }
    results.tallies = stats
        .into_iter()
        .map(|(choice, stat)| Tally {
            choice,
            played: stat.played,
            won: stat.won.min(stat.played),
            fastest_ms: stat.best_time.map(|seconds| u64::from(seconds) * 1000),
            fewest: stat.fewest_moves,
        })
        .collect();
    Some(results)
}
