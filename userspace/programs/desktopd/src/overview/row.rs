// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where the overview's row of desktops lies: the tiles of the desktops and
//! the plate that makes one more, along the bottom, the names under them.
//! Places are in the lengths of the panel, laid out from the left; the panel
//! mirrors them for a language read from the right.

use dukui::layout::{Point, Rect, Size};

/// How wide a desktop's tile is, and how narrow it becomes before the row
/// scrolls instead.
pub const WIDE: f64 = 160.0;
const NARROW: f64 = 96.0;

/// The room between two tiles.
pub const GAP: f64 = 20.0;

/// How high the line of a name is, and the room between it and its tile.
pub const NAME: f64 = 20.0;
const NAME_GAP: f64 = 6.0;

/// The room under the names, above the taskbar, and at the sides.
const BOTTOM: f64 = 20.0;
const SIDE: f64 = 24.0;

/// The row of one panel.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Row {
    /// How many tiles there are, those that are scrolled out included.
    count: usize,
    /// The first tile that shows.
    pub first: usize,
    /// How many show.
    visible: usize,
    /// The size of a tile.
    pub tile: Size,
    /// The corner of the first that shows.
    origin: Point,
}

impl Row {
    /// The row of `count` tiles in a panel of `room`, whose tiles have the
    /// shape `ratio`, width to height. It scrolls as little as it must from
    /// where `first` had it for the tile `focus` to show.
    #[must_use]
    pub fn new(room: Size, ratio: f64, count: usize, (first, focus): (usize, usize)) -> Row {
        let across = (room.width - 2.0 * SIDE).max(NARROW);
        let shared = (across - GAP * count.saturating_sub(1) as f64) / count.max(1) as f64;
        let width = shared.clamp(NARROW, WIDE).floor();
        let visible = (((across + GAP) / (width + GAP)) as usize).clamp(1, count.max(1));
        let first = first
            .min(focus)
            .max((focus + 1).saturating_sub(visible))
            .min(count.saturating_sub(visible));
        let tile = Size::new(width, (width / ratio).round());
        let wide = visible as f64 * width + visible.saturating_sub(1) as f64 * GAP;
        let top = room.height - BOTTOM - NAME - NAME_GAP - tile.height;
        let origin = Point::new(((room.width - wide) / 2.0).floor(), top.floor());
        Row { count, first, visible, tile, origin }
    }

    /// Where the row's tiles begin from the top.
    #[must_use]
    pub fn top(&self) -> f64 {
        self.origin.y
    }

    /// The tile `at`, if it shows.
    #[must_use]
    pub fn tile(&self, at: usize) -> Option<Rect> {
        let shown = (self.first..self.first + self.visible).contains(&at) && at < self.count;
        let left = self.origin.x + at.saturating_sub(self.first) as f64 * (self.tile.width + GAP);
        shown.then(|| Rect::new(Point::new(left, self.origin.y), self.tile))
    }

    /// The room of the name under the tile `at`, if it shows.
    #[must_use]
    pub fn name(&self, at: usize) -> Option<Rect> {
        self.tile(at).map(|tile| {
            let corner = Point::new(tile.left(), tile.bottom() + NAME_GAP);
            Rect::new(corner, Size::new(tile.width(), NAME))
        })
    }

    /// The place among the first `places` tiles that lies nearest `x`.
    #[must_use]
    pub fn nearest(&self, x: f64, places: usize) -> usize {
        let pitch = self.tile.width + GAP;
        let steps = (x - self.origin.x - self.tile.width / 2.0) / pitch;
        let at = self.first as f64 + steps.round().max(0.0);
        (at as usize).min(places.saturating_sub(1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOM: Size = Size::new(1280.0, 760.0);
    const SHAPE: f64 = 1.6;

    #[test]
    fn the_tiles_are_160_wide_20_apart_and_in_the_middle() {
        let row = Row::new(ROOM, SHAPE, 4, (0, 0));
        let lefts: Vec<f64> = (0..4).filter_map(|at| row.tile(at)).map(|r| r.left()).collect();
        assert_eq!(lefts, [290.0, 470.0, 650.0, 830.0]);
        assert_eq!(row.tile, Size::new(160.0, 100.0));
        assert_eq!((row.top(), row.name(0).unwrap().bottom()), (614.0, 740.0));
        assert_eq!(row.tile(4), None);
    }

    #[test]
    fn too_many_shrink_to_96_and_then_the_row_scrolls_to_the_choice() {
        assert_eq!(Row::new(ROOM, SHAPE, 9, (0, 0)).tile.width, 119.0);
        let narrow = Size::new(640.0, 376.0);
        let row = Row::new(narrow, SHAPE, 17, (0, 0));
        assert_eq!(row.tile.width, NARROW);
        assert!(row.tile(4).is_some() && row.tile(5).is_none());
        let row = Row::new(narrow, SHAPE, 17, (row.first, 9));
        assert_eq!((row.first, row.tile(9).is_some()), (5, true));
        assert_eq!(Row::new(narrow, SHAPE, 17, (row.first, 7)).first, 5, "it stays");
        assert_eq!(Row::new(narrow, SHAPE, 17, (row.first, 2)).first, 2);
    }

    #[test]
    fn a_dragged_desktop_takes_the_place_it_is_nearest() {
        let row = Row::new(ROOM, SHAPE, 4, (0, 0));
        assert_eq!(row.nearest(0.0, 3), 0);
        assert_eq!(row.nearest(560.0, 3), 1);
        assert_eq!(row.nearest(1200.0, 3), 2, "never the plate's");
    }
}
