// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The on-screen level (windowd(1), section 4.22 of the 22a design): a
//! small box near the bottom of the screen the pointer is on, for
//! [`SHOWS_FOR`], when the brightness changes, the touchpad key turns
//! the touchpads on or off, or the charger is plugged in or pulled.
//!
//! sessiond(8) owns the brightness and reads the battery, and says
//! their levels on the link (`level KIND PERCENT`); the touchpads' is
//! windowd's own. A new level takes the place of the one that shows.
//! The box is [`window_frame::level`]'s, in the person's look, drawn
//! once for the pixels of its screen; what a screen reader says of it
//! is the caller's.

use smithay::utils::{Logical, Point};
use window_frame::Rect;
use window_frame::level::{self, Level};

use crate::look::Dress;
use crate::picture::{On, Picture};
use crate::scene::Over;

/// How long a level shows, in nanoseconds.
pub const SHOWS_FOR: u64 = 1_500_000_000;

/// A level that shows.
#[derive(Debug)]
pub struct OnScreen {
    /// What it shows, which only the tests ask.
    #[cfg(test)]
    level: Level,
    /// When it goes, on the monotonic clock.
    until: u64,
    /// Where on the desktop its box lies.
    at: Point<i32, Logical>,
    picture: Picture,
}

impl OnScreen {
    /// `level` from `now_ns` on, near the bottom of the screen whose
    /// area of the desktop and zoom `on` are, drawn for its pixels.
    pub fn new(dress: &Dress, level: Level, on: On, now_ns: u64) -> OnScreen {
        let (screen, zoom) = on;
        let (theme, letters) = (&dress.theme, &*dress.letters);
        let size = level::size(theme, letters);
        let area = Rect::new(screen.loc.x, screen.loc.y, screen.size.w, screen.size.h);
        let at = Point::from(level::place(theme, size, area));
        let theme = theme.zoomed(zoom);
        let all = level::bounds(&theme, letters);
        let picture = Picture::of(zoom, all, |canvas| level::draw(&theme, letters, &level, canvas));
        OnScreen {
            #[cfg(test)]
            level,
            until: now_ns.saturating_add(SHOWS_FOR),
            at,
            picture,
        }
    }

    /// What it shows.
    #[cfg(test)]
    pub fn level(&self) -> Level {
        self.level
    }

    /// When it goes.
    pub fn until(&self) -> u64 {
        self.until
    }

    /// Its picture, and where it lies on the desktop.
    pub fn over(&self) -> Over<'_> {
        Over { at: self.at, picture: &self.picture }
    }
}
