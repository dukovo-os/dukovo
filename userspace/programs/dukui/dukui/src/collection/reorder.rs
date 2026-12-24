// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Rows dragged to another place in their own list, tree or grid (section
//! 13.1 of the design), as `.reorder` lets the person do beside Alt and the
//! arrows.
//!
//! The host asks for the place at each move of the pointer, with the keys
//! of the rows in hand, and shows the line it is given. The place is always
//! between two rows, or in a grid between two cells: across the row where
//! the items run along it, and down the column where they run down it. A
//! place that leaves the rows where they are has no line, and a drop there
//! sends nothing. When a move goes to the wrong place, compare the [`Spot`]
//! [`ListWidget::own_spot`] gives with the line drawn; `Source::put` makes
//! the app's `Move` of it.

use std::any::Any;
use std::ops::Range;

use crate::drag::OwnDrop;
use crate::layout::{Point, Rect, Size};
use crate::window_tree::DROP_LINE;
use crate::window_tree::env::Direction;

use super::drag::Spot;
use super::entries::Entry;
use super::grid::GridFlow;
use super::widget::ListWidget;

impl ListWidget {
    /// What a drop at `point` does with the rows of `keys`, which are the
    /// list's own; none where they may not go.
    pub(super) fn own_drop(&self, point: Point, keys: &dyn Any) -> Option<OwnDrop> {
        let (moved, spot, line) = self.own_spot(point, keys)?;
        Some(if self.stays(&moved, spot) { OwnDrop::Same } else { OwnDrop::At(line) })
    }

    /// Tells the app that the rows of `keys` were dropped at `point`.
    /// Returns whether they go anywhere.
    pub(super) fn dropped_own(&mut self, point: Point, keys: &dyn Any) -> bool {
        let Some((moved, spot, _)) = self.own_spot(point, keys) else { return false };
        if self.stays(&moved, spot) {
            return false;
        }
        let Some(act) =
            self.snapshot.as_ref().and_then(|snapshot| self.source.put(snapshot, &moved, spot))
        else {
            return false;
        };
        self.outbox.push(act);
        true
    }

    /// The items of `keys`, the place between others at `point`, and the
    /// line drawn there, if the items may go there.
    fn own_spot(&self, point: Point, keys: &dyn Any) -> Option<(Vec<usize>, Spot, Rect)> {
        let (snapshot, across) = (self.snapshot.as_ref()?, self.source.reorders()?);
        let moved = self.source.indices_of_keys(snapshot, keys);
        let (spot, line) = match self.source.grid() {
            Some(_) => self.between_cells(point)?,
            None => self.drop_spot(point, false)?,
        };
        let home = self.section_of_item(*moved.first()?);
        let theirs = moved.iter().all(|item| self.section_of_item(*item) == home);
        if !across && home.is_some() && !(theirs && self.section_at(spot) == home) {
            return None;
        }
        // A tree says here which places are inside what is moved.
        self.source.put(snapshot, &moved, spot)?;
        Some((moved, spot, line))
    }

    /// Whether the items `moved`, in order, are at `spot` already.
    fn stays(&self, moved: &[usize], spot: Spot) -> bool {
        let (Some(snapshot), Some(first), Some(last)) =
            (&self.snapshot, moved.first(), moved.last())
        else {
            return true;
        };
        if let Some(tree) = self.source.tree() {
            let [only] = moved else { return false };
            let end = tree.subtree(snapshot, *only).end;
            let parent = |item: usize| tree.parent(snapshot, item);
            return match spot {
                Spot::Before(next) => {
                    next == *only || (next == end && parent(next) == parent(*only))
                }
                Spot::On(folder) => {
                    parent(*only) == Some(folder) && tree.subtree(snapshot, folder).end == end
                }
                Spot::End => parent(*only).is_none() && end == snapshot.len,
                Spot::EndOf(_) => false,
            };
        }
        if last - first + 1 != moved.len() {
            return false;
        }
        let end = self.items_beside(*last).end;
        match spot {
            Spot::Before(next) => (*first..=last + 1).contains(&next),
            Spot::EndOf(section) => self.section_of_item(*last) == Some(section) && last + 1 == end,
            Spot::End => last + 1 == end,
            Spot::On(_) => false,
        }
    }

    /// The place between two cells of a grid nearest to `point`, and the
    /// line drawn there.
    fn between_cells(&self, point: Point) -> Option<(Spot, Rect)> {
        let (snapshot, grid) = (self.snapshot.as_ref()?, self.source.grid()?);
        let at = self.read_from_start(point);
        let Some(Entry::Item(row)) = self.entry_at(at.y) else {
            return self.drop_spot(point, false);
        };
        let from_start = at.x - self.inset;
        let between = (self.across.step - self.across.width).max(0.0);
        let nearest = ((from_start + between / 2.0) / self.across.step.max(1.0)).max(0.0) as usize;
        let cell = nearest.min(grid.held(snapshot, row).checked_sub(1)?);
        let (item, place) = (self.source.item_of(snapshot, row, cell), self.item_place(row, cell)?);
        let spot = |before: bool| if before { Spot::Before(item) } else { self.after_item(item) };
        Some(match grid.shape().flow {
            GridFlow::Across => {
                let before = from_start < self.across.start(cell) + self.across.width / 2.0;
                let at_left = before == (self.direction == Direction::LeftToRight);
                let side = if at_left {
                    place.left() - between / 2.0
                } else {
                    place.right() + between / 2.0
                };
                let left = (side - DROP_LINE / 2.0).clamp(0.0, self.viewport.width - DROP_LINE);
                let line = Size::new(DROP_LINE, place.height());
                (spot(before), Rect::new(Point::new(left, place.top()), line))
            }
            GridFlow::Down => {
                let before = point.y < place.center().y;
                let side = if before { place.top() } else { place.bottom() };
                let line = Size::new(place.width(), DROP_LINE);
                let top = side - DROP_LINE / 2.0;
                (spot(before), Rect::new(Point::new(place.left(), top.max(0.0)), line))
            }
        })
    }

    /// The spot just after the item `item`: before the next one of its
    /// section, or the end of the section or of the list.
    pub(super) fn after_item(&self, item: usize) -> Spot {
        match self.section_of_item(item) {
            Some(section) if item + 1 >= self.items_beside(item).end => Spot::EndOf(section),
            None if item + 1 >= self.items_beside(item).end => Spot::End,
            _ => Spot::Before(item + 1),
        }
    }

    /// The section the item `item` is in, in a list or a grid with
    /// sections.
    pub(super) fn section_of_item(&self, item: usize) -> Option<usize> {
        let row = self.source.row_of(self.snapshot.as_ref()?, item)?;
        self.entries.section_of(row)
    }

    /// The section a drop at `spot` puts items in.
    fn section_at(&self, spot: Spot) -> Option<usize> {
        match spot {
            Spot::Before(item) | Spot::On(item) => self.section_of_item(item),
            Spot::EndOf(section) => Some(section),
            Spot::End => None,
        }
    }

    /// The items of the section of `item`, or all of them where there are
    /// no sections.
    pub(super) fn items_beside(&self, item: usize) -> Range<usize> {
        let Some(snapshot) = &self.snapshot else { return 0..0 };
        let Some(section) = self.section_of_item(item) else {
            return 0..self.source.items(snapshot);
        };
        let Some(counts) = self.source.grid().and_then(|grid| grid.sections(snapshot)) else {
            return self.entries.section_items(section);
        };
        let start = counts.iter().take(section).sum();
        start..start + counts.get(section).copied().unwrap_or(0)
    }
}
