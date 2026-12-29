// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `scores.json`, the best scores of the version before: read until there are
//! results of this one, within a limit, and left as it is, so that going back
//! to that version finds them.

use std::fs::File;
use std::io::Read;
use std::path::Path;

use serde::Deserialize;

use super::results::{Earlier, Results};
use crate::rules::Speed;

/// The most that is read of the old file, which had a few hundred bytes.
const MOST: u64 = 64 << 10;

/// The best game at a speed.
#[derive(Clone, Copy, Default, Deserialize)]
#[serde(default)]
struct Best {
    score: u32,
    level: u32,
}

/// The parts of the old file that are taken over.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Old {
    relaxed: Best,
    normal: Best,
    fast: Best,
}

/// The results that the old file in `folder` begins with, or none where
/// there is no such file, it can't be read or nobody played. Its walls were
/// other ones, so its scores stand apart and its levels open none of these.
pub(super) fn read(folder: &Path) -> Option<Results> {
    let file = File::open(folder.join("scores.json")).ok()?;
    // One that is longer is cut and does not read.
    let old: Old = serde_json::from_reader(file.take(MOST)).ok()?;
    let all = [(Speed::Relaxed, old.relaxed), (Speed::Normal, old.normal), (Speed::Fast, old.fast)];
    let earlier: Vec<Earlier> = all
        .into_iter()
        .filter(|(_, best)| best.score > 0)
        .map(|(speed, best)| Earlier { speed, points: best.score, level: best.level })
        .collect();
    (!earlier.is_empty()).then(|| Results { earlier, tells_of_earlier: true, ..Results::default() })
}
