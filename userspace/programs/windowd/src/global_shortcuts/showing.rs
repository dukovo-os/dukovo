// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The card on a screen: where it is, its picture, and which button
//! the pointer is on.
//!
//! The card is drawn as the picker of layouts is ([`crate::picker`]):
//! placed from the theme as it is, and drawn from the theme as it is in
//! the pixels of the screen it shows on ([`crate::picture`]). It shows
//! in the middle of the top of that screen.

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
    down: Option<Option<Choice>>,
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

    /// The pointer's button went down at `at`. Returns whether that is
    /// on the card, whose press the window beneath is not given.
    pub fn press(&mut self, at: Point<f64, Logical>) -> bool {
        let on_card = self.area().to_f64().contains(at);
        self.down = on_card.then(|| self.button_at(at));
        on_card
    }

    /// The pointer's button went up at `at`: the button the press began
    /// on, if the pointer is on it still. Returns whether the press was
    /// the card's, which the window beneath is not given the release
    /// of.
    pub fn release(&mut self, at: Point<f64, Logical>) -> (bool, Option<Choice>) {
        let Some(down) = self.down.take() else { return (false, None) };
        (true, down.filter(|down| self.button_at(at) == Some(*down)))
    }
}
