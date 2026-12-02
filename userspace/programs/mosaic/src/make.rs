// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The board maker: where the mines go once the first tile is uncovered.
//!
//! A Classic board lays its mines at random on the tiles outside the first
//! click's nine, the clicked tile and the eight around it, so the click
//! always opens a region. A No-guess board starts the same way and is then
//! played, from the first click, by the solver alone, opening every tile it
//! proves safe. If the solver clears the board, the layout is kept. If it
//! gets stuck, one mine moves from the hidden edge to a hidden tile beside
//! no open tile, and the board is played again from the click. After
//! [`MOVES`] moves without success the layout is thrown away for a fresh
//! one. Moving a mine away from the open region and into the unseen part
//! changes only what the stuck numbers say, so the next try often gets
//! further.
//!
//! Every choice is drawn from the game's [`Random`] in a fixed order, so a
//! seed and a first click always give the same board. When a No-guess
//! board takes too long to lay, the cost is the solver's: start with its
//! module and the `large_no_guess_boards_are_solved_with_no_guess` test
//! here, which bounds the slowest board of 300 on a debug build.

use std::num::NonZeroU32;

use game_kit::random::Random;

use crate::board::{Kind, Shape, Tile, around};
use crate::solver::{Position, solve};

/// How many mines move before a No-guess layout is given up.
pub const MOVES: usize = 40;

/// The mines of a board of `shape` and `kind`, as one flag for each tile
/// along the rows, none of them on `first` or the tiles around it.
///
/// The mine count must be one [`Shape::most_mines`] allows for `kind`.
pub fn lay(kind: Kind, shape: Shape, first: Tile, random: &mut Random) -> Vec<bool> {
    let nine = nine(shape, first);
    match kind {
        Kind::Classic => scatter(shape, &nine, random),
        Kind::NoGuess => loop {
            let mut mines = scatter(shape, &nine, random);
            for moves in 0.. {
                let played = play(&mines, shape, first);
                if played.cleared {
                    return mines;
                }
                if moves == MOVES || !move_one_mine(&mut mines, &played, shape, random) {
                    break;
                }
            }
        },
    }
}

/// A number below `bound`, which is never 0 or past a board's tiles.
fn pick(random: &mut Random, bound: usize) -> usize {
    let bound = u32::try_from(bound).ok().and_then(NonZeroU32::new);
    random.below(bound.expect("a board has between 1 and 960 tiles to pick from")) as usize
}

/// Which tiles are the clicked one or touch it.
fn nine(shape: Shape, first: Tile) -> Vec<bool> {
    let mut nine = vec![false; shape.tiles()];
    let index = first.index(shape.width);
    nine[index] = true;
    for other in around(shape.width, shape.height, index) {
        nine[other] = true;
    }
    nine
}

/// The mines placed on random tiles outside `clear`.
fn scatter(shape: Shape, clear: &[bool], random: &mut Random) -> Vec<bool> {
    let mut eligible: Vec<usize> = (0..shape.tiles()).filter(|&index| !clear[index]).collect();
    let mut mines = vec![false; shape.tiles()];
    for placed in 0..shape.mines {
        let chosen = placed + pick(random, eligible.len() - placed);
        eligible.swap(placed, chosen);
        mines[eligible[placed]] = true;
    }
    mines
}

/// How far the solver got on a layout.
struct Played {
    /// Whether every safe tile ended up open.
    cleared: bool,
    open: Vec<bool>,
    /// The tiles the solver proved to be mines when it got stuck.
    proven: Vec<bool>,
}

/// Plays `mines` from the click on `first`, opening everything the solver
/// proves safe until nothing more is proven.
fn play(mines: &[bool], shape: Shape, first: Tile) -> Played {
    let (width, height) = (shape.width, shape.height);
    let numbers: Vec<u8> = (0..mines.len())
        .map(|index| around(width, height, index).fold(0, |n, other| n + u8::from(mines[other])))
        .collect();
    let mut open = vec![false; mines.len()];
    let mut opened = 0;
    let mut pending = vec![first.index(width)];
    loop {
        while let Some(index) = pending.pop() {
            if open[index] {
                continue;
            }
            open[index] = true;
            opened += 1;
            if numbers[index] == 0 {
                pending.extend(around(width, height, index));
            }
        }
        if opened + shape.mines == mines.len() {
            return Played { cleared: true, open, proven: Vec::new() };
        }
        let cells = (0..mines.len()).map(|index| open[index].then_some(numbers[index])).collect();
        let proof = solve(&Position::from_cells(width, height, shape.mines, cells));
        if proof.safe.is_empty() {
            let mut proven = vec![false; mines.len()];
            for tile in &proof.mines {
                proven[tile.index(width)] = true;
            }
            return Played { cleared: false, open, proven };
        }
        pending.extend(proof.safe.iter().map(|tile| tile.index(width)));
    }
}

