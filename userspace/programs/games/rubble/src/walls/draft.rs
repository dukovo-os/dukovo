// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The builder's wall: laying and taking away, both sides at once, and the
//! way back through everything.

use std::collections::VecDeque;

use super::cells::Cell;
use super::wall::{Material, Place, Wall};

/// The changes that can be undone, at some 300 bytes each.
const MOST_CHANGES: usize = 1000;

/// A wall that is being built.
///
/// A press lays a brick ([`Draft::lay`]) or takes one away ([`Draft::take`]),
/// and as long as it lasts [`Draft::draw_to`] goes on with it, so that a line
/// drawn in one go is undone in one go.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Draft {
    wall: Wall,
    material: Material,
    mirror: bool,
    /// The walls before each change, the last change at the end.
    before: VecDeque<Wall>,
    /// The walls that undoing left, the last left at the end.
    after: Vec<Wall>,
    /// The press that lasts, if one does.
    stroke: Option<Stroke>,
}

/// A press that lays bricks or takes them away.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stroke {
    /// Where it is.
    at: Cell,
    /// What it lays; nothing for one that takes away.
    lays: Option<Material>,
    /// Whether it has changed anything, and so can be undone.
    changed: bool,
}

impl Draft {
    /// Goes on building `wall`, with clay and one side at a time.
    #[must_use]
    pub fn new(wall: Wall) -> Draft {
        Draft {
            wall,
            material: Material::Clay,
            mirror: false,
            before: VecDeque::new(),
            after: Vec::new(),
            stroke: None,
        }
    }

    /// The wall as it stands.
    #[must_use]
    pub fn wall(&self) -> &Wall {
        &self.wall
    }

    /// The material that is laid.
    #[must_use]
    pub fn material(&self) -> Material {
        self.material
    }

    /// Whether both sides are built at once.
    #[must_use]
    pub fn mirrors(&self) -> bool {
        self.mirror
    }

    /// Lays `material` from now on.
    pub fn set_material(&mut self, material: Material) {
        self.material = material;
    }

    /// Builds both sides at once, or one.
    pub fn set_mirror(&mut self, mirror: bool) {
        self.mirror = mirror;
    }

    /// Lays a brick at `cell`, in place of one that is there, and answers
    /// whether that changed the wall.
    pub fn lay(&mut self, cell: Cell) -> bool {
        self.press(cell, Some(self.material))
    }

    /// Takes the brick at `cell` away, and answers whether there was one.
    pub fn take(&mut self, cell: Cell) -> bool {
        self.press(cell, None)
    }

    /// Goes on with the last [`Draft::lay`] or [`Draft::take`] in a line to
    /// `cell`, whose bricks touch edge to edge, and answers whether that
    /// changed the wall. It is undone with what it goes on with.
    pub fn draw_to(&mut self, cell: Cell) -> bool {
        let Some(mut stroke) = self.stroke.filter(|_| cell.is_in_wall()) else { return false };
        let before = self.wall.clone();
        for cell in line(stroke.at, cell) {
            self.put(cell, stroke.lays);
        }
        let changed = self.wall != before;
        if changed && !stroke.changed {
            self.keep(before);
        }
        stroke.changed |= changed;
        stroke.at = cell;
        self.stroke = Some(stroke);
        changed
    }

    /// Ends the last [`Draft::lay`] or [`Draft::take`], with which nothing
    /// goes on.
    pub fn lift(&mut self) {
        self.stroke = None;
    }

    /// Gives the wall another name, and answers whether anything of `name`
    /// can be shown. If nothing can, the wall keeps the one it has.
    pub fn rename(&mut self, name: &str) -> bool {
        let mut renamed = false;
        self.change(|wall| renamed = wall.rename(name));
        renamed
    }

    /// Stands the wall in another scene, and answers whether that is one.
    pub fn set_place(&mut self, place: Place) -> bool {
        self.change(|wall| wall.set_place(place))
    }

    /// Whether there is a change to undo.
    #[must_use]
    pub fn can_undo(&self) -> bool {
        !self.before.is_empty()
    }

    /// Whether there is a change to do again.
    #[must_use]
    pub fn can_redo(&self) -> bool {
        !self.after.is_empty()
    }

    /// Takes the last change back, and answers whether there was one.
    pub fn undo(&mut self) -> bool {
        self.stroke = None;
        let Some(wall) = self.before.pop_back() else { return false };
        self.after.push(std::mem::replace(&mut self.wall, wall));
        true
    }

    /// Does the change again that was undone last, and answers whether there
    /// was one.
    pub fn redo(&mut self) -> bool {
        self.stroke = None;
        let Some(wall) = self.after.pop() else { return false };
        self.before.push_back(std::mem::replace(&mut self.wall, wall));
        true
    }

    fn press(&mut self, cell: Cell, lays: Option<Material>) -> bool {
        self.stroke = None;
        if !cell.is_in_wall() {
            return false;
        }
        self.stroke = Some(Stroke { at: cell, lays, changed: false });
        self.draw_to(cell)
    }

    /// Puts `brick` at `cell`, and at its mirror's if both sides are built.
    fn put(&mut self, cell: Cell, brick: Option<Material>) {
        self.wall.set(cell, brick);
        if self.mirror {
            self.wall.set(cell.mirrored(), brick);
        }
    }

    /// Does one change that can be undone, and answers whether it was one.
    fn change(&mut self, change: impl FnOnce(&mut Wall)) -> bool {
        self.stroke = None;
        let before = self.wall.clone();
        change(&mut self.wall);
        let changed = self.wall != before;
        if changed {
            self.keep(before);
        }
        changed
    }

    /// Keeps the wall as it was before a change.
    fn keep(&mut self, before: Wall) {
        self.after.clear();
        if self.before.len() == MOST_CHANGES {
            self.before.pop_front();
        }
        self.before.push_back(before);
    }
}

/// The cells of a line between two cells, both among them, each beside the
/// one before it.
fn line(from: Cell, to: Cell) -> impl Iterator<Item = Cell> {
    let (across, down) =
        (i32::from(from.column.abs_diff(to.column)), i32::from(from.row.abs_diff(to.row)));
    let toward = |from: u8, to: u8, steps: i32| {
        if from < to { from + steps as u8 } else { from - steps as u8 }
    };
    let (mut right, mut lower) = (0, 0);
    (0..=across + down).map(move |step| {
        if step > 0 {
            // The step that stays nearer to the straight line.
            if (1 + 2 * right) * down < (1 + 2 * lower) * across {
                right += 1;
            } else {
                lower += 1;
            }
        }
        Cell { column: toward(from.column, to.column, right), row: toward(from.row, to.row, lower) }
    })
}
