// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A scroll across that shows no bar: a round button lies over its content
//! at each end that has more, and a wheel turned down is left to the page
//! around it. The rows of cards of a store's page are such scrolls, which
//! would otherwise catch the wheel one after another.
//!
//! A press moves on by what fits, from card to card: the first card that did
//! not show whole is then the first of the row. When it stops in the middle
//! of a card, look at the spans it is given: those of the content's children.

use super::{Glide, SLACK, ScrollWidget};
use crate::controls::turn::{SIDE, Turn};
use crate::layout::{Point, Size};
use crate::widget::{Constraints, EventCx, LayoutCx, ScrollDelta};

/// How far a button is from the end it stands at.
const FROM_EDGE: f64 = 6.0;

/// The children after the content: the buttons that lead back and on.
pub(super) const BACK: usize = 1;
pub(super) const ON: usize = 2;

/// Whether `scroll` is across, and not for the page around.
pub(super) fn goes_across(scroll: &ScrollDelta) -> bool {
    scroll.delta().x.abs() > scroll.delta().y.abs()
}

/// Where a view `view` long of content whose children take `spans`, which
/// starts at `from`, starts after a turn: the child at the end that did not
/// show whole is the first of it then, or the last after a turn back.
fn turned(spans: &[(f64, f64)], from: f64, view: f64, turn: Turn) -> f64 {
    let to = match turn {
        Turn::On => {
            let cut = spans.iter().find(|(_, end)| *end > from + view + 1.0);
            cut.map(|(start, _)| *start).filter(|start| *start > from + 1.0)
        }
        Turn::Back => {
            let cut = spans.iter().rev().find(|(start, _)| *start < from - 1.0);
            cut.map(|(_, end)| end - view).filter(|to| *to < from - 1.0)
        }
    };
    // A child longer than the view is gone through by views of it.
    to.unwrap_or(match turn {
        Turn::On => from + view,
        Turn::Back => from - view,
    })
}

impl ScrollWidget {
    /// Moves on, or back, by the cards that fit.
    pub(super) fn turn(&mut self, cx: &mut EventCx<'_>, turn: Turn) {
        let from = self.glide.map_or(self.offset.x, |glide| glide.to);
        let to = turned(&self.spans, from, self.viewport.width, turn).clamp(0.0, self.limit.x);
        self.returning = None;
        if self.still {
            self.offset.x = to;
        } else {
            self.glide = Some(Glide::new(self.offset.x, to));
        }
        cx.relayout();
    }

    /// Notes where the cards are, and places the buttons over the ends that
    /// have more, in the middle of what is `tall` from `top`.
    pub(super) fn place_buttons(&mut self, cx: &mut LayoutCx<'_>, top: f64, tall: f64, room: f64) {
        // A card shows with the room around the row, in which its ring is
        // drawn.
        self.spans =
            cx.child_columns(0).iter().map(|(from, to)| (*from, to + 2.0 * room)).collect();
        let button = Size::new(SIDE, SIDE);
        let down = top + (tall - SIDE) / 2.0;
        let at_end = self.viewport.width - FROM_EDGE - SIDE;
        // The keys bring a card into sight without the room beside it, which
        // is nothing to turn to.
        let least = room + SLACK;
        for (child, across, has_more) in [
            (BACK, FROM_EDGE, self.offset.x > least),
            (ON, at_end, self.offset.x < self.limit.x - least),
        ] {
            if has_more {
                cx.measure(child, Constraints::tight(button));
                cx.place(child, Point::new(across, down), button);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Cards of 100 with 10 between them, in a view of 250.
    fn after(from: f64, turn: Turn) -> f64 {
        let cards: Vec<(f64, f64)> =
            (0..6).map(|card| (f64::from(card) * 110.0, f64::from(card) * 110.0 + 100.0)).collect();
        turned(&cards, from, 250.0, turn)
    }

    #[test]
    fn a_turn_goes_from_card_to_card() {
        assert_eq!(after(0.0, Turn::On), 220.0, "the third was cut");
        assert_eq!(after(220.0, Turn::On), 440.0);
        assert_eq!(after(440.0, Turn::Back), 430.0 - 250.0, "the fourth is the last then");
        assert_eq!(after(30.0, Turn::Back), 100.0 - 250.0);
    }

    #[test]
    fn a_card_longer_than_the_view_is_gone_through() {
        let long = [(0.0, 900.0), (910.0, 1000.0)];
        assert_eq!(turned(&long, 0.0, 250.0, Turn::On), 250.0);
        assert_eq!(turned(&long, 700.0, 250.0, Turn::On), 910.0);
        assert_eq!(turned(&long, 500.0, 250.0, Turn::Back), 250.0);
    }
}
