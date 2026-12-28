// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the person points at a color with, for a program that asked for one
//! ([`crate::capture`], ADR 1274).
//!
//! An [`Eyedropper`] has the screens as they stood when it began, **as others
//! may have them**: a window that no picture for others has is a plate in it,
//! and what is under that plate is not here at all. The place that the pointer
//! or the arrow keys are at is one pixel of a screen, which [`look`] draws
//! large with those around it. A press or Enter takes its color, and Escape
//! takes none.
//!
//! It is told of each motion, press and key, and answers with what is to be
//! done ([`Does`]); [`crate::desktop`] passes it the input. A program hears
//! of none of this but the color that is taken in the end.

pub mod look;

use input::abi::{
    KEY_DOWN, KEY_ENTER, KEY_ESC, KEY_KPENTER, KEY_LEFT, KEY_RIGHT, KEY_SPACE, KEY_UP,
};
use smithay::utils::{Logical, Point, Rectangle};
use window_frame::Rect;

use self::look::Drawn;
use super::taking::On;
use crate::look::Dress;
use crate::picture::Picture;

/// How many pixels an arrow key goes, and how many with Shift held.
const STEPS: (i32, i32) = (1, 10);

/// How long the eyedropper shows before a press takes a color. The second
/// press of a double press, which began in the program's own window, takes
/// none: the person has not seen yet what they would give.
const SEEN_NS: u64 = 300_000_000;

/// What follows from a motion, a press or a key.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Does {
    /// Nothing.
    Nothing,
    /// Another pixel is the one.
    Changed,
    /// The pointer goes to the middle of another pixel.
    Goes(Point<f64, Logical>),
    /// The person took this color: its red, green and blue.
    Takes([u8; 3]),
    /// They would take what no program is told.
    Refuses,
    /// They take none.
    Leaves,
}

/// A pixel: the place of its screen among the pictures, and its own on that
/// screen.
pub type At = (usize, (i32, i32));

/// A screen, and its picture as others may have it.
#[derive(Debug)]
pub struct Still {
    /// Where it is, and how large.
    pub on: On,
    /// Its picture.
    pub picture: Picture,
}

/// The person on their way to a color.
#[derive(Debug)]
pub struct Eyedropper {
    stills: Vec<Still>,
    /// What lies on the desktop, from the front to the back, and whether a
    /// picture for others leaves it out.
    lies: Vec<(Rectangle<i32, Logical>, bool)>,
    /// The pixel that is pointed at.
    at: At,
    /// When it was first shown, on the clock of the frames.
    shown_ns: Option<u64>,
    /// Whether the button went down on a color.
    held: bool,
    drawn: Drawn,
}

/// What says what the program is to do with the color: whose it is, and what
/// for, or nothing.
#[derive(Clone, Copy, Debug)]
pub struct Asker<'a> {
    /// What the program is called.
    pub name: &'a str,
    /// Its own words.
    pub reason: &'a str,
}

impl Eyedropper {
    /// One for `asker` on `stills`, of which there is one at least, with the
    /// pointer at `at`. `lies` has what is on the desktop, from the front to
    /// the back, and whether a picture for others leaves it out.
    pub fn new(
        dress: &Dress,
        asker: Asker<'_>,
        stills: Vec<Still>,
        lies: Vec<(Rectangle<i32, Logical>, bool)>,
        at: Point<f64, Logical>,
    ) -> Eyedropper {
        let drawn = Drawn::new(dress, asker, &stills);
        let mut dropper =
            Eyedropper { stills, lies, at: (0, (0, 0)), shown_ns: None, held: false, drawn };
        dropper.moved(at);
        dropper.settle(dress);
        dropper
    }

    /// A frame has it at `now_ns`.
    pub fn shows(&mut self, now_ns: u64) {
        self.shown_ns.get_or_insert(now_ns);
    }

    /// Whether the person had time to see it by `time_ns`.
    fn is_seen(&self, time_ns: u64) -> bool {
        self.shown_ns.is_some_and(|shown| time_ns >= shown.saturating_add(SEEN_NS))
    }

    /// The screens' pictures.
    pub fn stills(&self) -> &[Still] {
        &self.stills
    }

