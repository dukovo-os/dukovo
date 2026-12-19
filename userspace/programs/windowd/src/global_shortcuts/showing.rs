// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The card on a screen: where it is, its picture, and which button
//! the pointer is on.
//!
//! The card is drawn as the picker of layouts is ([`crate::picker`]):
//! placed from the theme as it is, and drawn from the theme as it is in
//! the pixels of the screen it shows on ([`crate::picture`]). It shows
//! in the middle of the top of that screen.

use input::abi::BTN_LEFT;
use smithay::utils::{Logical, Point, Rectangle};
use window_frame::card::{self, Card, Choice, Placed};
use window_frame::{Zoom, panel};

use crate::look::Dress;
use crate::picture::{On, Picture};
use crate::scene::Over;

/// A card that shows.
#[derive(Debug)]
pub struct Showing {
    on: On,
    at: Point<i32, Logical>,
    placed: Placed,
    zoom: Zoom,
    picture: Picture,
    hot: Option<Choice>,
    /// A press that began on the card, and the button it began on: the
    /// release must be on that button for it to be chosen.
    down: Option<(u16, Option<Choice>)>,
    /// The other buttons pressed while that press was held, which are
    /// the card's until they come up.
    also: Vec<u16>,
}

impl Showing {
    /// `card` shown on the screen `on`, in the middle of its top.
    pub fn new(dress: &Dress, on: On, card: &Card<'_>) -> Showing {
        let mut showing = Showing {
            on,
            at: Point::default(),
            placed: card::place(&dress.theme, &*dress.letters, card),
            zoom: on.1,
            picture: Picture::default(),
            hot: None,
            down: None,
            also: Vec::new(),
        };
        showing.draw(dress, card);
        showing
    }

    /// Draws the card anew as `card` says, for the pixels of its
    /// screen: its words, its buttons, and the one the pointer is on.
    pub fn draw(&mut self, dress: &Dress, card: &Card<'_>) {
        let (screen, zoom) = self.on;
        self.placed = card::place(&dress.theme, &*dress.letters, card);
        let (wide, _) = self.placed.size;
        let top = dress.theme.panel.row * 2;
        self.at = Point::from((screen.loc.x + (screen.size.w - wide) / 2, screen.loc.y + top));
        self.zoom = zoom;
        let (hot, letters) = (self.hot, &*dress.letters);
        let theme = dress.theme.zoomed(zoom);
        let size = card::place(&theme, letters, card).size;
        let all = panel::bounds(&theme, size);
        self.picture.draw(zoom, all, |canvas| card::draw(&theme, letters, card, hot, canvas));
    }

    /// The card's area of the desktop.
    pub fn area(&self) -> Rectangle<i32, Logical> {
        Rectangle::new(self.at, self.placed.size.into())
    }

    /// The card's picture, and where its box lies on the desktop.
    pub fn over(&self) -> Over<'_> {
        Over { at: self.at, picture: &self.picture }
    }

    /// The button at the place `at` of the desktop.
    pub fn button_at(&self, at: Point<f64, Logical>) -> Option<Choice> {
        let within = (at - self.at.to_f64()).to_i32_floor::<i32>();
        self.placed.button_at(within.x, within.y)
    }

    /// The pointer is at the place `at`. Returns whether it is on
    /// another button than before, which the card is drawn anew for.
    pub fn point(&mut self, at: Point<f64, Logical>) -> bool {
        let hot = self.button_at(at);
        std::mem::replace(&mut self.hot, hot) != hot
    }

    /// The pointer's button of Linux code `code` went down at `at`.
    /// Returns whether the press is the card's, whose press the window
    /// beneath is not given: one on the card, or any while a press that
    /// began on it is held. Only the primary button chooses.
    pub fn press(&mut self, at: Point<f64, Logical>, code: u16) -> bool {
        if self.down.is_some() {
            self.also.push(code);
            return true;
        }
        let on_card = self.area().to_f64().contains(at);
        let choice = if code == BTN_LEFT { self.button_at(at) } else { None };
        self.down = on_card.then_some((code, choice));
        on_card
    }

    /// The pointer's button of Linux code `code` went up at `at`: the
    /// button its press began on, if the pointer is on it still. Returns
    /// whether the press was the card's, which the window beneath is not
    /// given the release of.
    pub fn release(&mut self, at: Point<f64, Logical>, code: u16) -> (bool, Option<Choice>) {
        if let Some(at) = self.also.iter().position(|also| *also == code) {
            self.also.swap_remove(at);
            return (true, None);
        }
        match self.down {
            Some((pressed, choice)) if pressed == code => {
                self.down = None;
                (true, choice.filter(|down| self.button_at(at) == Some(*down)))
            }
            _ => (false, None),
        }
    }
}
