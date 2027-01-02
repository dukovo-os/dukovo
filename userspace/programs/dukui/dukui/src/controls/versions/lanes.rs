// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What stands where across the view: one lane for both versions, or one for
//! each. In a lane a line has its box, its number or both of them, its sign
//! and its text, from the left in every language.

use dukui_render::geometry::{Point, Rect, Size};

use crate::controls::CHECK_BOX as BOX;
use crate::versions::Side;

/// The room at a lane's start and between its parts.
pub(in crate::controls) const PAD: f64 = 8.0;

/// The fewest letters of text that each of two lanes has. With less room the
/// versions show in one.
const FEWEST_LETTERS: f64 = 40.0;

/// The fewest digits there is room for, in one lane and in each of two, so
/// that the text of most files begins at one place, and the numbers of short
/// ones stand in a column too.
const FEWEST_DIGITS: [usize; 2] = [3, 2];

/// The places of a lane, from the left edge of the view.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Lane {
    /// The side whose lines are in it, or none for those of both.
    pub(super) side: Option<Side>,
    pub(super) left: f64,
    /// Where the boxes start, when lines have one.
    pub(super) boxes: Option<f64>,
    /// Where the column of numbers starts.
    pub(super) numbers: f64,
    /// Where the numbers of the old version end, and those of the new one.
    pub(super) old: Option<f64>,
    pub(super) new: Option<f64>,
    pub(super) sign: f64,
    pub(super) text: f64,
    pub(super) right: f64,
}

/// What lanes are made for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Needs {
    /// How wide the view is.
    pub(super) width: f64,
    /// How wide a digit is, and every other letter of the font.
    pub(super) digit: f64,
    /// How many lines each side has.
    pub(super) old_lines: usize,
    pub(super) new_lines: usize,
    /// Whether lines have boxes.
    pub(super) boxes: bool,
    /// Whether the app asks for two lanes.
    pub(super) beside: bool,
}

/// The lanes for `needs`: two only where each has room.
pub(super) fn lanes(needs: &Needs) -> Vec<Lane> {
    if needs.beside {
        let middle = (needs.width / 2.0).floor();
        let old = Lane::new(needs, Some(Side::Old), (0.0, middle));
        // A line of a pixel is between the two.
        let new = Lane::new(needs, Some(Side::New), (middle + 1.0, needs.width));
        let least = FEWEST_LETTERS * needs.digit;
        if old.text_width() >= least && new.text_width() >= least {
            return vec![old, new];
        }
    }
    vec![Lane::new(needs, None, (0.0, needs.width))]
}

impl Lane {
    fn new(needs: &Needs, side: Option<Side>, (left, right): (f64, f64)) -> Lane {
        let fewest = FEWEST_DIGITS[usize::from(side.is_some())];
        let digits = |lines: usize| lines.to_string().len().max(fewest) as f64;
        let mut at = left + PAD;
        let boxes = needs.boxes.then_some(at);
        if needs.boxes {
            at += BOX + PAD;
        }
        let numbers = at;
        let mut column = |of: Side, lines: usize| {
            (side.is_none_or(|side| side == of)).then(|| {
                at += digits(lines) * needs.digit;
                let end = at;
                at += PAD;
                end
            })
        };
        let old = column(Side::Old, needs.old_lines);
        let new = column(Side::New, needs.new_lines);
        let sign = at;
        // A sign, the arrow of a line that was moved, and some room.
        let text = (sign + 2.0 * needs.digit + PAD / 2.0).min(right);
        Lane { side, left, boxes, numbers, old, new, sign, text, right }
    }

    /// How much of a line's text shows.
    pub(super) fn text_width(&self) -> f64 {
        self.right - self.text
    }

    /// The box of a line of text whose row begins at `top` and is `line` high.
    pub(super) fn box_at(&self, top: f64, line: f64) -> Option<Rect> {
        let at = Point::new(self.boxes?, top + ((line - BOX) / 2.0).round());
        Some(Rect::new(at, Size::new(BOX, BOX)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NEEDS: Needs =
        Needs { width: 900.0, digit: 7.0, old_lines: 120, new_lines: 9, boxes: true, beside: true };

    #[test]
    fn two_lanes_stand_side_by_side_while_each_has_room_for_forty_letters() {
        let both = lanes(&NEEDS);
        assert_eq!(
            both.iter().map(|lane| lane.side).collect::<Vec<_>>(),
            [Some(Side::Old), Some(Side::New)]
        );
        assert_eq!((both[0].new, both[1].old), (None, None));
        let gutter = both[0].text;
        let least = 2.0 * (gutter + 40.0 * 7.0) + 1.0;
        assert_eq!(lanes(&Needs { width: least, ..NEEDS }).len(), 2);
        assert_eq!(lanes(&Needs { width: least - 2.0, ..NEEDS }).len(), 1);
    }

    #[test]
    fn one_lane_has_a_box_both_numbers_and_the_sign_before_the_text() {
        let one = lanes(&Needs { beside: false, ..NEEDS })[0];
        let (old, new) = (one.old.unwrap(), one.new.unwrap());
        assert_eq!(one.boxes, Some(PAD));
        assert_eq!(old, PAD + BOX + PAD + 21.0, "three digits");
        assert_eq!(new, old + PAD + 21.0, "as many, however few lines there are");
        assert_eq!((one.sign, one.text), (new + PAD, new + PAD + 14.0 + PAD / 2.0));
    }

    #[test]
    fn lines_without_boxes_leave_no_room_for_them() {
        let one = lanes(&Needs { beside: false, boxes: false, ..NEEDS })[0];
        assert_eq!((one.boxes, one.numbers), (None, PAD));
    }
}
