// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The rubble on the ground: a few pieces of every brick of this wall that is
//! gone, near where it stood. The same bricks leave the same rubble, so a
//! game that goes on has it back.

use super::kit::Dice;
use crate::rules::field::{BRICK_WIDTH, WIDTH};
use crate::walls::{Cell, Material};

/// The pieces that lie on the ground at most, and those of one brick.
const MOST: usize = 240;
const OF_A_BRICK: usize = 3;
/// How far from under its brick a piece rolls, and how high the rubble is
/// piled.
const ROLLS: f64 = 80.0;
const HIGH: f64 = 26.0;

/// A piece of a brick on the ground.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Piece {
    /// The brick it is from.
    pub(crate) cell: Cell,
    pub(crate) material: Material,
    /// Which of the shapes it has.
    pub(crate) shape: usize,
    /// How far to the right it lies on the field, and how far over the
    /// ground.
    pub(crate) at: (f64, f64),
    pub(crate) turn: f64,
}

/// How high rubble lies at `x` of a ground `width` wide: more in some places
/// than in others.
fn mound(x: f64, width: f64) -> f64 {
    ((x / width * 5.0 + 1.2).sin().abs() * 0.8 + 0.3) * HIGH
}

/// The rubble of the bricks that are `gone` from a wall that had `bricks`.
pub(crate) fn heap(gone: &[(Cell, Material)], bricks: usize) -> Vec<Piece> {
    let each = (MOST / bricks.max(1)).clamp(1, OF_A_BRICK);
    let mut pieces = Vec::with_capacity(gone.len() * each);
    for &(cell, material) in gone {
        let mut dice = Dice::new(cell.index() as u64 + 1);
        let under = (f64::from(cell.column) + 0.5) * f64::from(BRICK_WIDTH);
        for _ in 0..each {
            let rolled = (dice.part() + dice.part() - 1.0) * ROLLS;
            let x = (under + rolled).clamp(4.0, f64::from(WIDTH) - 4.0);
            let up = dice.part() * mound(x, WIDTH.into());
            let turn = dice.part() * std::f64::consts::TAU;
            pieces.push(Piece { cell, material, shape: dice.below(8), at: (x, up), turn });
        }
    }
    pieces
}

/// `count` pieces of `materials` along a ground `width` wide, as after a
/// wall that nobody asks about.
pub(crate) fn strewn(count: usize, width: f64, materials: &[Material]) -> Vec<Piece> {
    let mut dice = Dice::new(9);
    let piece = |_| {
        let x = dice.part() * width;
        Piece {
            cell: Cell::at(0),
            material: materials[dice.below(materials.len())],
            shape: dice.below(8),
            at: (x, dice.part() * mound(x, width)),
            turn: dice.part() * std::f64::consts::TAU,
        }
    };
    (0..count.min(MOST)).map(piece).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::levels;
    use crate::walls::CELLS;

    #[test]
    fn rubble_never_passes_its_bound() {
        for number in 1..=levels::COUNT {
            let gone: Vec<_> = levels::level(number).expect("a level").bricks().collect();
            assert!(heap(&gone, gone.len()).len() <= MOST, "level {number}");
        }
        let all: Vec<_> = (0..CELLS).map(|at| (Cell::at(at), Material::Clay)).collect();
        assert_eq!(heap(&all, CELLS).len(), CELLS);
        assert_eq!(strewn(9999, 900.0, &Material::ALL).len(), MOST);
    }

    #[test]
    fn a_brick_leaves_the_same_rubble_whatever_went_before_it() {
        let wall: Vec<_> = levels::level(8).expect("a level").bricks().collect();
        let (first, last) = (wall[..1].to_vec(), wall[wall.len() - 1]);
        let alone = heap(&[last], wall.len());
        let after = heap(&[first[0], last], wall.len());
        assert!(after.ends_with(&alone));
    }
}
