// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Every way the mines can lie, counted. The closed tiles beside numbers fall
//! into parts that share no number, each searched by itself; the tiles beside
//! no number are all alike, so the mines that the parts leave can lie among
//! them in as many ways as there are to pick that many.
//!
//! Within a part, tiles beside the same numbers are alike too, so the search
//! chooses only how many of each such group are mines.

use super::big::{Big, choose};
use super::deduce::{Clue, Deducer};
use super::{Budget, Known, View};
use crate::rules::{Cell, Grid};

/// How likely each tile is to be a mine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Odds {
    grid: Grid,
    ways: Vec<(u128, u128)>,
    /// For each closed tile beside a number, the numbers of its part.
    parts: Vec<Vec<Cell>>,
}

impl Odds {
    /// In how many ways the tile at `cell`, which is on the board, is a mine,
    /// and how many ways there are in all. Past 128 bits both lose their
    /// lowest ones, but a tile that may be a mine or may not never looks
    /// certain.
    #[must_use]
    pub fn likely(&self, cell: Cell) -> (u128, u128) {
        self.ways[self.grid.index(cell)]
    }

    /// The numbers that bear on the tile at `cell`: those of the tiles linked
    /// with it. Empty for a tile beside no number, which only the count of
    /// mines bears on.
    #[must_use]
    pub fn numbers(&self, cell: Cell) -> &[Cell] {
        &self.parts[self.grid.index(cell)]
    }
}

/// Tiles beside the same numbers.
struct Group {
    cells: Vec<usize>,
    clues: Vec<usize>,
}

/// A part's ways by the mines in it, and for each group the mines in it
/// summed over those ways.
struct Part {
    groups: Vec<Group>,
    ways: Vec<u128>,
    mined: Vec<Vec<u128>>,
}

/// The state of a part's search.
struct Search<'a, 'b> {
    clues: &'a [Clue],
    budget: &'a mut Budget<'b>,
    /// For each clue the mines placed and the tiles not yet decided.
    placed: Vec<i32>,
    open: Vec<i32>,
    chosen: Vec<usize>,
}

/// Searches every way. None when the budget ends first, or when the view can
/// not be: no way fits its numbers.
#[must_use]
pub fn odds(view: &View, budget: &mut Budget<'_>) -> Option<Odds> {
    let deducer = Deducer::new(view);
    let clues = deducer.clues();
    let known = view.tiles.iter().filter(|&&tile| tile == Known::Mine).count();
    let left = usize::from(view.mines).checked_sub(known)?;
    let mut parts = Vec::new();
    for members in linked(view.tiles.len(), &clues) {
        parts.push((search(&clues, &members, budget)?, members));
    }
    let beside: usize = parts.iter().flat_map(|(p, _)| &p.groups).map(|g| g.cells.len()).sum();
    let closed = (0..view.tiles.len()).filter(|&at| deducer.is_unknown(at)).count();
    combine(view, &clues, &parts, closed - beside, left)
}

/// The clues in sets that share no tile with each other, each in an order in
/// which one follows a neighbor.
fn linked(tiles: usize, clues: &[Clue]) -> Vec<Vec<usize>> {
    let mut at_tile: Vec<Vec<usize>> = vec![Vec::new(); tiles];
    for (number, clue) in clues.iter().enumerate() {
        for &cell in clue.cells() {
            at_tile[usize::from(cell)].push(number);
        }
    }
    let mut taken = vec![false; clues.len()];
    let mut sets = Vec::new();
    for first in 0..clues.len() {
        if std::mem::replace(&mut taken[first], true) {
            continue;
        }
        let mut set = vec![first];
        let mut next = 0;
        while let Some(&clue) = set.get(next) {
            next += 1;
            for &cell in clues[clue].cells() {
                for &other in &at_tile[usize::from(cell)] {
                    if !std::mem::replace(&mut taken[other], true) {
                        set.push(other);
                    }
                }
            }
        }
        sets.push(set);
    }
    sets
}

fn search(clues: &[Clue], members: &[usize], budget: &mut Budget<'_>) -> Option<Part> {
    let mut beside: Vec<(usize, Vec<usize>)> = Vec::new();
    for &clue in members {
        for &cell in clues[clue].cells() {
            let cell = usize::from(cell);
            match beside.iter_mut().find(|(at, _)| *at == cell) {
                Some((_, numbers)) => numbers.push(clue),
                None => beside.push((cell, vec![clue])),
            }
        }
    }
    let mut groups: Vec<Group> = Vec::new();
    for (cell, numbers) in beside {
        match groups.iter_mut().find(|group| group.clues == numbers) {
            Some(group) => group.cells.push(cell),
            None => groups.push(Group { cells: vec![cell], clues: numbers }),
        }
    }
    let tiles: usize = groups.iter().map(|group| group.cells.len()).sum();
    // Past 120 tiles the counts might not fit 128 bits, and the search would
    // not end within a budget anyway.
    if tiles > 120 {
        return None;
    }
    let mut part =
        Part { ways: vec![0; tiles + 1], mined: vec![vec![0; tiles + 1]; groups.len()], groups };
    let mut open = vec![0; clues.len()];
    for &clue in members {
        open[clue] = clues[clue].len as i32;
    }
    let mut search =
        Search { clues, budget, placed: vec![0; clues.len()], open, chosen: Vec::new() };
    search.step(&mut part, 0, 1).then_some(part)
}

