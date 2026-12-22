// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The card on a screen: where it is, its picture, and what of it a
//! place of the desktop is on.
//!
//! It shows in the middle of the top of the screen it came up on. It is
//! laid out once, in the pixels of that screen, and a press is looked up
//! in what was drawn: a button is where the person sees it, at every zoom.

use smithay::utils::{Logical, Point, Rectangle, Size};
use window_frame::consent::{self, Laid, Lit, Placed, Spot, State};

use super::sheet::{Made, Sheet, Shows};
use crate::look::Dress;
use crate::picture::{On, Picture};
use crate::scene::Over;

/// The rows of the screen left free above the card and below it, in rows
/// of a panel.
const FREE: i32 = 2;

/// How the card looks besides what it says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Look {
    /// The line at its foot.
    pub foot: Foot,
    /// How many cards wait behind it.
    pub behind: usize,
    /// Whether it can be answered.
    pub state: State,
}

/// The line at a card's foot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Foot {
    /// None.
    Nothing,
    /// That the buttons are off for a second, as after another card.
    Soon,
    /// How many cards wait.
    Behind(usize),
}

impl Foot {
    /// Its words.
    pub fn says(self) -> Option<String> {
        match self {
            Foot::Nothing => None,
            Foot::Soon => Some("The buttons turn on in a second.".to_owned()),
            Foot::Behind(count) => Some(format!("{count} more waiting")),
        }
    }
}

/// A card that shows.
#[derive(Debug)]
pub struct Showing {
    on: On,
    at: Point<i32, Logical>,
    laid: Laid,
    /// Whether what it was laid out for has changed since.
    stale: bool,
    picture: Picture,
    look: Look,
    /// What the person has made of it.
    made: Made,
    /// How far its parts are scrolled, in pixels.
    scrolled: i32,
    lit: Lit,
}

impl Showing {
    /// `sheet` on the screen `on`, as it is to `look`.
    pub fn new(dress: &Dress, on: On, sheet: &Sheet, look: Look) -> Showing {
        let mut showing = Showing {
            on,
            at: Point::default(),
            laid: Laid::default(),
            stale: true,
            picture: Picture::default(),
            look,
            made: Made::default(),
            scrolled: 0,
            lit: Lit::default(),
        };
        showing.draw(dress, sheet);
        showing
    }

    /// Draws the card as `sheet` says and the person has it, laid out anew
    /// if that is due: its texts can be long, and it is drawn for every
    /// row it is scrolled. Returns whether any of what can be pressed lies
    /// elsewhere than before.
    pub fn draw(&mut self, dress: &Dress, sheet: &Sheet) -> bool {
        let (screen, zoom) = self.on;
        let (theme, letters) = (dress.theme.zoomed(zoom), &*dress.letters);
        let free = FREE * dress.theme.panel.row;
        let most = zoom.pixels((screen.size.h - 2 * free).max(0));
        let foot = self.look.foot.says();
        let shows = |made| Shows {
            made,
            foot: foot.as_deref(),
            behind: self.look.behind,
            state: self.look.state,
        };
        let mut still = true;
        if std::mem::take(&mut self.stale) {
            let laid =
                sheet.as_card(shows(self.made), |card| consent::lay(&theme, letters, card, most));
            let (before, placed) = (&self.laid.placed, &laid.placed);
            let wide = (f64::from(placed.size.0) / zoom.number()).ceil() as i32;
            let across = screen.loc.x + (screen.size.w - wide) / 2;
            let at = Point::from((across, screen.loc.y + free));
            still = self.at == at
                && before.view == placed.view
                && before.spots_at(0) == placed.spots_at(0);
            (self.at, self.laid) = (at, laid);
        }
        let placed = &self.laid.placed;
        self.scrolled = self.scrolled.clamp(0, placed.most_scrolled());
        self.made.seen |= self.scrolled >= placed.most_scrolled();
        let (lit, scrolled, laid) = (self.lit, self.scrolled, &self.laid);
        self.picture.draw(zoom, placed.bounds(&theme), |canvas| {
            sheet.as_card(shows(self.made), |card| {
                consent::draw(&theme, letters, laid, card, lit, scrolled, canvas);
            });
        });
        !still
    }

    fn placed(&self) -> &Placed {
        &self.laid.placed
    }

