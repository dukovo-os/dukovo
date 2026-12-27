// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! "Why?" after a loss: what could have been known before the press that
//! lost. It is worked out from the numbers that were open then, never from
//! where the mines lie, and holds no words.
//!
//! The window says, in this order: that the tile pressed could have been
//! known as a mine, if [`Why::mine`] is there; the safe tile that was
//! certain, if [`Why::safe`] is there; and when neither is, that the press
//! was bad luck, with [`Why::likely`].
//!
//! Without [`Why::likely`] the search of every way did not finish, as on a
//! large board whose open numbers have more than 120 closed tiles linked
//! beside them. A tile only that search shows to be certain may then be
//! missing, so the window must not say that none was certain.

use std::sync::atomic::{AtomicBool, Ordering};

use super::game::State;
use super::{Cell, Game, Status};
use crate::solver::{Budget, Known, Odds, Proof, Rule, Step, View, odds, prove};

/// The most steps a reason is told in.
const MOST_STEPS: usize = 4;

/// The steps the rules may take, and the search after them.
const STEPS: u64 = 5_000_000;

/// A way to have known something.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reason {
    /// The open numbers to ring: those of all the steps, each once.
    pub rings: Vec<Cell>,
    /// The tiles the steps show to be safe.
    pub safe: Vec<Cell>,
    /// One to four steps in the order to tell them. A step of
    /// [`Rule::AllWays`] with no numbers follows from the count of mines
    /// alone.
    pub steps: Vec<Step>,
}

/// What could have been known before the press that lost.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Why {
    /// The mine pressed.
    pub pressed: Cell,
    /// How the tile pressed could have been known as a mine.
    pub mine: Option<Reason>,
    /// How some tile could have been known as safe.
    pub safe: Option<Reason>,
    /// In how many of how many ways the tile pressed was a mine, unless the
    /// board had too many ways to count.
    pub likely: Option<(u128, u128)>,
    /// The same for the closed tile that was least likely a mine.
    pub least: Option<(u128, u128)>,
}

impl Game {
    /// Why the game was lost. None while it isn't, or when `stop` is set
    /// before the answer is there. It can take a while on a large board.
    #[must_use]
    pub fn why(&self, stop: &AtomicBool) -> Option<Why> {
        let Status::Lost(pressed) = self.status else { return None };
        let view = self.view_before();
        let proofs = prove(&view, &mut Budget::new(STEPS, stop));
        let odds = odds(&view, &mut Budget::new(STEPS, stop));
        let mine = proofs
            .iter()
            .find(|proof| proof.cell == pressed && proof.mine)
            .map(|proof| told(&view, proof))
            .or_else(|| certain(&view, odds.as_ref()?, |cell| cell == pressed, true));
        // The proofs come shortest first.
        let safe = proofs
            .iter()
            .find(|proof| !proof.mine)
            .map(|proof| told(&view, proof))
            .or_else(|| certain(&view, odds.as_ref()?, |_| true, false));
        let likely = odds.as_ref().map(|odds| odds.likely(pressed));
        // All tiles are counted over the same ways.
        let least = odds.as_ref().and_then(|odds| {
            let closed = (0..view.tiles.len()).filter(|&at| view.tiles[at] == Known::Closed);
            closed.map(|at| odds.likely(view.grid.cell(at))).min()
        });
        (!stop.load(Ordering::Relaxed)).then_some(Why { pressed, mine, safe, likely, least })
    }

    /// The board as it was known before the press that lost, which opened
    /// nothing.
    fn view_before(&self) -> View {
        let tiles = self.tiles.iter().enumerate().map(|(at, &state)| match state {
            State::Open => Known::Open(self.number_at(at)),
            State::Marked => Known::Mine,
            State::Closed | State::Flagged => Known::Closed,
        });
        View { grid: self.grid(), mines: self.size.mines(), tiles: tiles.collect() }
    }
}

