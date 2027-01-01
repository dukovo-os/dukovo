// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The mark that shows in a corner of a screen while an AI client acts for
//! the person, and what its list says (ADR 1049): of each screen on which
//! desktopd's own mark is not seen, or of the first while desktopd has none
//! ([`crate::shell_protocol::area`]).
//!
//! It is in front of every window and every banner, a full-screen
//! window's too, so that no program hides it: only a card is in front of
//! it. A press on it, or Super+A while no card shows, opens the list of
//! what each client does now, which shows and puts back what one changed last,
//! leads to the log of what they did and stops them all. While they are
//! stopped the mark says so on the first screen, and its list lets them go on
//! and asks again what becomes of their work.

use smithay::utils::{Logical, Point, Rectangle};
use window_frame::Rect;
use window_frame::panel::Mark;
use window_frame::pill::{self, Stands, Who};

use super::Consents;
#[cfg(test)]
use super::acting::{Acting, STAYS_NS};
use crate::look::Dress;
use crate::panel::Row;
use crate::picture::{On, Picture};
use crate::scene::Over;

/// What the list says over the clients.
pub const HEADING: &str = "AI clients acting for you now";

/// What the list says with no client.
const NOBODY: &str = "No AI client is acting for you now";

/// What the mark and the list say while the person has the clients stopped.
pub const STOPPED: &str = "AI clients are stopped";

/// The row that stops them, and the one that lets them go on.
const STOP: &str = "Stop all AI clients";
const GO_ON: &str = "Let AI clients go on";

/// The rows below a client that show what it changed in its last go, and
/// put that back.
const DID: &str = "What it did";
const LAST: &str = "Put back its last changes";

/// The rows that bring the question of what becomes of the stopped clients'
/// work again, where they changed settings and where they did not.
const PUT_BACK: &str = "Put back what they changed…";
const END: &str = "End their work that waits…";

/// The keys that do what [`STOP`] does, which nobody can change.
const STOP_KEYS: &str = "Super+Shift+Esc";

/// The row that opens the log.
const LOG: &str = "Open the actions log";

/// The mark.
#[derive(Debug)]
pub struct Status {
    /// The first client that acts, and how many more do.
    name: String,
    more: usize,
    /// Whether it is in the bottom left corner, and not the right one.
    left: bool,
    on: On,
    area: Rectangle<i32, Logical>,
    picture: Picture,
}

impl Status {
    /// The mark that names `name` and says that `more` act beside it, in the
    /// bottom left corner of the area of the desktop `on` has, with its
    /// zoom, if `left`, and else in its bottom right corner: a screen's, or
    /// that of the part of it the magnifier shows. It takes a third of
    /// that width at the most, or what its sign needs.
    pub fn new(dress: &Dress, (name, more): (String, usize), left: bool, on: On) -> Status {
        let (screen, zoom) = on;
        let (theme, letters) = (&dress.theme, &*dress.letters);
        let margin = theme.banner.margin;
        let room = (screen.size.w / 3).min(screen.size.w - 2 * margin);
        let who = Who { name: &name, more };
        let (width, height) = pill::size(theme, letters, Stands::Alone, who, room)
            .unwrap_or_else(|| pill::sign_size(theme, letters, Stands::Alone, who, room));
        let from = if left { margin } else { screen.size.w - margin - width };
        let at = screen.loc + Point::from((from, screen.size.h - margin - height));
        // It is laid out again in the screen's own pixels, in the box it
        // has on the desktop.
        let theme = theme.zoomed(zoom);
        let all = Rect::new(0, 0, zoom.pixels(width), zoom.pixels(height));
        let picture = Picture::of(zoom, all, |canvas| {
            canvas.clear();
            pill::draw(&theme, letters, Stands::Alone, who, all, canvas);
        });
        let area = Rectangle::new(at, (width, height).into());
        Status { name, more, left, on, area, picture }
    }

    /// Whether it is as [`Status::new`] would make it.
    pub fn is_for(&self, (name, more): &(String, usize), left: bool, on: On) -> bool {
        self.name == *name && self.more == *more && self.left == left && self.on == on
    }

    /// What it says, where all of it fits.
    #[cfg(test)]
    pub fn words(&self) -> String {
        match self.more {
            0 => self.name.clone(),
            more => format!("{} and {more} more", self.name),
        }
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

/// What the tests of the marks take to try them with times of their own.
#[cfg(test)]
impl Consents {
    /// How long a mark stays, in nanoseconds.
    pub const STAYS_NS: u64 = STAYS_NS;

    /// The marks of no client yet.
    pub fn no_marks() -> Acting {
        Acting::default()
    }
}

/// What choosing a row of the list does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ForAll {
    /// It opens the log.
    Log,
    /// It stops every client.
    Stop,
    /// It lets them go on.
    GoOn,
    /// It asks what becomes of their work.
    Ask,
    /// It shows what the client of this number changed last.
    Did(u32),
    /// It puts that back.
    PutBack(u32),
}

impl Consents {
    /// Whom the mark names, and how many more act, or that the person stopped
    /// them all: None while nobody acts.
    pub fn status(&self) -> Option<(String, usize)> {
        if self.is_stopped() {
            return Some((STOPPED.to_owned(), 0));
        }
        let mut clients = self.acting.clients();
        let first = clients.next()?.name;
        Some((first.to_owned(), clients.count()))
    }

    /// The rows of the list of what the clients do now, and what choosing
    /// some of them does. No row opens the log while there is no actionsd to
    /// show it.
    pub fn listed(&self) -> (Vec<Row>, Vec<(usize, ForAll)>) {
        let line = |words: &str, key| Row::Line {
            words: words.to_owned(),
            key,
            mark: Mark::None,
            off: false,
        };
        // The heading and a gap come first.
        let (mut rows, mut does) = (Vec::new(), Vec::new());
        for client in self.acting.clients() {
            let (name, doing) = (client.name.to_owned(), client.doing.to_owned());
            rows.push(Row::Client { name, doing });
            // One whose changes nobody can note has none to show.
            if self.after.knows(client.number) {
                for (words, chooses) in
                    [(DID, ForAll::Did(client.number)), (LAST, ForAll::PutBack(client.number))]
                {
                    does.push((2 + rows.len(), chooses));
                    rows.push(line(words, ""));
                }
            }
        }
        let mut chooses = Vec::new();
        if self.is_stopped() {
            // A client whose call is ending does nothing more.
            (rows, does) = (vec![Row::Says(STOPPED.to_owned())], Vec::new());
            chooses.push((GO_ON, "", ForAll::GoOn));
            if let Some(can_go_back) = self.after.can_ask() {
                chooses.push((if can_go_back { PUT_BACK } else { END }, "", ForAll::Ask));
            }
        } else if rows.is_empty() {
            rows.push(Row::Says(NOBODY.to_owned()));
        } else {
            rows.insert(0, Row::Says(HEADING.to_owned()));
            rows.insert(1, Row::Gap);
            chooses.push((STOP, STOP_KEYS, ForAll::Stop));
        }
        if self.object.is_some() {
            chooses.push((LOG, "", ForAll::Log));
        }
        if !chooses.is_empty() {
            rows.push(Row::Gap);
        }
        let first = rows.len();
        does.extend(chooses.iter().enumerate().map(|(at, (.., does))| (first + at, *does)));
        rows.extend(chooses.into_iter().map(|(words, key, _)| line(words, key)));
        (rows, does)
    }
}
