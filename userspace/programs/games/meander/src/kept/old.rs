// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `scores.json`, the best scores of the version before: read until there are
//! results of this one, within a limit, and left as it is, so that going back
//! to that version finds them.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::Read;
use std::path::Path;

use serde::Deserialize;

use super::results::{Best, List, Results};
use crate::mazes;
use crate::rules::{BoardSize, Edges, Speed};

/// The most that is read of the old file, which had a few hundred bytes.
const MOST: u64 = 64 << 10;

/// The parts of the old file that are taken over. A best score's name is
/// `speed-edges-size` for Classic and the speed for the mazes.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Old {
    classic: BTreeMap<String, u32>,
    mazes: BTreeMap<String, u32>,
    furthest_level: u8,
}

const SPEEDS: [(&str, Speed); 3] =
    [("relaxed", Speed::Relaxed), ("normal", Speed::Normal), ("fast", Speed::Fast)];
const EDGES: [(&str, Edges); 2] = [("walls", Edges::Walls), ("wrap-around", Edges::WrapAround)];
const SIZES: [(&str, BoardSize); 3] =
    [("small", BoardSize::Small), ("medium", BoardSize::Medium), ("large", BoardSize::Large)];

/// The results that the old file in `folder` begins with, or none where
/// there is no such file or it cannot be read.
pub(super) fn read(folder: &Path) -> Option<Results> {
    let file = File::open(folder.join("scores.json")).ok()?;
    // One that is longer is cut and does not read.
    let old: Old = serde_json::from_reader(file.take(MOST)).ok()?;
    let mut results = Results::default();
    for (speed_name, speed) in SPEEDS {
        for (edges_name, edges) in EDGES {
            for (size_name, size) in SIZES {
                let name = format!("{speed_name}-{edges_name}-{size_name}");
                if let Some(&points) = old.classic.get(&name).filter(|&&points| points > 0) {
                    let best = vec![Best { points, when: None }];
                    results.classic.push(List { size, edges, speed, best });
                }
            }
        }
        if let Some(&points) = old.mazes.get(speed_name).filter(|&&points| points > 0) {
            results.maze_best.push((speed, points));
        }
    }
    results.reached = old.furthest_level.clamp(1, mazes::COUNT);
    Some(results)
}
