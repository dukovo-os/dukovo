// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The pointer locator (ADR 1172): with `pointer.locate` on, Ctrl pressed
//! and let go with nothing between draws rings that close on the
//! pointer's tip, so a person who lost the pointer finds it.
//!
//! A tap is Ctrl, left or right, pressed alone and let go within
//! [`TAP_MOST`], with no other key, button, wheel or pinch between
//! ([`Tap`]). The rings then show for [`SHOWS_FOR`], their radius from
//! [`WIDEST`] points to [`NARROWEST`], fast at first and slowing; with
//! motion reduced, one ring stays still at [`STILL`] points for as long.
//! They follow the pointer while they show, and another tap starts them
//! again.
//!
//! The rings are a picture of windowd's own over everything the screen
//! shows, under the pointer, drawn anew for each frame while they show
//! ([`Locator::step`]). Their sizes are the screen's: on a magnified
//! screen they are drawn as much smaller as the screen is enlarged, so
//! they show as large as on a screen that is not, and a lens shows them
//! about the tip it enlarges, smaller where the lens is too small for
//! the widest.
//!
//! It writes no log line. The boot test `desktop-seeing` taps Ctrl with
//! `pointer.locate` off and on and looks for the rings about the tip.

use smithay::utils::{Logical, Point};
use window_frame::{Colour, Rect, Theme, Zoom};

use crate::picture::Picture;
use crate::scene::Over;

/// How long Ctrl may be held for its press and release to be a tap, in
/// nanoseconds: one held longer is held for something else.
pub const TAP_MOST: u64 = 1_000_000_000;

/// How long the rings show, in nanoseconds.
pub const SHOWS_FOR: u64 = 600_000_000;

/// The radius the rings start from, and end at, in points of the screen
/// the pointer is on.
const WIDEST: f64 = 64.0;
const NARROWEST: f64 = 8.0;

/// The radius of the ring that stays still while motion is reduced.
const STILL: f64 = 32.0;

/// How wide the ring's line is, in the theme's color, and the dark line
/// at each side of it, with which it shows on any ground, in points.
const LINE: f64 = 2.0;
const EDGE: f64 = 1.0;

/// The evdev codes of the two Ctrl keys.
const LEFT_CTRL: u16 = 29;
const RIGHT_CTRL: u16 = 97;

/// Whether Ctrl was pressed and let go alone. It is told of the keys the
/// person presses, before sticky keys make of them what the programs
/// are told, so that a Ctrl that sticky keys hold down is tapped too.
#[derive(Debug, Default)]
pub struct Tap {
    /// The keys the person holds down.
    held: Vec<u16>,
    /// When Ctrl went down with no other key held, while nothing else
    /// has happened since.
    down_at: Option<u64>,
}

impl Tap {
    /// The person pressed the key `code`, or let it go, at `now_ns`.
    /// Returns whether this ends a tap of Ctrl.
    pub fn key(&mut self, code: u16, pressed: bool, now_ns: u64) -> bool {
        let ctrl = matches!(code, LEFT_CTRL | RIGHT_CTRL);
        if pressed {
            let alone = self.held.iter().all(|held| *held == code);
            if !self.held.contains(&code) {
                self.held.push(code);
            }
            self.down_at = (ctrl && alone).then_some(now_ns);
            return false;
        }
        self.held.retain(|held| *held != code);
        let down_at = self.down_at.take();
        ctrl && down_at.is_some_and(|down_at| now_ns.saturating_sub(down_at) <= TAP_MOST)
    }

    /// The person did something other than a key: a button, the wheel,
    /// a scroll or a gesture of the touchpad. Ctrl held for it is no tap.
    pub fn spoil(&mut self) {
        self.down_at = None;
    }

    /// Every key counts as let go: a device's events were lost, or the
    /// desktop went to the back.
    pub fn let_go(&mut self) {
        self.held.clear();
        self.down_at = None;
    }
}

/// The rings while they show.
#[derive(Debug)]
pub struct Locator {
    /// When they began, on the monotonic clock.
    from: u64,
    /// Whether motion is reduced: one ring that stays still.
    still: bool,
    /// Where on the desktop the picture's corner lies, and the picture.
    at: Point<i32, Logical>,
    picture: Picture,
}

impl Locator {
    /// Rings that begin at `now_ns`, still if motion is reduced. They
    /// show from the first frame [`Locator::step`] draws.
    pub fn new(now_ns: u64, still: bool) -> Locator {
        Locator { from: now_ns, still, at: Point::default(), picture: Picture::default() }
    }

