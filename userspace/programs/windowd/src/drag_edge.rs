// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A drag held at the left or right edge of a screen, which brings the
//! desktop beside the one that shows (ADR 1227).
//!
//! The person holds the pointer within [`REACH`] points of the edge for
//! [`HOLDS_NS`]. A ring beside the pointer fills meanwhile, about an arrow
//! to where the desktop comes from, or is full from the start where nothing
//! moves on this desktop. Held on, the next one comes after as long
//! again. An edge with no desktop beyond it brings none and shows no ring,
//! and neither does one that another screen lies beyond at the pointer's
//! height: the pointer goes on to that screen.
//!
//! It writes no log line. The test
//! `a_drag_held_at_the_screens_edge_goes_to_the_desktop_beside` drives it.

use smithay::utils::{Logical, Point, Rectangle};
use window_frame::canvas::Line;
use window_frame::{Canvas, Rect, Theme, Zoom};

use crate::picture::Picture;
use crate::scene::Over;
use crate::shell::Shell;
use crate::windows::desks::Desk;

/// How near the edge the pointer is to be, in points.
const REACH: f64 = 2.0;

/// How long the drag is held there before the desktop comes, in
/// nanoseconds: as long as it is held on a folder that opens.
pub const HOLDS_NS: u64 = 600_000_000;

/// The radius of the ring to the middle of its line, and how far from the
/// edge and over the pointer's tip its middle is, in points.
const RADIUS: i32 = 13;
const AWAY: i32 = 30;

/// How wide the ring's line and the arrow's strokes are, in points.
const LINE: f32 = 3.0;
const STEM: f32 = 2.0;

/// How far the arrow reaches up and down from the ring's middle, in points.
const ARROW: f32 = 5.0;

/// How many strokes a part of the ring is drawn with: so many that no
/// corner shows.
const STROKES: u8 = 48;

/// The edge of a screen that a drag is held at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// The desktop before the one that shows lies there.
    Left,
    /// The one after it.
    Right,
}

impl Side {
    /// The way to the desktop that lies there.
    pub fn desk(self) -> Desk {
        Desk::Step { back: self == Side::Left }
    }
}

impl Shell {
    /// The screen, by its name, and the edge of it that the person holds a
    /// drag at, if a desktop lies beyond it.
    pub fn drag_at_edge(&self) -> Option<(String, Side)> {
        if !self.clipboard.drags() {
            return None;
        }
        let at = self.pointer_at();
        let area = self.windows.screen_at(at);
        let side = side_of(area, at)?;
        let x = if side == Side::Left { area.loc.x - 1 } else { area.loc.x + area.size.w };
        let beyond = Point::from((f64::from(x), at.y));
        if self.windows.screens().iter().any(|(_, area)| area.to_f64().contains(beyond)) {
            return None;
        }
        let screen = self.windows.screen_name_at(at)?;
        let row = self.windows.desks().row(&screen);
        let last = if side == Side::Left { 0 } else { row.count() - 1 };
        (row.shown() != last).then_some((screen, side))
    }
}

/// The edge of the screen at `area` that `at` is at, if any.
fn side_of(area: Rectangle<i32, Logical>, at: Point<f64, Logical>) -> Option<Side> {
    let left = at.x - f64::from(area.loc.x);
    let right = f64::from(area.loc.x + area.size.w) - at.x;
    if left < REACH {
        Some(Side::Left)
    } else if right <= REACH {
        Some(Side::Right)
    } else {
        None
    }
}

/// A drag at an edge, as long as it is held there.
#[derive(Debug)]
struct Held {
    /// The screen's name.
    screen: String,
    side: Side,
    since_ns: u64,
}

/// The ring of a drag that is held at an edge.
#[derive(Debug, Default)]
pub struct DragEdge {
    held: Option<Held>,
    /// Where on the desktop the ring's picture lies, and the picture.
    at: Point<i32, Logical>,
    picture: Picture,
}

impl DragEdge {
    /// Whether a drag is held at an edge, as last told.
    pub fn is_held(&self) -> bool {
        self.held.is_some()
    }

