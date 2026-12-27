// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Windows as plates while a view of the desktop's moves them, on a machine
//! that is too slow for their pictures (ADR 1202).
//!
//! A plate is a rectangle in the color of the window's frame, with the line
//! around it that tells it from the next, and the window's title in its
//! middle: one color costs next to nothing to draw, and the title is drawn
//! once ([`Plate`]). A motion that keeps its beat
//! with plates shows the person where the windows go better than one that
//! stumbles with pictures. The pictures are there again as soon as the
//! windows rest.
//!
//! A private window is a plate in every view, a dark one ([`hidden`]) with no
//! title of its own on it ([`crate::scene::Desk`]).

use std::collections::BTreeMap;

use smithay::backend::renderer::element::Id;
use window_frame::letters::fitted;
use window_frame::theme::ORDINARY_ROWS;
use window_frame::{Canvas, Colour, Rect, Theme, Zoom};

use crate::look::Dress;
use crate::picture::Picture;

/// How many frames in a row that come late have the windows be plates: one
/// or two are late now and then on every machine.
const LATE_MOST: u8 = 3;

/// For how long they are plates in every motion after that, in nanoseconds,
/// the first time: a short stall of a machine that is fast enough is over
/// then.
const PLATES_FIRST_NS: u64 = 10_000_000_000;

/// How many times as long they are plates each time the pictures come late
/// again, and the longest, in nanoseconds: a machine that is too slow for
/// them tries them seldom.
const PLATES_GROW: u64 = 4;
const PLATES_MOST_NS: u64 = 600_000_000_000;

/// How wide a title on a plate is at the most, in points: as much as fits
/// on the plates of a dozen windows side by side.
const TITLE_WIDTH: i32 = 160;

/// Whether the frames of the screens whose windows move come in time.
#[derive(Debug, Default)]
pub struct Beats {
    /// When the last frame of a motion showed on each screen, by its name,
    /// and how many in a row came late: a screen whose windows rest has
    /// none.
    screens: BTreeMap<String, (u64, u8)>,
    /// Until when windows that move are plates, and for how long that was.
    until_ns: u64,
    plates_ns: u64,
}

impl Beats {
    /// A frame showed on `screen` at `now_ns`, a screen that shows one each
    /// `refresh_ns`, while its windows move.
    pub fn shown(&mut self, screen: &str, now_ns: u64, refresh_ns: u64) {
        let (last, late) = self.screens.get(screen).copied().unwrap_or((now_ns, 0));
        // Half a refresh of doubt: a frame is told of a little early or late.
        let in_time = now_ns.saturating_sub(last) <= refresh_ns.saturating_add(refresh_ns / 2);
        let late = if in_time || refresh_ns == 0 { 0 } else { late + 1 };
        if late >= LATE_MOST {
            self.plates_ns = self.plates_from(now_ns);
            self.until_ns = now_ns.saturating_add(self.plates_ns);
        }
        self.screens.insert(screen.to_owned(), (now_ns, late.min(LATE_MOST - 1)));
    }

    /// For how long windows that move are plates from `now_ns` on, where
    /// frames came late: longer where the pictures had just had another try,
    /// and as long as before where the plates come late too.
    fn plates_from(&self, now_ns: u64) -> u64 {
        if self.plates_ns == 0 || now_ns >= self.until_ns.saturating_add(PLATES_MOST_NS) {
            PLATES_FIRST_NS
        } else if self.have_plates(now_ns) {
            self.plates_ns
        } else {
            self.plates_ns.saturating_mul(PLATES_GROW).min(PLATES_MOST_NS)
        }
    }

    /// The windows of the screens that none `moves` on rest: the time until
    /// the next frame of one says nothing.
    pub fn rest_but(&mut self, moves: impl Fn(&str) -> bool) {
        self.screens.retain(|screen, _| moves(screen));
    }

    /// Whether windows that move are plates at `now_ns`.
    pub fn have_plates(&self, now_ns: u64) -> bool {
        now_ns < self.until_ns
    }
}

