// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The show of a win: the cards fly off the table into an arch, one after
//! the other, and fall away.

use std::f64::consts::PI;

use dukui::layout::{Point, Size};

use super::places::Lying;
use crate::app::played::WIN_STEPS;
use crate::draw::card_height;

/// The step at which the arch begins to fall.
const FALLS: u32 = 44;

/// The show in a room, at one of its steps.
pub(super) struct Show {
    room: Size,
    card: f64,
    step: u32,
}

impl Show {
    pub(super) fn new(room: Size, card: f64, step: u32) -> Show {
        Show { room, card, step }
    }

    /// Where the card is now, and how far it is turned.
    pub(super) fn place(&self, lying: &Lying) -> (Point, f64) {
        // Two decks go round the arch twice.
        let number = u32::from(lying.number) % 52;
        // The card's turn: all have flown before the arch falls.
        let flies = number * (FALLS - 6) / 52;
        if self.step <= flies {
            return (lying.corner, 0.0);
        }
        let share = f64::from(number) / 51.0;
        let angle = PI * (1.0 + 0.08 + 0.84 * share);
        let (sin, cos) = angle.sin_cos();
        let middle = Point::new(self.room.width / 2.0, self.room.height * 0.92);
        let (across, up) = (self.room.width * 0.38, self.room.height * 0.66);
        let at = Point::new(middle.x + cos * across, middle.y + sin * up);
        let falls = FALLS + number * (WIN_STEPS - FALLS - 8) / 52;
        let down = if self.step > falls { self.room.height } else { 0.0 };
        let corner = Point::new(at.x - self.card / 2.0, at.y - card_height(self.card) / 2.0 + down);
        (corner, (share - 0.5) * 130.0)
    }
}