    /// The drag is at the edge `at` of a screen at `now_ns`, or at none.
    /// Returns whether it was held there long enough for the desktop beyond
    /// to come, and counts anew from then on.
    pub fn held(&mut self, at: Option<(String, Side)>, now_ns: u64) -> bool {
        let Some((screen, side)) = at else {
            self.held = None;
            return false;
        };
        match &mut self.held {
            Some(held) if held.screen == screen && held.side == side => {
                let over = now_ns.saturating_sub(held.since_ns) >= HOLDS_NS;
                if over {
                    held.since_ns = now_ns;
                }
                over
            }
            held => {
                *held = Some(Held { screen, side, since_ns: now_ns });
                false
            }
        }
    }

    /// Draws the ring as it is at `now_ns`, with the pointer's tip at `tip`
    /// on the screen at `area`, whose zoom is `zoom`: whole from the start
    /// if motion is reduced (`still`).
    pub fn draw(
        &mut self,
        now_ns: u64,
        (tip, area): (Point<f64, Logical>, Rectangle<i32, Logical>),
        zoom: Zoom,
        (theme, still): (&Theme, bool),
    ) {
        let Some(held) = &self.held else { return };
        let share = if still { 1.0 } else { share(now_ns.saturating_sub(held.since_ns)) };
        let side = held.side;
        self.at = middle(area, side, tip.y);
        let reach = zoom.pixels(RADIUS + 2);
        let rect = Rect::new(-reach, -reach, 2 * reach, 2 * reach);
        self.picture.draw(zoom, rect, |canvas| ring(canvas, zoom, theme, (side, share)));
    }

    /// The ring's picture, and where it lies on the desktop, while a drag
    /// is held at an edge.
    pub fn over(&self) -> Option<Over<'_>> {
        self.is_held().then_some(Over { at: self.at, picture: &self.picture })
    }
}

/// How much of the time was waited `elapsed` nanoseconds after it began.
#[expect(clippy::cast_precision_loss, reason = "nanoseconds of less than a second")]
fn share(elapsed: u64) -> f32 {
    (elapsed as f32 / HOLDS_NS as f32).min(1.0)
}

/// The middle of the ring for a pointer at the height `y`: over the
/// pointer, away from the edge on `side` of `area`, and whole on the screen.
#[expect(clippy::cast_possible_truncation, reason = "a place on the desktop, which fits")]
fn middle(area: Rectangle<i32, Logical>, side: Side, y: f64) -> Point<i32, Logical> {
    let x = match side {
        Side::Left => area.loc.x + AWAY,
        Side::Right => area.loc.x + area.size.w - AWAY,
    };
    let (top, bottom) = (area.loc.y + AWAY, area.loc.y + area.size.h - AWAY);
    Point::from((x, (y.floor() as i32 - AWAY).min(bottom).max(top)))
}

/// Draws the ring about the corner of `canvas`, `share` of it filled from
/// the top on, and in it the arrow to `side`.
fn ring(canvas: &mut Canvas<'_>, zoom: Zoom, theme: &Theme, (side, share): (Side, f32)) {
    let panel = &theme.panel;
    let radius = zoom.pixels(RADIUS);
    let ground = Rect::new(-radius, -radius, 2 * radius, 2 * radius);
    canvas.round_each(ground, radius, |_, _| panel.fill.at(0, 1));
    let line = pixels(zoom, LINE);
    canvas.stroke(&arc(radius, (share, 1.0)), line, panel.rule);
    canvas.stroke(&arc(radius, (0.0, share)), line, theme.reading_mark_color);
    let reach = pixels(zoom, ARROW);
    let to = if side == Side::Left { -reach } else { reach };
    let arrow = [-reach, reach].map(|high| Line { from: (-to / 2.0, high), to: (to / 2.0, 0.0) });
    canvas.stroke(&arrow, pixels(zoom, STEM), panel.words);
}

/// The part `from` to `to` of the circle of `radius` pixels about the
/// corner, clockwise from the top.
fn arc(radius: i32, (from, to): (f32, f32)) -> Vec<Line> {
    let radius = f32::from(i16::try_from(radius).unwrap_or(i16::MAX));
    let point = |step: u8| {
        let part = from + (to - from) * f32::from(step) / f32::from(STROKES);
        let (sin, cos) = (part * core::f32::consts::TAU).sin_cos();
        (radius * sin, -radius * cos)
    };
    if from >= to {
        return Vec::new();
    }
    (0..STROKES).map(|step| Line { from: point(step), to: point(step + 1) }).collect()
}

