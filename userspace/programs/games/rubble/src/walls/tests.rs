// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A wall's file, what holds and what a ball reaches, and the builder.

use dukui::Random;

use super::{
    CELLS, COLUMNS, Cell, Cells, FaultKind, MOST_BYTES, Material, NAME_LETTERS, Place, ROWS, Wall,
    WallError, Wrong, faults, held, read,
};

mod draft;
mod file;
mod holds;

fn at(column: u8, row: u8) -> Cell {
    Cell { column, row }
}

/// A wall of `rows`.
fn wall(rows: &[&str]) -> Wall {
    let rows: String = rows.iter().map(|row| format!("{row}\n")).collect();
    let text = format!("rubble 1\nname: Test\nplace: Summit\n\n{rows}");
    read(text.as_bytes()).unwrap_or_else(|wrong| panic!("{wrong}"))
}

/// Any wall, with bricks in `share` of 16 cells.
fn any_wall(random: &mut Random, share: u32) -> Wall {
    let mut wall = Wall::new("Any", Place::Quarry).expect("a name");
    for cell in (0..CELLS).map(Cell::at) {
        if random.below(16) < share {
            wall.set(cell, random.pick(&Material::ALL).copied());
        }
    }
    wall
}