    /// The desktop's look changed: the card is laid out in it next.
    pub fn dress_anew(&mut self) {
        self.stale = true;
    }

    /// The screen it shows on.
    pub fn on(&self) -> On {
        self.on
    }

    /// Has the card show on the screen `on`. Returns whether that is
    /// another than before.
    pub fn show_on(&mut self, on: On) -> bool {
        let other = std::mem::replace(&mut self.on, on) != on;
        self.stale |= other;
        other
    }

    /// Has the card look as `look` says. Returns whether it did not.
    pub fn set_look(&mut self, look: Look) -> bool {
        let before = std::mem::replace(&mut self.look, look);
        self.stale |= (before.foot, before.behind) != (look.foot, look.behind);
        before != look
    }

    /// How it looks.
    pub fn look(&self) -> Look {
        self.look
    }

    /// What the person has made of it.
    pub fn made(&self) -> Made {
        self.made
    }

    /// As [`Showing::made`], to change.
    pub fn made_mut(&mut self) -> &mut Made {
        self.stale = true;
        &mut self.made
    }

    /// What has the keyboard, if the card has it.
    pub fn keyed(&self) -> Option<Spot> {
        self.lit.keyed
    }

    /// The keyboard is on `spot`, which then shows whole, or no more on
    /// the card.
    pub fn set_keyed(&mut self, spot: Option<Spot>) {
        self.lit.keyed = spot;
        if let Some(spot) = spot {
            self.scrolled = self.placed().shows(spot, self.scrolled);
        }
    }

    /// Everything of the card that can be pressed, in its order, whether
    /// it shows or is scrolled away.
    pub fn every_spot(&self) -> Vec<Spot> {
        self.placed().every_spot().collect()
    }

    /// Scrolls the parts by `rows` of the desktop, down if they are more
    /// than none. Returns whether that moved them.
    pub fn scroll(&mut self, rows: f64) -> bool {
        let by = (rows * self.on.1.number()).round() as i32;
        let to = self.scrolled.saturating_add(by).clamp(0, self.placed().most_scrolled());
        std::mem::replace(&mut self.scrolled, to) != to
    }

    /// The rows of the desktop the parts show in.
    pub fn view_rows(&self) -> f64 {
        f64::from(self.placed().view.h) / self.on.1.number()
    }

    /// Whether the parts take more rows than show.
    pub fn scrolls(&self) -> bool {
        self.placed().most_scrolled() > 0
    }

    /// The card's area of the desktop.
    pub fn area(&self) -> Rectangle<i32, Logical> {
        let points = |pixels: i32| (f64::from(pixels) / self.on.1.number()).ceil() as i32;
        let (width, height) = self.placed().size;
        Rectangle::new(self.at, Size::from((points(width), points(height))))
    }

    /// The area of the desktop of what shows of `spot`.
    pub fn area_of(&self, spot: Spot) -> Option<Rectangle<f64, Logical>> {
        let spots = self.placed().spots_at(self.scrolled);
        let (_, rect) = spots.into_iter().find(|(other, _)| *other == spot)?;
        let points = |pixels: i32| f64::from(pixels) / self.on.1.number();
        let from = Point::from((points(rect.x), points(rect.y)));
        let size = Size::from((points(rect.w), points(rect.h)));
        Some(Rectangle::new(self.at.to_f64() + from, size))
    }

    /// What of the card is at the place `at` of the desktop.
    pub fn spot_at(&self, at: Point<f64, Logical>) -> Option<Spot> {
        let zoom = self.on.1.number();
        let within = (at - self.at.to_f64()).upscale(zoom).to_i32_floor::<i32>();
        let spots = self.placed().spots_at(self.scrolled);
        spots.into_iter().find(|(_, rect)| rect.contains(within.x, within.y)).map(|(spot, _)| spot)
    }

    /// The pointer is at the place `at`. Returns whether it is on
    /// something else of the card than before.
    pub fn point(&mut self, at: Point<f64, Logical>) -> bool {
        let hot = self.spot_at(at);
        std::mem::replace(&mut self.lit.hot, hot) != hot
    }

    /// The card's picture, and where its box lies on the desktop.
    pub fn over(&self) -> Over<'_> {
        Over { at: self.at, picture: &self.picture }
    }
}
