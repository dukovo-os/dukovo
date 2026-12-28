// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The sign that shows while an app captures a screen or a window: which app
//! it is, what it sees, and a button that stops it (ADR 1274).
//!
//! It is on every screen, in the middle of the bottom of what shows there, in
//! front of every window and every notification, a window that fills the screen
//! too: no app hides it, and only a card is in front of it. What an app is
//! given has no sign in it: another app is not to read who shares what.

use smithay::utils::{Logical, Point, Rectangle, Size};
use window_frame::Rect;
use window_frame::consent;
use window_frame::letters::{middle, words};
use window_protocols::shell::held::Sees;

use crate::look::Dress;
use crate::picture::{On, Picture};
use crate::scene::Over;
use crate::screen_picture::marking::look::{draw_box, rooms};

/// The word on the button.
const STOP: &str = "Stop";

/// An app that captures.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shares {
    /// The ID of the app.
    pub bundle: String,
    /// Its name.
    pub name: String,
    /// What it sees.
    pub sees: Sees,
    /// The same in words that begin with its name.
    pub says: String,
}

impl Shares {
    /// The app `name` of the ID `bundle`, which sees `sees`.
    pub fn new(bundle: String, name: String, sees: Sees) -> Shares {
        let says = match &sees {
            Sees::Window(title) if title.is_empty() => format!("{name} sees a window"),
            Sees::Window(title) => format!("{name} sees \u{201c}{title}\u{201d}"),
            Sees::WholeScreen => format!("{name} sees the whole screen"),
            Sees::Screen(place) => format!("{name} sees screen {place}"),
            Sees::Things(count) => format!("{name} sees {count} things"),
        };
        Shares { bundle, name, sees, says }
    }
}

/// What a button says that stops the app of the name `name`, where the button
/// stands by itself.
pub fn stops_what(name: &str) -> String {
    format!("Stop what {name} sees")
}

/// The sign on a screen.
#[derive(Debug)]
pub struct Sign {
    shares: Vec<Shares>,
    on: On,
    area: Rectangle<i32, Logical>,
    /// The button of each app, in the order they are in.
    stops: Vec<Rectangle<f64, Logical>>,
    picture: Picture,
}

impl Sign {
    /// The sign that says what each of `shares` sees, at the bottom of the
    /// area `on` of the desktop. It takes two thirds of the width at the
    /// most: what does not fit there is cut, and the button never is.
    pub fn new(dress: &Dress, shares: Vec<Shares>, on: On) -> Sign {
        let (screen, zoom) = on;
        let (theme, letters) = (&dress.theme.zoomed(zoom), &*dress.letters);
        let (aside, above, between) = rooms(theme);
        let face = theme.text.menu_face();
        let row = theme.panel.row.max(letters.rows(face) + above);
        let dot = letters.rows(face) / 2;
        let button = letters.width(face, STOP) + 2 * aside;
        let around = 2 * aside + dot + between + aside + button;
        let widest = shares.iter().map(|shares| letters.width(face, &shares.says)).max();
        let room = (zoom.pixels(screen.size.w) * 2 / 3 - around).max(0);
        let said = widest.unwrap_or(0).min(room);
        let count = i32::try_from(shares.len()).unwrap_or(i32::MAX);
        let all = Rect::new(0, 0, around + said, row * count + above);
        let rects: Vec<Rect> = (0..count)
            .map(|at| {
                let top = above / 2 + row * at + above / 4;
                Rect::new(all.w - aside - button, top, button, row - above / 2)
            })
            .collect();
        let picture = Picture::of(zoom, all.grown(theme.hairline), |canvas| {
            canvas.clear();
            draw_box(theme, all, canvas);
            for (shares, stop) in shares.iter().zip(&rects) {
                let round = Rect::new(aside, stop.y + (stop.h - dot) / 2, dot, dot);
                canvas.round(round, [dot / 2; 4], |_| theme.consent.warn);
                let at = (round.right() + between, middle(letters, face, stop.y, stop.h));
                words(canvas, letters, at, said, face, &shares.says, theme.consent.text, None);
                consent::button(theme, letters, *stop, STOP, canvas);
            }
        });
        let points = |pixels: i32| f64::from(pixels) / zoom.number();
        let size = Size::from((points(all.w).ceil() as i32, points(all.h).ceil() as i32));
        let from =
            ((screen.size.w - size.w) / 2, screen.size.h - size.h - dress.theme.banner.margin);
        let at = screen.loc + Point::from(from);
        let stops = rects.iter().map(|rect| {
            let from = Point::from((points(rect.x), points(rect.y)));
            Rectangle::new(at.to_f64() + from, (points(rect.w), points(rect.h)).into())
        });
        let stops = stops.collect();
        Sign { shares, on, area: Rectangle::new(at, size), stops, picture }
    }

    /// Whether it is as [`Sign::new`] would make it.
    pub fn is_for(&self, shares: &[Shares], on: On) -> bool {
        self.shares == shares && self.on == on
    }

    /// Whether it says `shares`.
    pub fn has(&self, shares: &Shares) -> bool {
        self.shares.contains(shares)
    }

    /// What it says of each app.
    #[cfg(test)]
    pub fn says(&self) -> Vec<&str> {
        self.shares.iter().map(|shares| &*shares.says).collect()
    }

    /// Its area of the desktop.
    pub fn area(&self) -> Rectangle<i32, Logical> {
        self.area
    }

    /// Whether the place `at` of the desktop is on it.
    pub fn holds(&self, at: Point<f64, Logical>) -> bool {
        self.area.to_f64().contains(at)
    }

    /// The app whose button is at the place `at` of the desktop.
    pub fn stops(&self, at: Point<f64, Logical>) -> Option<&str> {
        let place = self.stops.iter().position(|stop| stop.contains(at))?;
        Some(&self.shares[place].bundle)
    }

    /// Each app that captures, with the place of its button.
    pub fn reads(&self) -> impl Iterator<Item = (&Shares, Rectangle<i32, Logical>)> {
        self.shares.iter().zip(self.stops.iter().map(|stop| stop.to_i32_round()))
    }

    /// The middle of the button of the first app.
    #[cfg(test)]
    pub fn stop(&self) -> Point<f64, Logical> {
        self.stops[0].loc + self.stops[0].size.downscale(2.0).to_point()
    }

    /// Its picture, and where that lies on the desktop.
    pub fn over(&self) -> Over<'_> {
        Over { at: self.area.loc, picture: &self.picture }
    }
}
