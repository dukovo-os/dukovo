// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The card on a screen: where it is, its picture, and what of it a
//! place of the desktop is on.
//!
//! It shows in the middle of the top of the screen it came up on. It is
//! laid out once, in the pixels of that screen, and a press is looked up
//! in what was drawn: a button is where the person sees it, at every zoom.

use smithay::utils::{Logical, Point, Rectangle, Size};
use window_frame::Rect;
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
    /// Whether what its parts were laid out for has changed since, and
    /// whether what the rest was has.
    stale: bool,
    around_stale: bool,
    picture: Picture,
    look: Look,
    /// What the person has made of it.
    made: Made,
    /// How far its parts are scrolled, in pixels.
    scrolled: i32,
    /// How far down the parts have been on a screen from their top, with no
    /// row between that has not, in pixels.
    shown: i32,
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
            around_stale: false,
            picture: Picture::default(),
            look,
            made: sheet.untouched(),
            scrolled: 0,
            shown: 0,
            lit: Lit::default(),
        };
        showing.draw(dress, sheet);
        showing
    }

    /// Draws the card as `sheet` says and the person has it, laid out anew
    /// if that is due: its texts can be long, and it is drawn for every
    /// row it is scrolled. Its parts are laid out again only for what the
    /// person made of it, the desktop's look and the screen. Returns whether
    /// any of what can be pressed lies elsewhere than before.
    pub fn draw(&mut self, dress: &Dress, sheet: &Sheet) -> bool {
        let (screen, zoom) = self.on;
        let (theme, letters) = (dress.theme.zoomed(zoom), &*dress.letters);
        let row = dress.theme.panel.row;
        // A low screen keeps less of itself free, so that the card fits.
        let free = (FREE * row).min(((screen.size.h - 12 * row) / 4).max(0));
        let margin = dress.theme.banner.margin;
        let room = (
            zoom.pixels((screen.size.w - 2 * margin).max(0)),
            zoom.pixels((screen.size.h - 2 * free).max(0)),
        );
        let foot = self.look.foot.says();
        let shows = |made| Shows {
            made,
            foot: foot.as_deref(),
            behind: self.look.behind,
            state: self.look.state,
        };
        let mut still = true;
        let parts_stale = std::mem::take(&mut self.stale);
        if std::mem::take(&mut self.around_stale) || parts_stale {
            let (view, spots) = (self.laid.placed.view, self.laid.placed.spots_at(0));
            sheet.as_card(shows(self.made), |card| {
                if parts_stale {
                    self.laid = consent::lay(&theme, letters, card, room);
                } else {
                    self.laid.relay(&theme, letters, card, room);
                }
            });
            let placed = &self.laid.placed;
            let points = |pixels: i32| (f64::from(pixels) / zoom.number()).ceil() as i32;
            let (wide, high) = (points(placed.size.0), points(placed.size.1));
            // Never off the screen at its left or its top.
            let across = ((screen.size.w - wide) / 2).max(0);
            let down = free.min((screen.size.h - high).max(0));
            let at = screen.loc + Point::from((across, down));
            still = self.at == at && view == placed.view && spots == placed.spots_at(0);
            self.at = at;
        }
        let placed = &self.laid.placed;
        self.scrolled = self.scrolled.clamp(0, placed.most_scrolled());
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
        self.begin_anew();
    }

    /// The parts are to lie otherwise. If the person has yet to see all of
    /// them, they begin at the top again: where they were says nothing of
    /// what they have seen.
    fn begin_anew(&mut self) {
        self.stale = true;
        if !self.made.seen {
            (self.scrolled, self.shown) = (0, 0);
        }
    }

    /// The card is on a screen as it was last drawn. Returns whether every
    /// part that there is to read has been there from now on. A part that was jumped over has
    /// not, nor what is below it: what shows counts once it goes on where
    /// what was shown ends.
    pub fn drawn(&mut self) -> bool {
        let (placed, scrolled) = (&self.laid.placed, self.scrolled);
        let from = if scrolled > 0 { scrolled + placed.fade } else { 0 };
        if self.made.seen || from > self.shown {
            return false;
        }
        let cut = scrolled < placed.most_scrolled();
        let to = scrolled + placed.view.h - if cut { placed.fade } else { 0 };
        self.shown = self.shown.max(to);
        self.made.seen = self.shown >= placed.read;
        self.made.seen
    }

    /// The screen it shows on.
    pub fn on(&self) -> On {
        self.on
    }

    /// Has the card show on the screen `on`. Returns whether that is
    /// another than before.
    pub fn show_on(&mut self, on: On) -> bool {
        let other = std::mem::replace(&mut self.on, on) != on;
        if other {
            self.begin_anew();
        }
        other
    }

    /// Has the card look as `look` says. Returns whether it did not.
    pub fn set_look(&mut self, look: Look) -> bool {
        let before = std::mem::replace(&mut self.look, look);
        self.around_stale |= (before.foot, before.behind) != (look.foot, look.behind);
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

    /// How many rows of the desktop a page of the parts is: what shows of
    /// them between the fades, so that the next page begins where this one
    /// was last clear.
    pub fn page_rows(&self) -> f64 {
        let placed = self.placed();
        f64::from((placed.view.h - 2 * placed.fade).max(1)) / self.on.1.number()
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

    /// The place of each tile's picture and what of that shows, in the pixels
    /// that the card is drawn in from its corner.
    pub fn pictures(&self) -> impl Iterator<Item = (Rect, Rect)> + '_ {
        self.placed().pictures_at(self.scrolled)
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

#[cfg(test)]
mod tests {
    use window_frame::Zoom;
    use window_frame::consent::Icon;

    use super::*;
    use crate::cards::sheet::{Button, Part};

    /// A long card on a screen at `zoom`, whose fill is one color, so that a
    /// row of its parts is drawn the same wherever it shows clear.
    fn long(zoom: f64) -> (Dress, Sheet, Showing) {
        let mut dress = Dress::default();
        dress.theme.consent.contrast = true;
        let line = |at| Part::Line { label: format!("Line {at}"), value: "a value".into() };
        let sheet = Sheet {
            about: "AI client",
            locked: false,
            icon: Icon::Client,
            parts: (0..100).map(line).collect(),
            buttons: vec![Button::yes("Allow"), Button::no("Cancel")],
            default: 1,
            takes_key: false,
        };
        let on = (Rectangle::from_size((1280, 800).into()), Zoom::of(zoom).unwrap());
        let look = Look { foot: Foot::Nothing, behind: 0, state: State::Ready };
        let showing = Showing::new(&dress, on, &sheet, look);
        (dress, sheet, showing)
    }

    /// The row `row` of the view as it is drawn, but for where the bar is.
    fn row(showing: &Showing, pixels: &[u8], row: i32) -> Vec<u8> {
        let (view, rect) = (showing.placed().view, showing.picture.rect());
        let from = ((view.y + row - rect.y) * rect.w + view.x - rect.x) * 4;
        pixels[from as usize..][..(view.w * 9 / 10 * 4) as usize].to_vec()
    }

    #[test]
    fn a_row_that_counts_as_shown_is_drawn_clear() {
        for zoom in [1.0, 1.5, 2.0] {
            let (dress, sheet, mut showing) = long(zoom);
            let (view, fade) = (showing.placed().view.h, showing.placed().fade);
            // The rows between the fades at `scrolled`, from their top.
            let mut clear = |scrolled: i32| -> Vec<Vec<u8>> {
                showing.scrolled = scrolled;
                showing.draw(&dress, &sheet);
                let pixels = showing.picture.pixels();
                (fade..view - fade).map(|at| row(&showing, &pixels, at)).collect()
            };
            // The last of each page are in the middle of the other.
            let by = view / 3;
            let (first, second) = (clear(view), clear(view + by));
            assert!(first[by as usize..] == second[..first.len() - by as usize], "at {zoom}");
        }
    }

    #[test]
    fn what_was_shown_goes_on_from_page_to_page_and_never_over_a_gap() {
        for zoom in [1.0, 1.5, 2.0] {
            let (_, _, mut showing) = long(zoom);
            assert!(!showing.drawn());
            let whole = showing.placed().whole;
            while showing.scroll(showing.page_rows()) {
                let last = showing.scrolled == showing.placed().most_scrolled();
                assert_eq!((showing.drawn(), showing.made().seen), (last, last), "at {zoom}");
            }
            assert_eq!(showing.shown, whole);
            let (_, _, mut showing) = long(zoom);
            assert!(!showing.drawn());
            // A row more than a page leaves one out.
            showing.scroll(showing.page_rows() + 1.0);
            let before = showing.shown;
            assert!(!showing.drawn() && showing.shown == before);
            showing.scroll(1.0e9);
            assert!(!showing.drawn() && showing.shown == before);
        }
    }
}