/// The plate of a window.
#[derive(Debug)]
pub struct Plate {
    /// What the renderer knows its color by, and the line around it.
    fill: Id,
    line: Id,
    /// The same of each side of the line around the window's small picture.
    sides: [Id; 4],
    /// The title that `picture` shows, and the zoom of the screen it was
    /// drawn for, if it was.
    drawn: Option<(String, Zoom)>,
    /// It, unless there is nothing to be read.
    picture: Option<Picture>,
}

impl Default for Plate {
    fn default() -> Plate {
        let sides = std::array::from_fn(|_| Id::new());
        Plate { fill: Id::new(), line: Id::new(), sides, drawn: None, picture: None }
    }
}

impl Plate {
    /// Has it show `title`, the title of a window that is `elevated` or not,
    /// on a screen at `zoom`.
    pub fn show(&mut self, dress: &Dress, zoom: Zoom, title: &str, elevated: bool) {
        if self.drawn.as_ref().is_some_and(|(shows, of)| shows == title && *of == zoom) {
            return;
        }
        self.picture = written(dress, zoom, title, elevated);
        self.drawn = Some((title.to_owned(), zoom));
    }

    /// The desktop looks otherwise, and it is drawn again.
    pub fn forget(&mut self) {
        self.drawn = None;
    }

    /// What the renderer knows its color by, and the line around it.
    pub fn ids(&self) -> (&Id, &Id) {
        (&self.fill, &self.line)
    }

    /// What the renderer knows the sides of the line by that is around the
    /// window's small picture, where it rests in a view.
    pub fn sides(&self) -> &[Id; 4] {
        &self.sides
    }

    /// Its title, from the corner of the letters.
    pub fn title(&self) -> Option<&Picture> {
        self.picture.as_ref()
    }
}

/// The colors of the plate of a window that is `elevated` or not, and of the
/// line around it: those of the frame of the window the person works in.
pub fn colors(theme: &Theme, elevated: bool) -> (Colour, Colour) {
    of_frame(theme, true, elevated)
}

/// The colors of the plate of a private window that is `elevated` or not, and
/// of the line around it, which has the color of another window's frame, or
/// that of the frame's own line where the frame is as black as the plate, as
/// in high contrast.
pub fn hidden(theme: &Theme, elevated: bool) -> (Colour, Colour) {
    let (frame, line) = of_frame(theme, false, elevated);
    (theme.hidden, if frame == theme.hidden { line } else { frame })
}

/// The color of the frame of a window that is `active`, `elevated` or not, in
/// the middle of its bar, and of the line around it, over the desktop's own
/// color where that shows through.
fn of_frame(theme: &Theme, active: bool, elevated: bool) -> (Colour, Colour) {
    let tone = theme.tone(active, elevated);
    let whole = |color: Colour| theme.ground.towards(color.covering(u8::MAX), color.cover);
    (whole(tone.fill.at(theme.bar / 2, ORDINARY_ROWS)), whole(tone.outline))
}

/// `title` as it stands on the plate of a window that is `elevated` or not,
/// for a screen at `zoom`. `None` if there is nothing to be read.
fn written(dress: &Dress, zoom: Zoom, title: &str, elevated: bool) -> Option<Picture> {
    let (theme, letters) = (dress.theme.zoomed(zoom), &*dress.letters);
    let face = theme.text.title_face();
    let words = fitted(letters, face, zoom.pixels(TITLE_WIDTH), title.trim())?;
    let rect = Rect::new(0, 0, letters.width(face, &words), letters.rows(face));
    let write = |canvas: &mut Canvas<'_>| {
        canvas.clear();
        letters.write(canvas, (0, 0), face, &words, theme.tone(true, elevated).title);
    };
    (rect.w > 0 && rect.h > 0).then(|| Picture::of(zoom, rect, write))
}

#[cfg(test)]
mod tests {
    use super::*;

    const REFRESH: u64 = 16_666_666;

    /// Tells `beats` of frames that come `each` refreshes after one another,
    /// `count` of them, the first of them `from` refreshes in. Returns when
    /// the last was.
    fn frames(beats: &mut Beats, from: u64, each: u64, count: u64) -> u64 {
        for frame in 0..count {
            beats.shown("s", (from + frame * each) * REFRESH, REFRESH);
        }
        (from + (count - 1) * each) * REFRESH
    }

