// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Small boards opened by chance, on which every way to lay the mines can be
//! tried.

use super::*;

/// A board of up to 20 tiles with some safe ones open, and the number of its
/// mines.
fn board(random: &mut Random) -> View {
    let grid = Grid { columns: 3 + random.below(3) as u8, rows: 3 + random.below(2) as u8 };
    let tiles = grid.len();
    let mines = 1 + random.below(tiles as u32 / 3);
    let mut order: Vec<usize> = (0..tiles).collect();
    random.shuffle(&mut order);
    let is_mine = |at: usize| order[..mines as usize].contains(&at);
    let open = 20 + random.below(70);
    let tiles = (0..tiles)
        .map(|at| {
            if !is_mine(at) && random.below(100) < open {
                Known::Open(grid.around(at).filter(|&near| is_mine(near)).count() as u8)
            } else {
                Known::Closed
            }
        })
        .collect();
    View { grid, mines: mines as u16, tiles }
}

/// Whether the mines of `layout`, a set of bits, give the number at `at`.
fn gives(view: &View, layout: u32, at: usize) -> bool {
    let Known::Open(number) = view.tiles[at] else { return layout & (1 << at) == 0 };
    layout & (1 << at) == 0
        && view.grid.around(at).filter(|&near| layout & (1 << near) != 0).count()
            == usize::from(number)
}

/// Every way to lay the view's mines on the whole board.
fn layouts(view: &View) -> impl Iterator<Item = u32> {
    (0..1u32 << view.tiles.len()).filter(|layout| layout.count_ones() == u32::from(view.mines))
}

#[test]
fn likelihoods_are_those_of_every_way_to_lay_the_mines() {
    let mut random = Random::from_seed(1);
    for number in 0..150 * BOARDS {
        let view = board(&mut random);
        let mut all = 0u128;
        let mut with = vec![0u128; view.tiles.len()];
        for layout in layouts(&view) {
            let fits = (0..view.tiles.len()).all(|at| match view.tiles[at] {
                Known::Open(_) => gives(&view, layout, at),
                _ => true,
            });
            if fits {
                all += 1;
                for (at, count) in with.iter_mut().enumerate() {
                    *count += u128::from(layout >> at & 1);
                }
            }
        }
        let odds = odds(&view, &mut budget()).expect("a view that can be");
        for (at, &count) in with.iter().enumerate() {
            assert_eq!(odds.likely(view.grid.cell(at)), (count, all), "board {number}: {view:?}");
        }
    }
}

#[test]
fn every_reason_holds_on_the_numbers_it_names_alone() {
    let mut random = Random::from_seed(2);
    let mut seen = BTreeMap::new();
    for number in 0..500 * BOARDS {
        let view = board(&mut random);
        for proof in prove(&view, &mut budget()) {
            let named: Vec<usize> = proof
                .steps
                .iter()
                .flat_map(|step| &step.numbers)
                .map(|&cell| view.grid.index(cell))
                .collect();
            let counted: Vec<usize> = proof
                .steps
                .iter()
                .flat_map(|step| &step.counted)
                .map(|&cell| view.grid.index(cell))
                .collect();
            let count = proof.steps.iter().any(|step| step.rule == Rule::Count);
            let at = view.grid.index(proof.cell);
            let open: u32 = (0..view.tiles.len())
                .filter(|&t| matches!(view.tiles[t], Known::Open(_)))
                .fold(0, |bits, t| bits | 1 << t);
            let holds = (0..1u32 << view.tiles.len())
                .filter(|layout| layout & open == 0)
                .filter(|layout| !count || layout.count_ones() == u32::from(view.mines))
                .filter(|layout| counted.iter().all(|&t| layout & (1 << t) != 0))
                .filter(|&layout| named.iter().all(|&t| gives(&view, layout, t)))
                .all(|layout| (layout & (1 << at) != 0) == proof.mine);
            assert!(holds, "board {number}: {view:?} {proof:?}");
            for step in &proof.steps {
                *seen.entry(step.rule).or_insert(0) += 1;
            }
        }
    }
    assert_eq!(seen.len(), 4, "every rule was tried: {seen:?}");
}