/// Moves a random mine on the hidden edge of the open region to a random
/// hidden tile that touches no open tile. False when there is no such mine
/// or no such tile.
fn move_one_mine(mines: &mut [bool], played: &Played, shape: Shape, random: &mut Random) -> bool {
    let (width, height) = (shape.width, shape.height);
    let touches_open = |index: usize| around(width, height, index).any(|other| played.open[other]);
    let edge: Vec<usize> =
        (0..mines.len()).filter(|&index| mines[index] && touches_open(index)).collect();
    let unseen: Vec<usize> = (0..mines.len())
        .filter(|&index| !mines[index] && !played.open[index] && !touches_open(index))
        .collect();
    if edge.is_empty() || unseen.is_empty() {
        return false;
    }
    let undecided: Vec<usize> =
        edge.iter().copied().filter(|&index| !played.proven[index]).collect();
    let edge = if undecided.is_empty() { edge } else { undecided };
    let from = edge[pick(random, edge.len())];
    let to = unseen[pick(random, unseen.len())];
    mines[from] = false;
    mines[to] = true;
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::{Board, Shown, Size, State};
    use std::time::{Duration, Instant};

    fn size_shapes() -> [Shape; 3] {
        [Size::Small.shape(), Size::Medium.shape(), Size::Large.shape()]
    }

    fn tile(x: usize, y: usize) -> Tile {
        Tile { x, y }
    }

    /// A random tile of the board, corners and edges included over many
    /// draws.
    fn any_tile(shape: Shape, random: &mut Random) -> Tile {
        Tile::at(pick(random, shape.tiles()), shape.width)
    }

    fn assert_clear_around(mines: &[bool], shape: Shape, first: Tile) {
        assert_eq!(mines.iter().filter(|&&mine| mine).count(), shape.mines);
        let index = first.index(shape.width);
        assert!(!mines[index]);
        assert!(around(shape.width, shape.height, index).all(|other| !mines[other]));
    }

    #[test]
    fn no_mine_is_laid_on_the_first_tile_or_around_it_in_a_classic_board() {
        let mut random = Random::seeded(1);
        for round in 0..3000 {
            let shape = size_shapes()[round % 3];
            let first = any_tile(shape, &mut random);
            let mines = lay(Kind::Classic, shape, first, &mut random);
            assert_clear_around(&mines, shape, first);
        }
    }

    #[test]
    fn the_densest_classic_boards_still_keep_the_first_nine_clear() {
        let mut random = Random::seeded(2);
        for (width, height) in [(8, 8), (40, 24), (9, 20)] {
            let shape = Shape { width, height, mines: width * height - 9 };
            for first in [tile(0, 0), tile(width - 1, height - 1), tile(width / 2, height / 2)] {
                let mines = lay(Kind::Classic, shape, first, &mut random);
                assert_clear_around(&mines, shape, first);
            }
        }
    }

    #[test]
    fn a_seed_and_a_first_click_give_the_same_board() {
        for kind in [Kind::Classic, Kind::NoGuess] {
            for shape in size_shapes() {
                let first = tile(shape.width / 3, shape.height / 2);
                let one = lay(kind, shape, first, &mut Random::seeded(42));
                let two = lay(kind, shape, first, &mut Random::seeded(42));
                assert_eq!(one, two);
                let other = lay(kind, shape, first, &mut Random::seeded(43));
                assert_ne!(one, other);
            }
        }
    }

    /// Plays a board to its end using only tiles the solver proves, and
    /// says whether it was cleared.
    fn solved_without_guessing(board: &mut Board, random: &mut Random) -> bool {
        while board.state() == State::Playing {
            let proof = solve(&board.position());
            if proof.safe.is_empty() {
                return false;
            }
            for at in proof.safe {
                board.uncover(at, random);
            }
        }
        board.state() == State::Won
    }

    /// Lays and plays No-guess boards of `shape` from seeds 0 up to
    /// `boards`, each clicked at a random tile: the click must open a
    /// region, so it shows 0, and the solver must clear the board. Returns
    /// the slowest time to lay one.
    fn play_no_guess_boards(shape: Shape, boards: u64) -> Duration {
        let mut slowest = Duration::ZERO;
        for seed in 0..boards {
            let mut random = Random::seeded(seed);
            let mut board = Board::new(shape, Kind::NoGuess).unwrap();
            let first = any_tile(shape, &mut random);
            let started = Instant::now();
            board.uncover(first, &mut random);
            slowest = slowest.max(started.elapsed());
            assert_eq!(board.shown(first), Shown::Number(0), "seed {seed} on {shape:?}");
            assert!(solved_without_guessing(&mut board, &mut random), "seed {seed} on {shape:?}");
        }
        slowest
    }

    #[test]
    fn small_no_guess_boards_are_solved_with_no_guess() {
        play_no_guess_boards(Size::Small.shape(), 2000);
    }

    #[test]
    fn medium_no_guess_boards_are_solved_with_no_guess() {
        play_no_guess_boards(Size::Medium.shape(), 600);
    }

    #[test]
    fn large_no_guess_boards_are_solved_with_no_guess() {
        let slowest = play_no_guess_boards(Size::Large.shape(), 300);
        assert!(slowest < Duration::from_secs(20), "{slowest:?}");
    }

    #[test]
    fn no_guess_boards_at_the_custom_limits_are_solved_with_no_guess() {
        for (width, height, mines) in [(8, 8, 13), (8, 8, 1), (40, 24, 201), (24, 8, 40)] {
            play_no_guess_boards(Shape { width, height, mines }, 3);
        }
    }
}