    /// Draws the rings as they are at `now_ns` about the pointer's tip,
    /// at `tip` of the desktop, for a screen at `zoom` enlarged `times`
    /// by the magnifier, through a lens of `lens` points if it is one, in
    /// `theme`'s colors. Returns whether they still show; once they do
    /// not, nothing was drawn.
    pub fn step(
        &mut self,
        now_ns: u64,
        tip: Point<f64, Logical>,
        (zoom, times, lens): (Zoom, f64, Option<(f64, f64)>),
        theme: &Theme,
    ) -> bool {
        let Some(radius) = radius(now_ns.saturating_sub(self.from), self.still) else {
            return false;
        };
        let radius = radius * fit(lens);
        // The picture is drawn for the pixels it shows in, up to the
        // largest zoom, and each length is made as much smaller as the
        // screen is enlarged: a length of the screen's points is `per`
        // pixels of the picture.
        let times = times.max(1.0);
        let picture_zoom = Zoom::nearest(zoom.number() * times);
        let per = picture_zoom.number() / times;
        // The picture's corner is the whole point the tip is in; the
        // rings' middle is where in that point the tip is.
        let corner = (tip.x.floor(), tip.y.floor());
        let middle = (
            (tip.x - corner.0) * picture_zoom.number(),
            (tip.y - corner.1) * picture_zoom.number(),
        );
        let rings = rings(middle, radius, per);
        let color = theme.reading_mark_color;
        self.picture.draw(picture_zoom, rings[0], |canvas| {
            let widths = [(EDGE, Colour::BLACK), (LINE, color), (EDGE, Colour::BLACK)];
            for (rect, (width, color)) in rings.iter().zip(widths) {
                let width = whole(width * per).max(1);
                canvas.ring(*rect, rect.w / 2, width, color);
            }
        });
        #[expect(clippy::cast_possible_truncation, reason = "a place on the desktop, which fits")]
        let at = Point::from((corner.0 as i32, corner.1 as i32));
        self.at = at;
        true
    }

    /// The rings' picture, and where it lies on the desktop.
    pub fn over(&self) -> Over<'_> {
        Over { at: self.at, picture: &self.picture }
    }
}

/// The radius of the rings `elapsed` nanoseconds after they began, in the
/// screen's points, to the middle of their line; none once they are
/// over. They close fast at first and slow towards the tip (a cubic
/// easing out), or stay still when motion is reduced.
pub fn radius(elapsed: u64, still: bool) -> Option<f64> {
    if elapsed >= SHOWS_FOR {
        return None;
    }
    if still {
        return Some(STILL);
    }
    #[expect(clippy::cast_precision_loss, reason = "nanoseconds of less than a second")]
    let done = elapsed as f64 / SHOWS_FOR as f64;
    let eased = 1.0 - (1.0 - done).powi(3);
    Some(WIDEST - (WIDEST - NARROWEST) * eased)
}

/// How much smaller the rings are drawn to show whole in a lens of
/// `lens` points about the tip, which is in its middle: one for none.
fn fit(lens: Option<(f64, f64)>) -> f64 {
    let widest = WIDEST + LINE / 2.0 + EDGE;
    lens.map_or(1.0, |(width, height)| (width.min(height) / 2.0 / widest).min(1.0))
}

/// The boxes of the three rings about `middle`, in the picture's pixels,
/// for a ring of `radius` points to the middle of its theme-colored line,
/// with `per` pixels to a point: the dark line outside, the line in the
/// theme's color, and the dark line inside, each box inside the last.
fn rings(middle: (f64, f64), radius: f64, per: f64) -> [Rect; 3] {
    let outside = radius + LINE / 2.0 + EDGE;
    [outside, outside - EDGE, outside - EDGE - LINE].map(|radius| {
        let radius = radius * per;
        let (left, top) = (whole(middle.0 - radius), whole(middle.1 - radius));
        let side = whole(2.0 * radius).max(1);
        Rect::new(left, top, side, side)
    })
}