impl Search<'_, '_> {
    /// Chooses the mines of the next group, with `mines` chosen so far in
    /// `weight` ways. False when the budget ends.
    fn step(&mut self, part: &mut Part, mines: usize, weight: u128) -> bool {
        if !self.budget.spend(1) {
            return false;
        }
        let at = self.chosen.len();
        let Some(group) = part.groups.get(at) else {
            part.ways[mines] += weight;
            for (mined, &count) in part.mined.iter_mut().zip(&self.chosen) {
                mined[mines] += weight * count as u128;
            }
            return true;
        };
        let size = group.cells.len();
        let numbers = group.clues.clone();
        // The ways to pick `count` of the group's tiles.
        let mut picks = 1u128;
        for count in 0..=size {
            if count > 0 {
                picks = picks * (size - count + 1) as u128 / count as u128;
            }
            let fits = numbers.iter().all(|&clue| {
                let placed = self.placed[clue] + count as i32;
                let rest = self.open[clue] - size as i32;
                placed <= self.clues[clue].need && placed + rest >= self.clues[clue].need
            });
            if !fits {
                continue;
            }
            for &clue in &numbers {
                self.placed[clue] += count as i32;
                self.open[clue] -= size as i32;
            }
            self.chosen.push(count);
            let going = self.step(part, mines + count, weight * picks);
            self.chosen.pop();
            for &clue in &numbers {
                self.placed[clue] -= count as i32;
                self.open[clue] += size as i32;
            }
            if !going {
                return false;
            }
        }
        true
    }
}

/// The ways of two sets of tiles together, by the mines in them.
fn together(a: &[Big], b: &[Big], most: usize) -> Vec<Big> {
    let mut sum = vec![Big::default(); (a.len() + b.len() - 1).min(most + 1)];
    for (i, x) in a.iter().enumerate().filter(|(_, x)| !x.is_zero()) {
        for (j, y) in b.iter().enumerate() {
            if let Some(slot) = sum.get_mut(i + j) {
                slot.add(&x.times(y));
            }
        }
    }
    sum
}

/// The ratio of `some` to `all`, which is not 0, in 128 bits each.
fn ratio(some: &Big, all: &Big) -> (u128, u128) {
    let shift = all.bits().saturating_sub(128);
    let whole = all.shifted(shift);
    let mut part = some.shifted(shift);
    if !some.is_zero() {
        part = part.max(1);
    }
    if some != all {
        part = part.min(whole - 1);
    }
    (part, whole)
}

/// What the parts hold together, with the tiles beside no number.
struct Whole {
    /// The ways of the parts before each part, by their mines, and after it.
    before: Vec<Vec<Big>>,
    after: Vec<Vec<Big>>,
    /// The ways the tiles beside no number take the mines that a number of
    /// mines in the parts leaves.
    among: Vec<Big>,
    all: Big,
    /// The ways in which one tile beside no number is a mine.
    far: Big,
}

impl Whole {
    /// None when no way fits.
    fn of(parts: &[(Part, Vec<usize>)], elsewhere: usize, left: usize) -> Option<Whole> {
        let own: Vec<Vec<Big>> =
            parts.iter().map(|(p, _)| p.ways.iter().map(|&w| Big::from(w)).collect()).collect();
        let mut before = vec![vec![Big::from(1)]];
        for ways in &own {
            before.push(together(&before[before.len() - 1], ways, left));
        }
        let mut after = vec![vec![Big::from(1)]];
        for ways in own.iter().rev() {
            after.push(together(&after[after.len() - 1], ways, left));
        }
        after.reverse();
        let among: Vec<Big> = (0..=left).map(|mines| choose(elsewhere, left - mines)).collect();
        let (mut all, mut far) = (Big::default(), Big::default());
        for (mines, ways) in before[parts.len()].iter().enumerate() {
            all.add(&ways.times(&among[mines]));
            if elsewhere > 0 && mines < left {
                far.add(&ways.times(&choose(elsewhere - 1, left - mines - 1)));
            }
        }
        (!all.is_zero()).then_some(Whole { before, after, among, all, far })
    }

    /// For each count of mines in the part numbered `at`, the ways the rest
    /// of the board can lie.
    fn beside(&self, at: usize, counts: usize, left: usize) -> Vec<Big> {
        let others = together(&self.before[at], &self.after[at + 1], left);
        (0..counts)
            .map(|mines| {
                let mut sum = Big::default();
                for (other, ways) in others.iter().enumerate() {
                    if let Some(among) = self.among.get(mines + other) {
                        sum.add(&ways.times(among));
                    }
                }
                sum
            })
            .collect()
    }
}

fn combine(
    view: &View,
    clues: &[Clue],
    parts: &[(Part, Vec<usize>)],
    elsewhere: usize,
    left: usize,
) -> Option<Odds> {
    let whole = Whole::of(parts, elsewhere, left)?;
    let grid = view.grid;
    let nothing = Big::default();
    let mut ways: Vec<(u128, u128)> = view
        .tiles
        .iter()
        .map(|&tile| match tile {
            Known::Closed => ratio(&whole.far, &whole.all),
            Known::Mine => (1, 1),
            Known::Open(_) => ratio(&nothing, &whole.all),
        })
        .collect();
    let mut numbers = vec![Vec::new(); view.tiles.len()];
    for (at, (part, members)) in parts.iter().enumerate() {
        let rest = whole.beside(at, part.ways.len(), left);
        let named: Vec<Cell> =
            members.iter().map(|&c| grid.cell(usize::from(clues[c].number))).collect();
        for (group, mined) in part.groups.iter().zip(&part.mined) {
            let mut some = Big::default();
            for (count, &mines) in mined.iter().enumerate() {
                some.add(&Big::from(mines).times(&rest[count]));
            }
            // Its tiles are alike, so each has an equal share.
            some.divide(group.cells.len() as u64);
            for &cell in &group.cells {
                ways[cell] = ratio(&some, &whole.all);
                numbers[cell].clone_from(&named);
            }
        }
    }
    Some(Odds { grid, ways, parts: numbers })
}
