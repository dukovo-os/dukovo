// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The mark that shows in a corner of the first screen while an AI
//! client acts for the person, and what its list says (ADR 1049).
//!
//! It is in front of every window and every banner, a full-screen
//! window's too, so that no program hides it: only a card is in front of
//! it. A press on it, or Super+A while no card shows, opens the list of
//! what each client does now, which leads to the log of what they did.

use smithay::utils::{Logical, Point, Rectangle};
use window_frame::Rect;
use window_frame::panel::Mark;
use window_frame::pill::{self, Stands};

use super::Consents;
use crate::look::Dress;
use crate::panel::Row;
use crate::picture::{On, Picture};
use crate::scene::Over;

/// What the list says over the clients.
pub const HEADING: &str = "AI clients acting for you now";

/// What the list says with no client.
const NOBODY: &str = "No AI client is acting for you now";

/// The row that opens the log.
const LOG: &str = "Open the actions log";

/// The mark.
#[derive(Debug)]
pub struct Status {
    words: String,
    /// Whether it is in the bottom left corner, and not the right one.
    left: bool,
    on: On,
    area: Rectangle<i32, Logical>,
    picture: Picture,
}

impl Status {
    /// The mark that says `words`, in the bottom left corner of the screen
    /// whose area of the desktop and zoom `on` are if `left`, and else in
    /// its bottom right corner. None on a screen too narrow for it.
    pub fn new(dress: &Dress, words: String, left: bool, on: On) -> Option<Status> {
        let (screen, zoom) = on;
        let (theme, letters) = (&dress.theme, &*dress.letters);
        let margin = theme.banner.margin;
        let room = screen.size.w - 2 * margin;
        let (width, height) = pill::size(theme, letters, Stands::Alone, &words, room)?;
        let from = if left { margin } else { screen.size.w - margin - width };
        let at = screen.loc + Point::from((from, screen.size.h - margin - height));
        // It is laid out again in the screen's own pixels, in the box it
        // has on the desktop.
        let theme = theme.zoomed(zoom);
        let all = Rect::new(0, 0, zoom.pixels(width), zoom.pixels(height));
        let picture = Picture::of(zoom, all, |canvas| {
            canvas.clear();
            pill::draw(&theme, letters, Stands::Alone, &words, all, canvas);
        });
        let area = Rectangle::new(at, (width, height).into());
        Some(Status { words, left, on, area, picture })
    }

    /// Whether it is as [`Status::new`] would make it.
    pub fn is_for(&self, words: &str, left: bool, on: On) -> bool {
        self.words == words && self.left == left && self.on == on
    }

    /// What it says.
    #[cfg(test)]
    pub fn words(&self) -> &str {
        &self.words
    }

    /// Its area of the desktop.
    pub fn area(&self) -> Rectangle<i32, Logical> {
        self.area
    }

    /// Whether the place `at` of the desktop is on it.
    pub fn holds(&self, at: Point<f64, Logical>) -> bool {
        self.area.to_f64().contains(at)
    }

    /// Its picture, and where that lies on the desktop.
    pub fn over(&self) -> Over<'_> {
        Over { at: self.area.loc, picture: &self.picture }
    }
}

impl Consents {
    /// What the mark says: who acts, or None while nobody does.
    pub fn status(&self) -> Option<String> {
        let mut clients = self.acting.clients().map(|(name, _)| name);
        let first = clients.next()?;
        Some(match clients.count() {
            0 => first.to_owned(),
            more => format!("{first} and {more} more"),
        })
    }

    /// The rows of the list of what the clients do now, and which of them
    /// opens the log: none while there is no actionsd to show it.
    pub fn listed(&self) -> (Vec<Row>, Option<usize>) {
        let mut rows: Vec<Row> = self
            .acting
            .clients()
            .map(|(name, doing)| Row::Says(format!("{name}: {doing}")))
            .collect();
        if rows.is_empty() {
            rows.push(Row::Says(NOBODY.to_owned()));
        } else {
            rows.insert(0, Row::Says(HEADING.to_owned()));
            rows.insert(1, Row::Gap);
        }
        let log = self.object.is_some().then(|| {
            rows.push(Row::Gap);
            let words = LOG.to_owned();
            rows.push(Row::Line { words, key: "", mark: Mark::None, off: false });
            rows.len() - 1
        });
        (rows, log)
    }
}
