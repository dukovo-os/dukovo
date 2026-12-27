// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The rules. Each number says how many of its closed neighbors are mines;
//! a rule adds and subtracts up to three such sums, and where the result is
//! as large or as small as its tiles allow, every one of them is decided.
//! The count of mines left does the same for the tiles no number in a chosen
//! set touches.
//!
//! The rules run in rounds, each on what the rounds before it found. To
//! solve a board, a round uses the simplest rules that find anything. To
//! give reasons, a round uses all of them, and keeps for each tile the
//! derivation that needs the fewest steps.

use super::{Budget, Known, Proof, Rule, Step, View};
use crate::rules::Grid;

/// What a number says: `need` mines lie among its first `len` `cells`.
#[derive(Clone, Copy, Debug)]
pub(super) struct Clue {
    pub(super) number: u16,
    pub(super) need: i32,
    pub(super) len: usize,
    pub(super) cells: [u16; 8],
}

impl Clue {
    pub(super) fn cells(&self) -> &[u16] {
        &self.cells[..self.len]
    }

    pub(super) fn touches(&self, other: &Clue) -> bool {
        self.cells().iter().any(|cell| other.cells().contains(cell))
    }
}

/// A conclusion a rule drew in the round at hand.
#[derive(Clone, Debug)]
struct Found {
    rule: Rule,
    numbers: Vec<u16>,
    mines: Vec<u16>,
    safe: Vec<u16>,
    /// The mines [`Rule::Count`] took from the board's.
    counted: Vec<u16>,
}

/// A step as it was taken, with the steps it needs, itself included, as a
/// set of bits.
#[derive(Debug)]
struct Taken {
    found: Found,
    needs: Vec<u64>,
}

/// A board with what has been concluded about its closed tiles.
#[derive(Debug)]
pub(crate) struct Deducer<'a> {
    view: &'a View,
    /// For each tile: whether it is a mine and the step that showed it.
    facts: Vec<Option<(bool, usize)>>,
    taken: Vec<Taken>,
}

/// The words of a set of bits that holds every step: each step shows at
/// least one new tile.
fn words(grid: Grid) -> usize {
    grid.len().div_ceil(64)
}