    /// Which pixel it is.
    #[cfg(test)]
    pub fn at(&self) -> At {
        self.at
    }

    /// The middle of the pixel, on the desktop.
    fn middle(&self) -> Point<f64, Logical> {
        let (on, (x, y)) = self.at;
        let on = &self.stills[on].on;
        let points = |pixels: i32| (f64::from(pixels) + 0.5) / on.zoom.number();
        on.area.loc.to_f64() + Point::from((points(x), points(y)))
    }

    /// Whether what shows at the pixel is left out of what others have.
    fn is_hidden(&self) -> bool {
        let at = self.middle();
        self.lies.iter().find(|(area, _)| area.to_f64().contains(at)).is_some_and(|(_, out)| *out)
    }

    /// The red, green and blue of the pixel, or none where the picture has a
    /// plate for what shows there.
    pub fn color(&self) -> Option<[u8; 3]> {
        let (on, (x, y)) = self.at;
        let pixel = self.stills[on].picture.part(Rect::new(x, y, 1, 1));
        let [blue, green, red, _] = pixel[..] else { return None };
        (!self.is_hidden()).then_some([red, green, blue])
    }

    /// What the screen reader says of the pixel.
    pub fn says(&self) -> String {
        self.color().map_or_else(|| look::HIDDEN.to_owned(), look::called)
    }

    /// The pointer went to `at`.
    pub fn moved(&mut self, at: Point<f64, Logical>) -> Does {
        let on = self.stills.iter().position(|still| still.on.area.to_f64().contains(at));
        let on = on.unwrap_or(self.at.0);
        let still = &self.stills[on].on;
        let from = (at - still.area.loc.to_f64()).upscale(still.zoom.number());
        let within = |value: f64, count: i32| (value.floor() as i32).clamp(0, (count - 1).max(0));
        let to = (on, (within(from.x, still.size.0), within(from.y, still.size.1)));
        if std::mem::replace(&mut self.at, to) == to { Does::Nothing } else { Does::Changed }
    }

    /// The button went down at `at` at `time_ns`.
    pub fn pressed(&mut self, time_ns: u64, at: Point<f64, Logical>) -> Does {
        self.held = self.is_seen(time_ns);
        self.moved(at)
    }

    /// The button went up at `at`: the color under it is the one, however far
    /// the pointer went meanwhile.
    pub fn released(&mut self, at: Point<f64, Logical>) -> Does {
        let moved = self.moved(at);
        if std::mem::take(&mut self.held) { self.taken() } else { moved }
    }

    fn taken(&self) -> Does {
        self.color().map_or(Does::Refuses, Does::Takes)
    }

    /// The key of Linux code `code` went down at `time_ns`, with Shift held or
    /// not. Any other key than those that it says does nothing.
    pub fn key(&mut self, time_ns: u64, code: u16, shift: bool) -> Does {
        let step = if shift { STEPS.1 } else { STEPS.0 };
        let (x, y) = match code {
            KEY_ESC => return Does::Leaves,
            KEY_ENTER | KEY_KPENTER | KEY_SPACE if self.is_seen(time_ns) => return self.taken(),
            KEY_LEFT => (-step, 0),
            KEY_RIGHT => (step, 0),
            KEY_UP => (0, -step),
            KEY_DOWN => (0, step),
            _ => return Does::Nothing,
        };
        // An arrow stays on its screen, and stops at the edge.
        let (on, at) = self.at;
        let size = self.stills[on].on.size;
        let within = |value: i32, count: i32| value.clamp(0, (count - 1).max(0));
        self.at = (on, (within(at.0 + x, size.0), within(at.1 + y, size.1)));
        Does::Goes(self.middle())
    }

    /// Draws what shows of the pixel, if it is another than was drawn last.
    pub fn settle(&mut self, dress: &Dress) {
        let (at, color) = (self.at, self.color());
        self.drawn.settle(dress, &self.stills[at.0], at, color);
    }

    /// The boxes over the screens, and their pictures.
    pub fn drawn(&self) -> &Drawn {
        &self.drawn
    }
}

#[cfg(test)]
mod tests;
