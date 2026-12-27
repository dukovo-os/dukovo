// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The bricks that still stand.

use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::walls::{CELLS, Cell, Cells, Material, Wall, held};

/// A brick that stands or falls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Brick {
    /// What it is made of.
    pub material: Material,
    /// Whether it is stone that was hit once.
    pub cracked: bool,
}

/// What a hit does to a brick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Hit {
    /// It is iron.
    Nothing,
    /// It is cracked.
    Cracked,
    /// It is gone.
    Broke,
}

/// The bricks that stand, each in its cell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Bricks([Option<Brick>; CELLS]);

impl Bricks {
    pub(super) fn of(wall: &Wall) -> Bricks {
        let mut bricks = [None; CELLS];
        for (cell, material) in wall.bricks() {
            bricks[cell.index()] = Some(Brick { material, cracked: false });
        }
        Bricks(bricks)
    }

    pub(super) fn at(&self, cell: Cell) -> Option<Brick> {
        self.0[cell.index()]
    }

    /// The cells row by row, as they are drawn.
    pub(super) fn cells(&self) -> &[Option<Brick>; CELLS] {
        &self.0
    }

    /// The cells of the bricks that `wanted` picks.
    pub(super) fn which(&self, wanted: impl Fn(Material) -> bool) -> Cells {
        let bricks = self.0.iter().enumerate();
        let wanted = bricks.filter(|(_, brick)| brick.is_some_and(|brick| wanted(brick.material)));
        wanted.map(|(index, _)| Cell::at(index)).collect()
    }

    /// The bricks a ball has still to break.
    pub(super) fn left(&self) -> usize {
        self.0.iter().flatten().filter(|brick| brick.material.breaks()).count()
    }

    /// The bricks that hold on to nothing.
    pub(super) fn loose(&self) -> Cells {
        let bricks = self.which(|_| true);
        bricks.without(held(bricks, self.which(|material| material == Material::Iron)))
    }

    /// Does what a ball does to the brick at `cell`.
    pub(super) fn hit(&mut self, cell: Cell) -> Hit {
        let brick = &mut self.0[cell.index()];
        match brick {
            None | Some(Brick { material: Material::Iron, .. }) => Hit::Nothing,
            Some(Brick {
                material: Material::Stone | Material::MossyStone,
                cracked: cracked @ false,
            }) => {
                *cracked = true;
                Hit::Cracked
            }
            Some(_) => {
                *brick = None;
                Hit::Broke
            }
        }
    }

    /// Takes the brick at `cell` out of the wall.
    pub(super) fn take(&mut self, cell: Cell) -> Option<Brick> {
        self.0[cell.index()].take()
    }
}

impl Brick {
    /// Its letter where a game is kept: the material's, a capital if it is
    /// cracked.
    pub(super) fn letter(self) -> char {
        let letter = self.material.letter();
        if self.cracked { letter.to_ascii_uppercase() } else { letter }
    }

    /// The brick of `letter`, if one has it.
    pub(super) fn of_letter(letter: char) -> Option<Brick> {
        let cracked = letter.is_ascii_uppercase();
        let material = Material::of_letter(letter.to_ascii_lowercase())?;
        let cracks = matches!(material, Material::Stone | Material::MossyStone);
        (cracks || !cracked).then_some(Brick { material, cracked })
    }
}

/// A letter for each cell, row by row, and `.` for one with no brick.
impl Serialize for Bricks {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let letters = self.0.iter().map(|brick| brick.map_or('.', Brick::letter));
        serializer.collect_str(&letters.collect::<String>())
    }
}

impl<'de> Deserialize<'de> for Bricks {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Bricks, D::Error> {
        let letters = String::deserialize(deserializer)?;
        let mut bricks = [None; CELLS];
        if letters.len() != CELLS {
            return Err(D::Error::custom("a wall has a letter for each cell"));
        }
        for (brick, letter) in bricks.iter_mut().zip(letters.chars()) {
            *brick = match letter {
                '.' => None,
                _ => Some(Brick::of_letter(letter).ok_or(D::Error::custom("no such brick"))?),
            };
        }
        Ok(Bricks(bricks))
    }
}

impl Serialize for Brick {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_char(self.letter())
    }
}

impl<'de> Deserialize<'de> for Brick {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Brick, D::Error> {
        let letter = char::deserialize(deserializer)?;
        Brick::of_letter(letter).ok_or(D::Error::custom("no such brick"))
    }
}