    #[test]
    fn three_frames_in_a_row_that_come_late_have_plates_for_some_seconds() {
        let mut beats = Beats::default();
        // The first says nothing, and two after it are late.
        let last = frames(&mut beats, 10, 2, 3);
        assert!(!beats.have_plates(last));
        let last = frames(&mut beats, 16, 2, 1);
        assert!(beats.have_plates(last));
        assert!(beats.have_plates(last + PLATES_FIRST_NS - 1));
        assert!(!beats.have_plates(last + PLATES_FIRST_NS));
    }

    /// Has `beats` stumble at `now_ns`, and returns for how long windows are
    /// plates after that.
    fn stumbles(beats: &mut Beats, now_ns: u64) -> u64 {
        beats.rest_but(|_| false);
        let last = frames(beats, now_ns / REFRESH, 2, 4);
        let ends = beats.until_ns;
        assert!(beats.have_plates(last) && !beats.have_plates(ends));
        ends - last
    }

    #[test]
    fn pictures_that_come_late_at_each_try_are_tried_less_and_less() {
        const SECOND: u64 = 1_000_000_000;
        let mut beats = Beats::default();
        let mut now = SECOND;
        for seconds in [10, 40, 160, 600, 600] {
            assert_eq!(stumbles(&mut beats, now), seconds * SECOND);
            // Plates that come late too say nothing of the pictures.
            assert_eq!(stumbles(&mut beats, now + SECOND), seconds * SECOND);
            now = beats.until_ns + SECOND;
        }
        // Once they kept their beat for as long as that, a stall is short.
        let kept = beats.until_ns + PLATES_MOST_NS;
        assert_eq!(stumbles(&mut beats, kept), 10 * SECOND);
    }

    #[test]
    fn a_frame_in_time_between_late_ones_and_a_rest_begin_the_count_again() {
        let mut beats = Beats::default();
        frames(&mut beats, 10, 2, 3);
        frames(&mut beats, 15, 2, 3);
        assert!(!beats.have_plates(20 * REFRESH));
        beats.rest_but(|_| false);
        let last = frames(&mut beats, 100, 2, 3);
        assert!(!beats.have_plates(last));
    }

    #[test]
    fn a_screen_whose_beat_is_not_known_has_no_late_frames() {
        let mut beats = Beats::default();
        for frame in 0..20 {
            beats.shown("s", frame * 100 * REFRESH, 0);
        }
        assert!(!beats.have_plates(2000 * REFRESH));
    }

    #[test]
    fn a_title_is_drawn_once_and_again_when_it_is_another() {
        let dress = Dress::default();
        let mut plate = Plate::default();
        plate.show(&dress, Zoom::ONE, "Letter", false);
        let pixels = plate.title().unwrap().pixels();
        assert!(pixels.iter().any(|part| *part != 0));
        // A title that is the same is not drawn: what is there stays.
        plate.picture = None;
        plate.show(&dress, Zoom::ONE, "Letter", false);
        assert!(plate.title().is_none());
        plate.show(&dress, Zoom::ONE, "Other", false);
        assert!(plate.title().is_some_and(|other| other.pixels() != pixels));
        plate.show(&dress, Zoom::ONE, "  ", false);
        assert!(plate.title().is_none());
    }

    #[test]
    fn a_long_title_is_cut_to_what_a_plate_has_room_for() {
        let mut plate = Plate::default();
        plate.show(&Dress::default(), Zoom::ONE, &"long ".repeat(100), false);
        let wide = plate.title().unwrap().rect().w;
        assert!((TITLE_WIDTH / 2..=TITLE_WIDTH).contains(&wide), "{wide}");
    }

    #[test]
    fn a_plate_hides_what_lies_under_it() {
        for elevated in [false, true] {
            let (fill, line) = colors(&Theme::basic(), elevated);
            assert_eq!((fill.cover, line.cover), (u8::MAX, u8::MAX));
            assert_ne!(fill, line);
        }
    }
}
