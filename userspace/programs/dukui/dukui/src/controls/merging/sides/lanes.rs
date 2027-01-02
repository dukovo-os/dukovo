// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What stands where across the sides: one lane for each, or one for both. In
//! a lane a line has its box, its number, the sign of its side and its text,
//! from the left in every language.

use dukui_render::geometry::{Point, Rect, Size};

use super::SIGN;
use crate::controls::CHECK_BOX as BOX;
use crate::controls::versions::lanes::PAD;

/// The fewest letters of text that each of two lanes has. With less room the
/// sides show in one.
const FEWEST_LETTERS: f64 = 32.0;

/// The fewest digits there is room for, so that the numbers of short texts
/// stand in a column too.
const FEWEST_DIGITS: usize = 2;

/// The places of a lane, from the left edge of the view.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Lane {
    pub(super) left: f64,
    /// Where the boxes start.
    boxes: f64,
    /// Where the column of numbers starts, and where the numbers end.
    pub(super) numbers: f64,
    pub(super) numbers_end: f64,
    /// Where the signs start.
    pub(super) sign: f64,
    pub(super) text: f64,
    pub(super) right: f64,
}

/// The lanes of a view `width` wide for sides with `lines` lines, where a digit
/// is `digit` wide: two only where each has room.
pub(super) fn lanes(width: f64, digit: f64, lines: [usize; 2]) -> Vec<Lane> {
    let most = lines[0].max(lines[1]);
    let middle = (width / 2.0).floor();
    // A line of a pixel is between the two.
    let both = [
        Lane::new((0.0, middle), digit, lines[0]),
        Lane::new((middle + 1.0, width), digit, lines[1]),
    ];
    let has_room = |lane: &Lane| lane.right - lane.text >= FEWEST_LETTERS * digit;
    if both.iter().all(has_room) {
        return both.to_vec();
    }
    vec![Lane::new((0.0, width), digit, most)]
}

impl Lane {
    fn new((left, right): (f64, f64), digit: f64, lines: usize) -> Lane {
        let boxes = left + PAD;
        let numbers = boxes + BOX + PAD;
        let digits = lines.to_string().len().max(FEWEST_DIGITS) as f64;
        let numbers_end = numbers + digits * digit;
        let sign = numbers_end + PAD;
        let text = (sign + SIGN + PAD).min(right);
        Lane { left, boxes, numbers, numbers_end, sign, text, right }
    }

    /// The box of a line whose row begins at `top` and is `line` high.
    pub(super) fn box_at(&self, top: f64, line: f64) -> Rect {
        let at = Point::new(self.boxes, top + ((line - BOX) / 2.0).round());
        Rect::new(at, Size::new(BOX, BOX))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_lanes_stand_beside_each_other_while_each_has_room() {
        let both = lanes(900.0, 7.0, [120, 9]);
        assert_eq!(both.len(), 2);
        assert_eq!((both[0].right + 1.0, both[1].right), (both[1].left, 900.0));
        let gutter = both[0].text;
        let least = 2.0 * (gutter + FEWEST_LETTERS * 7.0) + 1.0;
        assert_eq!(lanes(least, 7.0, [120, 120]).len(), 2);
        assert_eq!(lanes(least - 2.0, 7.0, [120, 120]).len(), 1);
    }
}
