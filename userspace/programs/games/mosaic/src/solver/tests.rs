// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The rules by example, and every reason and likelihood against every way
//! the mines of a small board can lie.

use std::collections::BTreeMap;
use std::sync::atomic::AtomicBool;

use dukui::Random;

use super::{Budget, Known, Proof, Rule, Step, View, odds, prove};
use crate::rules::{Cell, Grid};

mod worlds;

static GO: AtomicBool = AtomicBool::new(false);

/// Trying every layout is slow in a debug build.
const BOARDS: u32 = if cfg!(debug_assertions) { 1 } else { 10 };

fn budget() -> Budget<'static> {
    Budget::new(u64::MAX, &GO)
}

/// A view of `rows`: a digit is an open number, `.` a closed tile, `x` a mine
/// the game showed.
fn view(mines: u16, rows: &[&str]) -> View {
    let grid = Grid { columns: rows[0].len() as u8, rows: rows.len() as u8 };
    let tiles = rows
        .iter()
        .flat_map(|row| row.chars())
        .map(|letter| match letter {
            '.' => Known::Closed,
            'x' => Known::Mine,
            digit => Known::Open(digit.to_digit(10).expect("a number") as u8),
        })
        .collect();
    View { grid, mines, tiles }
}

fn proof(proofs: &[Proof], x: u8, y: u8) -> &Proof {
    let cell = Cell { x, y };
    proofs.iter().find(|proof| proof.cell == cell).expect("a proof")
}

fn rules(proof: &Proof) -> Vec<Rule> {
    proof.steps.iter().map(|step| step.rule).collect()
}

#[test]
fn one_number_finds_its_mine_and_the_shortest_reason_frees_its_neighbor() {
    // The corner 1 has one closed tile beside it.
    let proofs = prove(&view(1, &["1..", "11.", "..."]), &mut budget());
    let mine = proof(&proofs, 1, 0);
    assert!(mine.mine);
    assert_eq!(rules(mine), [Rule::One]);
    assert_eq!(mine.steps[0].numbers, [Cell { x: 0, y: 0 }]);
    let safe = proof(&proofs, 2, 0);
    assert!(!safe.mine);
    // Two steps of one number would show it too.
    assert_eq!(rules(safe), [Rule::Two]);
}

#[test]
fn two_numbers_one_inside_the_other_decide_the_rest() {
    let proofs = prove(&view(1, &["...", "11.", "000"]), &mut budget());
    let safe = proof(&proofs, 2, 0);
    assert!(!safe.mine);
    assert_eq!(rules(safe), [Rule::Two]);
}

#[test]
fn three_numbers_in_one_step_give_the_shortest_reason() {
    // The middle tile of 1, 2, 1: two numbers would take two steps.
    let proofs = prove(&view(2, &["....", "121.", "000."]), &mut budget());
    let safe = proof(&proofs, 1, 0);
    assert!(!safe.mine);
    assert_eq!(rules(safe), [Rule::Three]);
}

#[test]
fn the_count_of_mines_left_frees_the_tiles_no_number_touches() {
    let proofs = prove(&view(1, &["1x..", "11..", "...."]), &mut budget());
    let safe = proof(&proofs, 3, 2);
    assert!(!safe.mine);
    assert_eq!(rules(safe), [Rule::Count]);
    assert_eq!(safe.steps[0].counted, [Cell { x: 1, y: 0 }]);
}

#[test]
fn a_budget_that_ends_or_a_stop_ends_the_search() {
    let view = view(2, &["....", "121.", "000."]);
    let stopped = AtomicBool::new(true);
    for mut budget in [Budget::new(0, &GO), Budget::new(u64::MAX, &stopped)] {
        assert!(prove(&view, &mut budget).is_empty());
        assert_eq!(odds(&view, &mut budget), None);
    }
}

#[test]
fn a_view_that_can_not_be_has_no_odds() {
    assert_eq!(odds(&view(0, &["1.", ".."]), &mut budget()), None);
}

#[test]
fn a_large_board_counts_past_128_bits_without_losing_what_is_certain() {
    let mut rows = vec![".".repeat(40); 24];
    rows[0].replace_range(..1, "1");
    let rows: Vec<&str> = rows.iter().map(String::as_str).collect();
    let odds = odds(&view(240, &rows), &mut budget()).expect("odds");
    let (mine, all) = odds.likely(Cell { x: 1, y: 0 });
    assert_eq!(mine.checked_mul(3).map(|three| three.abs_diff(all) < all / 1_000_000), Some(true));
    let (mine, all) = odds.likely(Cell { x: 20, y: 20 });
    // About 239 mines on 956 tiles.
    assert!(mine > all / 5 && mine < all / 3);
}
