// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The two ways a search goes through the positions.

use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::sync::atomic::{AtomicBool, Ordering};

use super::Answer;
use super::seen_set::SeenSet;
use super::steps::{self, Step};
use crate::rules::{Move, Pile, Table};

/// The most positions [`best_first`] looks at: it holds the table of each,
/// about 450 bytes.
const MOST_HELD: u32 = 120_000;
/// The most positions [`beam`] looks at, whose set takes 32 MiB.
const MOST_POSITIONS: u32 = 1 << 20;
/// The positions of a budget for each table [`beam`] keeps at a depth.
const PER_WIDTH: u32 = 16_000;
/// The fewest and most tables [`beam`] keeps at a depth for each number of
/// rows still to be dealt.
const WIDTHS: (u32, u32) = (2, 64);

/// The positions found, each by the one it came from and the step taken.
struct Ways {
    met: SeenSet,
    from: Vec<(u32, Step)>,
    key: Vec<u8>,
}

impl Ways {
    fn new(table: &Table, budget: u32) -> Ways {
        let mut ways = Ways {
            met: SeenSet::new(budget),
            // The first is the start, which no step led to.
            from: vec![(0, Step::plain(Move::Stock))],
            key: Vec::new(),
        };
        ways.is_new(table);
        ways
    }

    fn is_new(&mut self, table: &Table) -> bool {
        self.key.clear();
        table.encode(true, &mut self.key);
        self.met.insert(&self.key)
    }

    fn add(&mut self, parent: u32, step: Step) -> u32 {
        self.from.push((parent, step));
        (self.from.len() - 1) as u32
    }

    /// The moves from the start to the position `at`, and then `last`.
    fn moves(&self, mut at: u32, last: Step) -> Vec<Move> {
        let mut steps = vec![last];
        while at > 0 {
            let (parent, step) = self.from[at as usize];
            steps.push(step);
            at = parent;
        }
        let mut moves = Vec::new();
        for step in steps.iter().rev() {
            step.moves(&mut moves);
        }
        moves
    }
}

/// Takes up the most promising position of all that wait, until none does.
pub(super) fn best_first(table: &Table, budget: u32, stop: &AtomicBool) -> Answer {
    let budget = budget.min(MOST_HELD);
    let mut ways = Ways::new(table, budget);
    // Each position's table and depth, by its number.
    // Room for all at once, so that growing never holds them twice.
    let mut held = Vec::with_capacity(budget as usize);
    held.push((*table, 0_u32));
    let mut waiting = BinaryHeap::from([(0, 0_u32)]);
    let mut steps = Vec::new();
    while let Some((_, at)) = waiting.pop() {
        if stop.load(Ordering::Relaxed) {
            return Answer::NotFound;
        }
        let (table, depth) = held[at as usize];
        steps.clear();
        steps::of(&table, &mut steps);
        for (order, &step) in steps.iter().enumerate() {
            let mut next = table;
            step.make(&mut next);
            if next.won() {
                return Answer::Won(ways.moves(at, step));
            }
            if !ways.is_new(&next) {
                continue;
            }
            if ways.met.len() >= budget {
                return Answer::NotFound;
            }
            // Of two as promising, the step listed first is taken up first.
            let promise = steps::promise(&next, depth + 1) * 1024 - order as i64;
            waiting.push((promise, ways.add(at, step)));
            held.push((next, depth + 1));
        }
    }
    Answer::CannotBeWon
}

/// Goes down a depth at a time, keeping at each the most promising tables,
/// the same number for each number of rows still in the stock, so that a row
/// dealt, which spoils a table for a while, is not dropped for it.
pub(super) fn beam(table: &Table, budget: u32, stop: &AtomicBool) -> Answer {
    let budget = budget.min(MOST_POSITIONS);
    let width = (budget / PER_WIDTH).clamp(WIDTHS.0, WIDTHS.1);
    let mut ways = Ways::new(table, budget);
    let mut depth = vec![(*table, 0_u32)];
    let mut steps = Vec::new();
    // Columns in another order count as the same position, which is not so
    // while a row is left that falls on them in their order.
    let mut put_aside = table.len(Pile::Stock) > 0;
    while !depth.is_empty() {
        let mut below = Vec::new();
        for &(table, at) in &depth {
            if stop.load(Ordering::Relaxed) {
                return Answer::NotFound;
            }
            steps.clear();
            steps::of(&table, &mut steps);
            for &step in &steps {
                let mut next = table;
                step.make(&mut next);
                if next.won() {
                    return Answer::Won(ways.moves(at, step));
                }
                if !ways.is_new(&next) {
                    continue;
                }
                if ways.met.len() >= budget {
                    return Answer::NotFound;
                }
                below.push((steps::promise(&next, 0), next, at, step));
            }
        }
        // The tables stay where they are, as moving them takes long. Stable,
        // so tables as promising keep the order they were found in.
        let mut order: Vec<usize> = (0..below.len()).collect();
        order.sort_by_key(|&n| Reverse(below[n].0));
        // By the rows still to be dealt, at most five.
        let mut kept = [0_u32; 6];
        depth.clear();
        for n in order {
            let (_, next, parent, step) = below[n];
            let rows = usize::from(next.len(Pile::Stock).div_ceil(10)).min(5);
            if kept[rows] < width {
                kept[rows] += 1;
                depth.push((next, ways.add(parent, step)));
            } else {
                put_aside = true;
            }
        }
    }
    if put_aside { Answer::NotFound } else { Answer::CannotBeWon }
}