/// Whether the sum that `step` names by the mines it counted comes out: the
/// board's mines, less those counted and those its numbers still need, are
/// none or as many as the other tiles.
fn comes_out(view: &View, known: &BTreeMap<usize, bool>, step: &Step) -> bool {
    let grid = view.grid;
    let counted: Vec<usize> = step.counted.iter().map(|&cell| grid.index(cell)).collect();
    let numbers: Vec<usize> = step.numbers.iter().map(|&cell| grid.index(cell)).collect();
    let held: usize = numbers
        .iter()
        .map(|&at| {
            let Known::Open(number) = view.tiles[at] else { panic!("a number is named") };
            usize::from(number) - grid.around(at).filter(|near| counted.contains(near)).count()
        })
        .sum();
    let left = usize::from(view.mines) - counted.len() - held;
    let others = (0..view.tiles.len())
        .filter(|&at| view.tiles[at] == Known::Closed && known.get(&at) != Some(&false))
        .filter(|at| !counted.contains(at))
        .filter(|&at| !grid.around(at).any(|near| numbers.contains(&near)))
        .count();
    counted.iter().all(|at| view.tiles[*at] == Known::Mine || known.get(at) == Some(&true))
        && left == if step.mines.is_empty() { 0 } else { others }
}

/// Whether `step` follows from its own numbers and from `known`, what the
/// steps before it showed: true for a mine.
fn follows(view: &View, known: &BTreeMap<usize, bool>, step: &Step) -> bool {
    let index = |cells: &[Cell]| -> Vec<usize> {
        cells.iter().map(|&cell| view.grid.index(cell)).collect()
    };
    let (numbers, mines, safe) = (index(&step.numbers), index(&step.mines), index(&step.safe));
    let shown = |at: &usize| view.tiles[*at] == Known::Mine || known.get(at) == Some(&true);
    // The tiles somebody who reads the steps knows nothing about.
    let is_unknown = |at: &usize| view.tiles[*at] == Known::Closed && !known.contains_key(at);
    let unknown: Vec<usize> = (0..view.tiles.len()).filter(is_unknown).collect();
    let taken: u32 = (0..view.tiles.len()).filter(shown).fold(0, |bits, at| bits | 1 << at);
    (0..1u32 << unknown.len())
        .map(|picks| {
            let picked = unknown.iter().enumerate().filter(|&(bit, _)| picks & (1 << bit) != 0);
            picked.fold(taken, |layout, (_, &at)| layout | 1 << at)
        })
        .filter(|layout| step.rule != Rule::Count || layout.count_ones() == u32::from(view.mines))
        .filter(|&layout| numbers.iter().all(|&at| gives(view, layout, at)))
        .all(|layout| {
            mines.iter().all(|&at| layout & (1 << at) != 0)
                && safe.iter().all(|&at| layout & (1 << at) == 0)
        })
}

#[test]
fn each_step_follows_from_its_numbers_and_the_steps_before_it() {
    let mut random = Random::from_seed(4);
    let mut counted = 0;
    for number in 0..300 * BOARDS {
        let view = board(&mut random);
        for proof in prove(&view, &mut budget()) {
            let mut known = BTreeMap::new();
            for step in &proof.steps {
                let holds = follows(&view, &known, step)
                    && (step.rule != Rule::Count || comes_out(&view, &known, step));
                assert!(holds, "board {number}: {view:?} {proof:?}");
                known.extend(step.mines.iter().map(|&cell| (view.grid.index(cell), true)));
                known.extend(step.safe.iter().map(|&cell| (view.grid.index(cell), false)));
                counted += u32::from(step.rule == Rule::Count && !step.counted.is_empty());
            }
            assert_eq!(known.get(&view.grid.index(proof.cell)), Some(&proof.mine));
        }
    }
    assert!(counted > 0, "a step that counts mines found before it was tried");
}