/// `points` in the pixels of a screen at `zoom`.
#[expect(clippy::cast_possible_truncation, reason = "a zoom is a small number")]
fn pixels(zoom: Zoom, points: f32) -> f32 {
    points * zoom.number() as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    const LATER: u64 = 1_000_000_000;

    fn screen() -> Rectangle<i32, Logical> {
        Rectangle::new((100, 50).into(), (800, 600).into())
    }

    #[test]
    fn an_edge_is_two_points_wide_and_on_the_side_it_is_on() {
        let at = |x: f64| side_of(screen(), (x, 300.0).into());
        assert_eq!((at(100.0), at(101.9)), (Some(Side::Left), Some(Side::Left)));
        assert_eq!((at(102.0), at(500.0), at(897.0)), (None, None, None));
        assert_eq!((at(898.0), at(899.9)), (Some(Side::Right), Some(Side::Right)));
    }

    #[test]
    fn the_desktop_comes_after_the_time_and_the_next_after_as_long_again() {
        let mut edge = DragEdge::default();
        let left = || Some(("one".to_owned(), Side::Left));
        assert!(!edge.held(left(), LATER) && edge.is_held());
        assert!(!edge.held(left(), LATER + HOLDS_NS - 1));
        assert!(edge.held(left(), LATER + HOLDS_NS));
        assert!(!edge.held(left(), LATER + 2 * HOLDS_NS - 1));
        assert!(edge.held(left(), LATER + 2 * HOLDS_NS));
    }

    #[test]
    fn leaving_the_edge_or_coming_to_another_counts_anew() {
        let mut edge = DragEdge::default();
        let at = |screen: &str, side| Some((screen.to_owned(), side));
        edge.held(at("one", Side::Left), LATER);
        assert!(!edge.held(None, LATER + 1) && !edge.is_held());
        assert!(edge.over().is_none());
        assert!(!edge.held(at("one", Side::Left), LATER + HOLDS_NS));
        assert!(!edge.held(at("two", Side::Left), LATER + 2 * HOLDS_NS));
        assert!(!edge.held(at("two", Side::Right), LATER + 3 * HOLDS_NS));
        assert!(edge.held(at("two", Side::Right), LATER + 4 * HOLDS_NS));
    }

    #[test]
    fn the_ring_is_beside_the_pointer_and_whole_on_the_screen() {
        assert_eq!(middle(screen(), Side::Left, 300.4), (130, 270).into());
        assert_eq!(middle(screen(), Side::Right, 300.4), (870, 270).into());
        assert_eq!(middle(screen(), Side::Left, 51.0), (130, 80).into());
        assert_eq!(middle(screen(), Side::Left, 649.0), (130, 619).into());
    }

    #[test]
    fn the_ring_fills_from_the_top_clockwise() {
        assert!(arc(10, (0.0, 0.0)).is_empty());
        let quarter = arc(10, (0.0, 0.25));
        let (first, last) = (quarter[0].from, quarter[quarter.len() - 1].to);
        let near = |a: (f32, f32), b: (f32, f32)| (a.0 - b.0).hypot(a.1 - b.1) < 0.01;
        assert!(near(first, (0.0, -10.0)) && near(last, (10.0, 0.0)), "{first:?} {last:?}");
    }

    #[test]
    fn the_ring_is_whole_from_the_start_where_nothing_moves() {
        let theme = Theme::basic();
        let drawn = |still: bool, elapsed: u64| {
            let mut edge = DragEdge::default();
            edge.held(Some(("one".to_owned(), Side::Left)), LATER);
            let at = ((100.0, 300.0).into(), screen());
            edge.draw(LATER + elapsed, at, Zoom::ONE, (&theme, still));
            let over = edge.over().expect("a ring");
            over.picture.pixels()
        };
        assert_eq!(drawn(true, 0), drawn(true, HOLDS_NS / 2));
        assert_eq!(drawn(true, 0), drawn(false, HOLDS_NS));
        assert_ne!(drawn(false, 0), drawn(false, HOLDS_NS / 2));
    }
}
