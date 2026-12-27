// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The way to win a table: [`solve`], and what is made of it: the [`hint`],
//! the [`last_winnable`] moment and the deals that can be won.
//!
//! The search goes over the positions it has not met, the ones that look
//! best first. In Klondike and FreeCell it takes up the best of all that
//! wait, in TriPeaks and Pyramid the deepest, and in Spider, where the ways
//! are long and wide, it keeps the best few of each depth and each number of
//! rows still to be dealt. It reads the whole table, face-down cards too, and
//! says only whether and how a game can be won. Its budget is a
//! number of positions and it does not ask the clock, so it answers the same
//! on every computer, and a day's deal is the same for everybody. It holds
//! less than 64 MiB, and looks at its stop flag before every position, so it
//! ends within a few milliseconds of being told to.
//!
//! It says [`Answer::CannotBeWon`] only when it has been through every
//! position, and of Spider only when every row is dealt and no table was put
//! aside: nothing is left out of the moves but what gives a position met
//! before, a king's column moved to another empty one, say, and what can
//! never come to a win. When a search goes wrong, keep the deal and the
//! moves and solve that table in a test.

mod search;
mod seen_set;
mod steps;

#[cfg(test)]
mod tests;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use dukui::Random;
use dukui::time::Date;

use crate::rules::{Choice, Deal, History, Kind, Move, Table};

/// The positions looked at to tell whether a moment of a game can be won
/// from: many moments are looked at one after another.
pub const MOMENT_BUDGET: u32 = 20_000;

/// Stops the searches of whoever holds it: each when the next begins, and the
/// last with its holder.
#[derive(Debug, Default)]
pub struct Stop(Arc<AtomicBool>);

impl Stop {
    /// Stops the searches that were begun, and answers the flag of the next.
    pub fn renew(&mut self) -> Arc<AtomicBool> {
        self.stop();
        self.0 = Arc::default();
        self.flag()
    }

    /// The flag of a search beside those that go on.
    #[must_use]
    pub fn flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.0)
    }

    /// Stops the searches that were begun.
    pub fn stop(&self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

impl Drop for Stop {
    fn drop(&mut self) {
        self.stop();
    }
}

/// What a search found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    /// These moves win.
    Won(Vec<Move>),
    /// No moves win.
    CannotBeWon,
    /// The search ended before it found a way or saw them all.
    NotFound,
}

/// A move to show a person.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hint {
    /// The move.
    pub mv: Move,
    /// Whether it is on a way that wins. Else it only looks sensible.
    pub wins: bool,
}

/// The latest moment of a game found to win from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Winnable {
    /// The moment.
    pub moment: usize,
    /// Whether it is certain that no later moment can be won from.
    pub sure: bool,
}

/// Looks for a way to win `table` in at most `budget` positions, until
/// `stop` is set. Spider looks at no more than about a million positions and
/// the others, which hold more of each, at 120,000.
#[must_use]
pub fn solve(table: &Table, budget: u32, stop: &AtomicBool) -> Answer {
    if table.won() {
        return Answer::Won(Vec::new());
    }
    match table.choice().kind() {
        Kind::Spider => search::beam(table, budget, stop),
        _ => search::best_first(table, budget, stop),
    }
}

/// The move to show: the first of a way that wins, if one is found, else the
/// one the search would try first. None when nothing can be moved.
#[must_use]
pub fn hint(table: &Table, stop: &AtomicBool) -> Option<Hint> {
    if table.stuck() {
        return None;
    }
    if let Answer::Won(moves) = solve(table, hint_budget(table.choice().kind()), stop) {
        return moves.first().map(|&mv| Hint { mv, wins: true });
    }
    let mut steps = Vec::new();
    steps::of(table, &mut steps);
    let mut moves = Vec::new();
    match steps.first() {
        Some(step) => step.moves(&mut moves),
        // A position that is lost has no step, and still a move.
        None => moves = table.moves(),
    }
    moves.first().map(|&mv| Hint { mv, wins: false })
}

/// The latest moment, up to the one at hand, from which a way to win is
/// found. A way to win from a moment is one from every moment before it, so
/// the search goes from the end backward in steps that double and then halves
/// the gap. A moment of which it cannot tell says nothing of the others, and
/// from there it goes back one moment at a time. None when not even the deal
/// is found to be won, or when stopped.
#[must_use]
pub fn last_winnable(history: &History, stop: &AtomicBool) -> Option<Winnable> {
    let answer = |moment| solve(&history.table_at(moment), MOMENT_BUDGET, stop);
    let end = history.at();
    // The earliest moment from which it is certain that nothing wins.
    let mut lost = end + 1;
    let mut won = None;
    let mut back = 0;
    while won.is_none() && !stop.load(Ordering::Relaxed) {
        let moment = end.saturating_sub(back);
        match answer(moment) {
            Answer::Won(_) => won = Some(moment),
            Answer::CannotBeWon => lost = moment,
            Answer::NotFound => {}
        }
        if moment == 0 {
            break;
        }
        back = (back * 2).max(1);
    }
    while let Some(below) = won
        && lost > below + 1
    {
        let middle = below.midpoint(lost);
        match answer(middle) {
            Answer::Won(_) => won = Some(middle),
            Answer::CannotBeWon => lost = middle,
            Answer::NotFound => break,
        }
    }
    let later = (won.map_or(0, |moment| moment + 1)..lost)
        .rev()
        .take_while(|_| !stop.load(Ordering::Relaxed))
        .find(|&moment| matches!(answer(moment), Answer::Won(_)));
    let moment = later.or(won)?;
    let sure = moment == end || moment + 1 == lost;
    (!stop.load(Ordering::Relaxed)).then_some(Winnable { moment, sure })
}

/// The positions looked at for a hint, for which a person waits: about as
/// many as take a tenth of a second. Spider's search is narrow, and finds
/// next to nothing with fewer.
fn hint_budget(kind: Kind) -> u32 {
    match kind {
        Kind::Spider => 120_000,
        _ => 50_000,
    }
}

/// The positions a deal is given to show that it can be won. A deal that
/// takes more is passed over: the next one costs less than looking further.
/// The `measure` test tells what these find and how long it takes.
fn deal_budget(kind: Kind) -> u32 {
    match kind {
        Kind::Klondike | Kind::TriPeaks => 10_000,
        Kind::FreeCell => 20_000,
        Kind::Spider => 120_000,
        Kind::Pyramid => 5_000,
    }
}

/// The first deal of `choice` that can be won among those `random` draws.
/// None when stopped.
#[must_use]
pub fn winnable(choice: Choice, random: &mut Random, stop: &AtomicBool) -> Option<Deal> {
    let budget = deal_budget(choice.kind());
    while !stop.load(Ordering::Relaxed) {
        let deal = Deal::draw(choice, random);
        if matches!(solve(&Table::new(deal), budget, stop), Answer::Won(_)) {
            return Some(deal);
        }
    }
    None
}

/// The deal of `day`, the same for everybody, which can always be won: the
/// solitaires take turns, each with its first choices. None when stopped.
#[must_use]
pub fn today(day: Date, stop: &AtomicBool) -> Option<Deal> {
    let mut random = Random::for_day(day, "suits");
    winnable(Choice::first(Kind::of_day(day)), &mut random, stop)
}