/// `length` to the nearest whole pixel.
#[expect(clippy::cast_possible_truncation, reason = "a length in a picture, which fits")]
fn whole(length: f64) -> i32 {
    length.round() as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    const LATER: u64 = 100_000_000;

    #[test]
    fn ctrl_pressed_and_let_go_alone_is_a_tap() {
        let mut tap = Tap::default();
        assert!(!tap.key(LEFT_CTRL, true, 0));
        assert!(tap.key(LEFT_CTRL, false, LATER));
        // The right Ctrl too, and only once for a press.
        assert!(!tap.key(RIGHT_CTRL, true, 0));
        assert!(tap.key(RIGHT_CTRL, false, LATER));
        assert!(!tap.key(RIGHT_CTRL, false, LATER));
    }

    #[test]
    fn ctrl_with_another_key_held_long_or_with_the_pointer_is_no_tap() {
        let mut tap = Tap::default();
        // Ctrl+C.
        tap.key(LEFT_CTRL, true, 0);
        tap.key(46, true, 1);
        tap.key(46, false, 2);
        assert!(!tap.key(LEFT_CTRL, false, 3));
        // Ctrl pressed and let go while Shift is held.
        tap.key(42, true, 0);
        tap.key(LEFT_CTRL, true, 1);
        assert!(!tap.key(LEFT_CTRL, false, 2));
        tap.key(42, false, 3);
        // Held longer than a tap.
        tap.key(LEFT_CTRL, true, 0);
        assert!(!tap.key(LEFT_CTRL, false, TAP_MOST + 1));
        // A click, or the wheel, with Ctrl held.
        tap.key(LEFT_CTRL, true, 0);
        tap.spoil();
        assert!(!tap.key(LEFT_CTRL, false, 1));
        // Another key alone is not Ctrl.
        tap.key(42, true, 0);
        assert!(!tap.key(42, false, 1));
        // Nothing is held now, so Ctrl alone is a tap again.
        tap.key(LEFT_CTRL, true, 0);
        assert!(tap.key(LEFT_CTRL, false, 1));
    }

    #[test]
    fn keys_lost_with_their_device_hold_nothing() {
        let mut tap = Tap::default();
        tap.key(42, true, 0);
        tap.let_go();
        tap.key(LEFT_CTRL, true, 1);
        assert!(tap.key(LEFT_CTRL, false, 2));
    }

    #[test]
    fn the_rings_close_on_the_tip_slowing_and_are_gone_after_their_time() {
        assert_eq!(radius(0, false), Some(WIDEST));
        let steps: Vec<f64> =
            (0..SHOWS_FOR).step_by(50_000_000).filter_map(|at| radius(at, false)).collect();
        assert!(steps.windows(2).all(|pair| pair[1] < pair[0]), "{steps:?}");
        let closed: Vec<f64> = steps.windows(2).map(|pair| pair[0] - pair[1]).collect();
        assert!(closed.windows(2).all(|pair| pair[1] <= pair[0]), "{closed:?}");
        assert!(radius(SHOWS_FOR - 1, false).is_some_and(|last| last - NARROWEST < 0.01));
        assert_eq!(radius(SHOWS_FOR, false), None);
        // With motion reduced one ring stays still as long.
        assert_eq!(radius(0, true), Some(STILL));
        assert_eq!(radius(SHOWS_FOR - 1, true), Some(STILL));
        assert_eq!(radius(SHOWS_FOR, true), None);
    }

    #[test]
    fn each_ring_lies_inside_the_last_about_the_tip() {
        // The tip is half a point in, a pixel at two pixels a point.
        let rings = rings((1.0, 1.0), 32.0, 2.0);
        for rect in rings {
            // Twice the box's middle, which is twice the tip's place.
            assert_eq!((rect.x * 2 + rect.w, rect.y * 2 + rect.h), (2, 2), "{rect:?}");
        }
        let widths = rings.map(|rect| rect.w);
        assert_eq!(widths, [2 * 2 * 34, 2 * 2 * 33, 2 * 2 * 31]);
    }

    #[test]
    fn the_picture_shows_the_ring_at_its_radius_and_nothing_at_the_tip() {
        let theme = Theme::basic();
        let mut locator = Locator::new(0, true);
        let tip = Point::from((100.0, 200.0));
        assert!(locator.step(1, tip, (Zoom::ONE, 1.0, None), &theme));
        let over = locator.over();
        assert_eq!(over.at, Point::from((100, 200)));
        let (rect, pixels) = (over.picture.rect(), over.picture.pixels());
        let cover = |x: i32, y: i32| {
            let at = ((y - rect.y) * rect.w + (x - rect.x)) as usize * 4;
            pixels[at + 3]
        };
        // The theme's line, STILL points right of the tip, covers all;
        // the tip itself shows what is under it.
        assert_eq!(cover(STILL as i32, 0), 255);
        assert_eq!(cover(0, 0), 0);
        assert!(!locator.step(SHOWS_FOR, tip, (Zoom::ONE, 1.0, None), &theme));
    }

    #[test]
    fn on_a_magnified_screen_the_picture_is_drawn_for_its_pixels_and_as_much_smaller() {
        let theme = Theme::basic();
        let mut locator = Locator::new(0, true);
        let tip = Point::from((10.25, 10.75));
        assert!(locator.step(1, tip, (Zoom::ONE, 2.0, None), &theme));
        let picture = locator.over().picture;
        assert_eq!(picture.zoom(), Zoom::nearest(2.0));
        // Two pixels a point, and half as many points: as many pixels
        // across as on a screen that is not magnified.
        let unmagnified = rings((0.0, 0.0), STILL, 1.0)[0].w;
        assert!(picture.rect().w.abs_diff(unmagnified) <= 1, "{:?}", picture.rect());
    }

    #[test]
    fn through_a_small_lens_the_rings_are_as_much_smaller_as_they_must_be_to_show_whole() {
        assert_eq!(fit(None), 1.0);
        assert_eq!(fit(Some((400.0, 300.0))), 1.0);
        // The smallest lens is 100 points high: the widest rings, their
        // dark line outside too, reach its edges and no further.
        let widest = (WIDEST + LINE / 2.0 + EDGE) * fit(Some((160.0, 100.0)));
        assert!((widest - 50.0).abs() < 1e-9, "{widest}");
        let theme = Theme::basic();
        let mut locator = Locator::new(0, false);
        let tip = Point::from((10.0, 10.0));
        assert!(locator.step(0, tip, (Zoom::ONE, 2.0, Some((160.0, 100.0))), &theme));
        // Two pixels a point and half as many points: the lens's 100.
        let across = locator.over().picture.rect().h;
        assert!(across <= 102, "{across}");
    }
}
