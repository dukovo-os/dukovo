// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What holds a wall, and what keeps one from being played.

use super::cells::{Cell, Cells};
use super::wall::{Material, Wall};

/// Why a wall can't be played.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FaultKind {
    /// The bricks hold on to nothing and would fall before the game starts.
    Loose,
    /// No ball gets to the bricks, which stay in their place, so the wall
    /// could never be cleared.
    OutOfReach,
    /// The wall has no brick that breaks.
    NothingToBreak,
}

/// Something wrong with a wall.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fault {
    /// What.
    pub kind: FaultKind,
    /// The bricks it is about, row by row; none where it is about the wall.
    pub bricks: Vec<Cell>,
}

/// Those of `bricks`, among them the `iron` ones, that hold: a chain of
/// bricks, edge to edge, joins them to the top edge, a side wall or iron.
#[must_use]
pub fn held(bricks: Cells, iron: Cells) -> Cells {
    bricks.joined_to(Cells::TOP.or(Cells::SIDES).or(iron))
}

/// Everything that keeps `wall` from being played; nothing for a good wall.
///
/// # What a ball can reach
///
/// A ball comes from below. It fits through any gap a brick leaves, between
/// two rows as well, but not between two bricks that touch at a corner, and
/// iron stands for good. A brick that breaks stops it only until it is
/// broken, so for what can be reached in the end such a brick is as good as a
/// gap: the ball gets to every cell that a chain of cells without iron, edge
/// to edge, joins to the open field below. A ball in the top row gets into
/// the gap over the wall, and by it to every other cell of that row.
///
/// Falls only take bricks away, so they open ways and shut none. A brick
/// that no ball reaches is walled in by iron, and all that could hold it is
/// walled in with it. It therefore falls at the start, when it is loose, or
/// never.
#[must_use]
pub fn faults(wall: &Wall) -> Vec<Fault> {
    let bricks = wall.cells(|_| true);
    let iron = wall.cells(|material| material == Material::Iron);
    let open = iron.others();
    let from_below = open.joined_to(Cells::LOWEST);
    let reached = if from_below.and(Cells::TOP).is_empty() {
        from_below
    } else {
        open.joined_to(from_below.or(Cells::TOP))
    };
    let loose = bricks.without(held(bricks, iron));
    let breaks = bricks.without(iron);
    let found = [
        (FaultKind::Loose, loose),
        (FaultKind::OutOfReach, breaks.without(reached).without(loose)),
    ];
    let mut faults: Vec<Fault> = found
        .into_iter()
        .filter(|(_, bricks)| !bricks.is_empty())
        .map(|(kind, bricks)| Fault { kind, bricks: bricks.iter().collect() })
        .collect();
    if breaks.is_empty() {
        faults.push(Fault { kind: FaultKind::NothingToBreak, bricks: Vec::new() });
    }
    faults
}