impl<'a> Deducer<'a> {
    pub(crate) fn new(view: &'a View) -> Deducer<'a> {
        Deducer { view, facts: vec![None; view.tiles.len()], taken: Vec::new() }
    }

    /// Whether the tile at `at` is closed and nothing is concluded about it.
    pub(crate) fn is_unknown(&self, at: usize) -> bool {
        self.view.tiles[at] == Known::Closed && self.facts[at].is_none()
    }

    /// What was concluded about the tile at `at`: true for a mine.
    pub(crate) fn fact(&self, at: usize) -> Option<bool> {
        self.facts[at].map(|(mine, _)| mine)
    }

    /// The tiles known to be mines, shown by the game or concluded.
    fn known_mines(&self) -> Vec<u16> {
        (0..self.view.tiles.len())
            .filter(|&at| self.view.tiles[at] == Known::Mine || self.fact(at) == Some(true))
            // A board has at most 960 tiles.
            .map(|at| at as u16)
            .collect()
    }

    /// The numbers that still have unknown tiles around them.
    pub(super) fn clues(&self) -> Vec<Clue> {
        let grid = self.view.grid;
        let mut clues = Vec::new();
        for (at, &tile) in self.view.tiles.iter().enumerate() {
            let Known::Open(number) = tile else { continue };
            let mut clue =
                Clue { number: at as u16, need: i32::from(number), len: 0, cells: [0; 8] };
            for near in grid.around(at) {
                if self.view.tiles[near] == Known::Mine || self.fact(near) == Some(true) {
                    clue.need -= 1;
                } else if self.is_unknown(near) {
                    clue.cells[clue.len] = near as u16;
                    clue.len += 1;
                }
            }
            if clue.len > 0 {
                clues.push(clue);
            }
        }
        clues
    }

    /// The tiles that one round with the simplest rules that find anything
    /// decides, each with whether it is a mine.
    pub(crate) fn next(view: &View, budget: &mut Budget<'_>) -> Vec<(usize, bool)> {
        let mut deducer = Deducer::new(view);
        if !budget.spend(view.tiles.len() as u64) || !deducer.round(false, budget) {
            return Vec::new();
        }
        (0..view.tiles.len()).filter_map(|at| Some((at, deducer.fact(at)?))).collect()
    }

    /// Concludes all it can, keeping the shortest reason for each tile,
    /// until nothing more follows or the budget ends.
    pub(super) fn run_for_reasons(&mut self, budget: &mut Budget<'_>) {
        while self.round(true, budget) {}
    }

    /// One round, which answers whether it concluded anything.
    fn round(&mut self, reasons: bool, budget: &mut Budget<'_>) -> bool {
        let clues = self.clues();
        let mut neighbors = None;
        let mut found = Vec::new();
        for rule in [Rule::One, Rule::Two, Rule::Three, Rule::Count] {
            match rule {
                Rule::One => one(&clues, budget, &mut found),
                Rule::Two => {
                    let near = neighbors.get_or_insert_with(|| self.neighbors(&clues));
                    two(&clues, near, budget, &mut found);
                }
                Rule::Three => {
                    let near = neighbors.get_or_insert_with(|| self.neighbors(&clues));
                    three(&clues, near, budget, &mut found);
                }
                Rule::Count => self.count(&clues, budget, &mut found),
                Rule::AllWays => {}
            }
            if !reasons && !found.is_empty() {
                break;
            }
        }
        self.apply(found, reasons)
    }

    /// For each clue, the clues that share a tile with it.
    fn neighbors(&self, clues: &[Clue]) -> Vec<Vec<usize>> {
        let mut at_tile: Vec<Vec<usize>> = vec![Vec::new(); self.view.tiles.len()];
        for (number, clue) in clues.iter().enumerate() {
            for &cell in clue.cells() {
                at_tile[usize::from(cell)].push(number);
            }
        }
        clues
            .iter()
            .enumerate()
            .map(|(number, clue)| {
                let mut near: Vec<usize> = clue
                    .cells()
                    .iter()
                    .flat_map(|&cell| at_tile[usize::from(cell)].iter().copied())
                    .filter(|&other| other != number)
                    .collect();
                near.sort_unstable();
                near.dedup();
                near
            })
            .collect()
    }

    /// The mines left, less those that a set of numbers holds in tiles of
    /// their own, lie in the rest of the closed tiles. The sets are picked
    /// greedily, in the orders most likely to use up or spare mines.
    fn count(&self, clues: &[Clue], budget: &mut Budget<'_>, found: &mut Vec<Found>) {
        let unknown: Vec<u16> = (0..self.view.tiles.len())
            .filter(|&at| self.is_unknown(at))
            .map(|at| at as u16)
            .collect();
        let counted = self.known_mines();
        let left = i32::from(self.view.mines) - counted.len() as i32;
        let orders: [fn(&Clue) -> i32; 3] = [
            // The most mines for each tile.
            |clue| -(clue.need * 840 / clue.len as i32),
            // The most tiles without a mine.
            |clue| clue.need - clue.len as i32,
            // The fewest tiles.
            |clue| clue.len as i32,
        ];
        let mut sets = vec![Vec::new()];
        for key in orders {
            let mut order: Vec<&Clue> = clues.iter().collect();
            order.sort_by_key(|clue| key(clue));
            let mut set: Vec<&Clue> = Vec::new();
            for clue in order {
                if !set.iter().any(|taken| taken.touches(clue)) {
                    set.push(clue);
                }
            }
            sets.push(set);
        }
        for set in sets {
            if !budget.spend((unknown.len() + clues.len()) as u64) {
                return;
            }
            let rest: Vec<u16> = unknown
                .iter()
                .copied()
                .filter(|cell| !set.iter().any(|clue| clue.cells().contains(cell)))
                .collect();
            let here = left - set.iter().map(|clue| clue.need).sum::<i32>();
            let (mines, safe) = match here {
                _ if rest.is_empty() => continue,
                0 => (Vec::new(), rest),
                _ if here == rest.len() as i32 => (rest, Vec::new()),
                _ => continue,
            };
            let numbers = set.iter().map(|clue| clue.number).collect();
            found.push(Found { rule: Rule::Count, numbers, mines, safe, counted: counted.clone() });
        }
    }

    /// Takes the round's conclusions as facts, and answers whether any was
    /// new.
    fn apply(&mut self, found: Vec<Found>, reasons: bool) -> bool {
        let needs: Vec<Vec<u64>> = if reasons {
            found.iter().map(|found| self.needs(found)).collect()
        } else {
            vec![Vec::new(); found.len()]
        };
        let size = |needs: &Vec<u64>| needs.iter().map(|word| word.count_ones()).sum::<u32>();
        let mut order: Vec<usize> = (0..found.len()).collect();
        // Shortest first, and the simplest among those.
        order.sort_by_key(|&at| (size(&needs[at]), found[at].rule));
        let before = self.taken.len();
        for at in order {
            let mut found = found[at].clone();
            found.mines.retain(|&cell| self.is_unknown(usize::from(cell)));
            found.safe.retain(|&cell| self.is_unknown(usize::from(cell)));
            if found.mines.is_empty() && found.safe.is_empty() {
                continue;
            }
            let step = self.taken.len();
            for &cell in &found.mines {
                self.facts[usize::from(cell)] = Some((true, step));
            }
            for &cell in &found.safe {
                self.facts[usize::from(cell)] = Some((false, step));
            }
            let mut needs = needs[at].clone();
            if reasons {
                needs[step / 64] |= 1 << (step % 64);
            }
            self.taken.push(Taken { found, needs });
        }
        self.taken.len() > before
    }

    /// The earlier steps a conclusion stands on: those that showed a tile
    /// beside one of its numbers, or a mine it counted.
    fn needs(&self, found: &Found) -> Vec<u64> {
        let mut needs = vec![0; words(self.view.grid)];
        let mut add = |step: usize| {
            for (word, other) in needs.iter_mut().zip(&self.taken[step].needs) {
                *word |= other;
            }
        };
        for &number in &found.numbers {
            for near in self.view.grid.around(usize::from(number)) {
                if let Some((_, step)) = self.facts[near] {
                    add(step);
                }
            }
        }
        if found.rule == Rule::Count {
            for &(mine, step) in self.facts.iter().flatten() {
                // That the rest are all mines holds only with the safe tiles
                // left out of the rest.
                if mine || !found.mines.is_empty() {
                    add(step);
                }
            }
        }
        needs
    }

    /// A proof for each tile concluded, the shortest first.
    pub(super) fn proofs(&self) -> Vec<Proof> {
        let grid = self.view.grid;
        let cells = |list: &[u16]| list.iter().map(|&c| grid.cell(usize::from(c))).collect();
        let steps: Vec<Step> = self
            .taken
            .iter()
            .map(|Taken { found, .. }| Step {
                rule: found.rule,
                numbers: cells(&found.numbers),
                mines: cells(&found.mines),
                safe: cells(&found.safe),
                counted: cells(&found.counted),
            })
            .collect();
        let mut proofs: Vec<Proof> = self
            .facts
            .iter()
            .enumerate()
            .filter_map(|(at, fact)| {
                let (mine, step) = (*fact)?;
                let needs = &self.taken[step].needs;
                let steps = (0..=step)
                    .filter(|&s| needs.get(s / 64).is_some_and(|word| word & (1 << (s % 64)) != 0))
                    .map(|s| steps[s].clone())
                    .collect();
                Some(Proof { cell: grid.cell(at), mine, steps })
            })
            .collect();
        proofs.sort_by_key(|proof| {
            (proof.steps.len(), proof.steps.iter().map(|step| step.rule).max())
        });
        proofs
    }
}

fn one(clues: &[Clue], budget: &mut Budget<'_>, found: &mut Vec<Found>) {
    for clue in clues {
        if !budget.spend(1) {
            return;
        }
        bound(Rule::One, &[(clue, 1)], found);
    }
}

fn two(clues: &[Clue], neighbors: &[Vec<usize>], budget: &mut Budget<'_>, found: &mut Vec<Found>) {
    for (first, clue) in clues.iter().enumerate() {
        for &second in neighbors[first].iter().filter(|&&second| second > first) {
            if !budget.spend(1) {
                return;
            }
            bound(Rule::Two, &[(clue, 1), (&clues[second], -1)], found);
        }
    }
}

fn three(
    clues: &[Clue],
    neighbors: &[Vec<usize>],
    budget: &mut Budget<'_>,
    found: &mut Vec<Found>,
) {
    for (middle, clue) in clues.iter().enumerate() {
        let near = &neighbors[middle];
        for (at, &first) in near.iter().enumerate() {
            for &second in &near[at + 1..] {
                if !budget.spend(1) {
                    return;
                }
                for (a, b) in [(-1, -1), (-1, 1), (1, -1)] {
                    bound(
                        Rule::Three,
                        &[(clue, 1), (&clues[first], a), (&clues[second], b)],
                        found,
                    );
                }
            }
        }
    }
}

/// Adds the numbers of `terms` with their signs. Where the sum is the most or
/// the least its tiles can give, each tile with a part in it is decided.
fn bound(rule: Rule, terms: &[(&Clue, i32)], found: &mut Vec<Found>) {
    // Three numbers touch at most 24 tiles.
    let mut parts = [(0u16, 0i32); 24];
    let mut len = 0;
    let mut sum = 0;
    for &(clue, sign) in terms {
        sum += sign * clue.need;
        for &cell in clue.cells() {
            match parts[..len].iter_mut().find(|part| part.0 == cell) {
                Some(part) => part.1 += sign,
                None => {
                    parts[len] = (cell, sign);
                    len += 1;
                }
            }
        }
    }
    let parts = &parts[..len];
    let most: i32 = parts.iter().map(|&(_, part)| part.max(0)).sum();
    let least: i32 = parts.iter().map(|&(_, part)| part.min(0)).sum();
    // A sum of tiles that can only be 0 says nothing.
    if most == least || (sum != most && sum != least) {
        return;
    }
    let high = sum == most;
    let pick = |mine: bool| -> Vec<u16> {
        parts
            .iter()
            .filter(|&&(_, part)| part != 0 && (part > 0) == (mine == high))
            .map(|&(cell, _)| cell)
            .collect()
    };
    let numbers = terms.iter().map(|&(clue, _)| clue.number).collect();
    found.push(Found { rule, numbers, mines: pick(true), safe: pick(false), counted: Vec::new() });
}
