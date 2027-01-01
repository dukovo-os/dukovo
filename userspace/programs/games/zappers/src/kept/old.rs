// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `scores.json`, the best scores of the version before: read until there are
//! results of this one, within a limit, and left as it is, so that going back
//! to that version finds them. That game's points and stages were others, so
//! its scores stand by themselves.

use std::fs::File;
use std::io::Read;
use std::path::Path;

use serde::Deserialize;

use super::results::Results;
use crate::rules::Speed;

/// The most that is read of the old file, which had a few hundred bytes.
const MOST: u64 = 64 << 10;

/// The parts of the old file that are taken over.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Old {
    relaxed: Score,
    normal: Score,
    fast: Score,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Score {
    score: u32,
}

/// The results that the old file in `folder` begins with, or none where
/// there is no such file or it cannot be read.
pub(super) fn read(folder: &Path) -> Option<Results> {
    let file = File::open(folder.join("scores.json")).ok()?;
    // One that is longer is cut and does not read.
    let old: Old = serde_json::from_reader(file.take(MOST)).ok()?;
    let scores =
        [(Speed::Relaxed, old.relaxed), (Speed::Normal, old.normal), (Speed::Fast, old.fast)];
    let earlier = scores.into_iter().map(|(speed, score)| (speed, score.score));
    Some(Results { earlier: earlier.filter(|best| best.1 > 0).collect(), ..Results::default() })
}