/// A proof as it is told. One of too many steps becomes a single step over
/// all the numbers it stands on.
fn told(view: &View, proof: &Proof) -> Reason {
    let steps = if let [step] = &proof.steps[..] {
        one_by_one(view, step).unwrap_or_else(|| proof.steps.clone())
    } else if proof.steps.len() <= MOST_STEPS {
        proof.steps.clone()
    } else {
        let (mines, safe) = if proof.mine {
            (vec![proof.cell], Vec::new())
        } else {
            (Vec::new(), vec![proof.cell])
        };
        let mut numbers: Vec<Cell> =
            proof.steps.iter().flat_map(|step| step.numbers.iter().copied()).collect();
        numbers.sort_unstable();
        numbers.dedup();
        vec![Step { rule: Rule::AllWays, numbers, mines, safe, counted: Vec::new() }]
    };
    reason(steps)
}

/// A step over two numbers as two steps over one, which are easier to follow:
/// where all that one of them touches are its mines, and those are all that
/// the other has.
fn one_by_one(view: &View, step: &Step) -> Option<Vec<Step>> {
    let &[one, other] = &step.numbers[..] else { return None };
    if step.rule != Rule::Two || step.safe.is_empty() {
        return None;
    }
    let around = |cell: Cell, known: Known| -> Vec<Cell> {
        let grid = view.grid;
        let tiles = grid.around(grid.index(cell)).filter(|&at| view.tiles[at] == known);
        tiles.map(|at| grid.cell(at)).collect()
    };
    // The mines still to find around a number.
    let left = |cell: Cell| match view.tiles[view.grid.index(cell)] {
        Known::Open(mines) => usize::from(mines).checked_sub(around(cell, Known::Mine).len()),
        Known::Closed | Known::Mine => None,
    };
    [(one, other), (other, one)].into_iter().find_map(|(first, second)| {
        let mines = around(first, Known::Closed);
        let touched = around(second, Known::Closed);
        let shared = touched.iter().filter(|cell| mines.contains(cell)).count();
        if left(first) != Some(mines.len()) || left(second) != Some(shared) {
            return None;
        }
        let of = |number: Cell, mines: Vec<Cell>, safe: Vec<Cell>| Step {
            rule: Rule::One,
            numbers: vec![number],
            mines,
            safe,
            counted: Vec::new(),
        };
        Some(vec![of(first, mines, Vec::new()), of(second, Vec::new(), step.safe.clone())])
    })
}

fn reason(steps: Vec<Step>) -> Reason {
    let mut rings: Vec<Cell> = Vec::new();
    for &number in steps.iter().flat_map(|step| &step.numbers) {
        if !rings.contains(&number) {
            rings.push(number);
        }
    }
    let safe = steps.iter().flat_map(|step| &step.safe).copied().collect();
    Reason { rings, safe, steps }
}

/// What only the search of every way shows: the first closed tile that
/// `wanted` picks and is certainly a mine, or certainly safe, with the others
/// that the same numbers decide alike.
fn certain(view: &View, odds: &Odds, wanted: impl Fn(Cell) -> bool, mine: bool) -> Option<Reason> {
    let closed = |at: &usize| view.tiles[*at] == Known::Closed;
    let decided = |cell: Cell| {
        let (some, all) = odds.likely(cell);
        if mine { some == all } else { some == 0 }
    };
    let found = (0..view.tiles.len())
        .filter(closed)
        .map(|at| view.grid.cell(at))
        .find(|&cell| wanted(cell) && decided(cell))?;
    let numbers = odds.numbers(found).to_vec();
    let alike: Vec<Cell> = (0..view.tiles.len())
        .filter(closed)
        .map(|at| view.grid.cell(at))
        .filter(|&cell| wanted(cell) && decided(cell) && odds.numbers(cell) == numbers)
        .collect();
    let (mines, safe) = if mine { (alike, Vec::new()) } else { (Vec::new(), alike) };
    Some(reason(vec![Step { rule: Rule::AllWays, numbers, mines, safe, counted: Vec::new() }]))
}
