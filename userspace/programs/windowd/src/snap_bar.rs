// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The snap bar: while a window is dragged by its title bar near the top
//! of a screen, the layouts come down there, and a window let go over a
//! zone of one snaps to it (ADR 0727).
//!
//! The pointer has to stay within [`STRIP`] points of the top of the
//! screen's work area for [`WAIT_NS`]. The bar goes when the pointer
//! leaves both the strip and the bar. It slides down unless the desktop
//! is still (windowd.json(5), `look.motion`), and the setting
//! `windows.snap_bar` turns it off.

use smithay::utils::{Logical, Point};

use crate::picker::Picker;
use crate::scene::Over;
use crate::windows::Windows;
use crate::windows::layouts::Layout;
use crate::windows::zones::Zone;

/// How far down from the top of a work area, in points, the strip
/// reaches.
const STRIP: i32 = 48;

/// How long the pointer stays in the strip before the bar comes.
const WAIT_NS: u64 = 150_000_000;

/// How long the bar takes to slide down.
const SLIDE_NS: u64 = 100_000_000;

/// How long between two steps of the slide: a refresh at 60 a second.
const STEP_NS: u64 = 16_000_000;

/// The slide of a bar that is on its way down.
#[derive(Debug, Clone, Copy)]
struct Slide {
    /// Where the bar rests once it is down.
    rest: Point<i32, Logical>,
    since_ns: u64,
    stepped_ns: u64,
}

/// Where the bar is of its coming and going.
#[derive(Debug, Default)]
enum State {
    /// The pointer is not in a strip.
    #[default]
    Away,
    /// It is in the strip of the screen named `screen`, since
    /// `since_ns` once that is told.
    Waiting { screen: String, since_ns: Option<u64> },
    /// The bar shows on that screen.
    Down { screen: String, picker: Box<Picker>, slide: Option<Slide> },
}

/// The snap bar of one drag.
#[derive(Debug, Default)]
pub struct SnapBar {
    state: State,
    /// Where the pointer is.
    at: Point<f64, Logical>,
}

/// The screen the pointer at `at` is on, and whether it is in the strip
/// there.
fn strip(windows: &Windows, at: Point<f64, Logical>) -> Option<(String, bool)> {
    let screen = windows.screen_name_at(at)?;
    let (work, _) = windows.on_at(at);
    Some((screen, at.y < f64::from(work.loc.y + STRIP)))
}

impl SnapBar {
    /// Where the pointer was last.
    pub fn pointer(&self) -> Point<f64, Logical> {
        self.at
    }

    /// The pointer of the drag is at `at`.
    pub fn follow(&mut self, windows: &Windows, at: Point<f64, Logical>) {
        self.at = at;
        let Some((under, in_strip)) = strip(windows, at) else { return };
        match &mut self.state {
            State::Down { screen, picker, slide } => {
                let rest = slide.map_or(picker.area().loc, |slide| slide.rest);
                let mut area = picker.area();
                area.loc = rest;
                if *screen == under && (in_strip || area.to_f64().contains(at)) {
                    picker.point(windows.dress(), at);
                } else {
                    self.state = State::Away;
                }
            }
            State::Waiting { screen, .. } if in_strip && *screen == under => {}
            _ if in_strip => self.state = State::Waiting { screen: under, since_ns: None },
            _ => self.state = State::Away,
        }
    }

    /// The pointer came to where it is at `time_ns`: a wait that began
    /// with that motion counts from then.
    pub fn stamp(&mut self, time_ns: u64) {
        if let State::Waiting { since_ns, .. } = &mut self.state {
            since_ns.get_or_insert(time_ns);
        }
    }

    /// When the bar next has something to do, on the monotonic clock.
    pub fn due(&self) -> Option<u64> {
        match &self.state {
            State::Waiting { since_ns: Some(since), .. } => Some(since.saturating_add(WAIT_NS)),
            State::Down { slide: Some(slide), .. } => {
                Some(slide.stepped_ns.saturating_add(STEP_NS))
            }
            _ => None,
        }
    }

    /// It is `now_ns`: the bar comes down if the wait is over, and takes
    /// a step of its slide. Returns whether it shows another thing.
    pub fn tick(&mut self, windows: &Windows, now_ns: u64) -> bool {
        if self.due().is_none_or(|due| due > now_ns) {
            return false;
        }
        match &mut self.state {
            State::Waiting { screen, .. } => {
                let screen = core::mem::take(screen);
                let mut picker = Picker::row(windows.dress(), windows.on_at(self.at));
                picker.point(windows.dress(), self.at);
                let rest = picker.area().loc;
                let slide = (!windows.still).then(|| {
                    picker.move_to(rest - Point::from((0, picker.area().size.h)));
                    Slide { rest, since_ns: now_ns, stepped_ns: now_ns }
                });
                self.state = State::Down { screen, picker: Box::new(picker), slide };
            }
            State::Down { picker, slide, .. } => {
                let Some(going) = slide else { return false };
                let passed = now_ns.saturating_sub(going.since_ns).min(SLIDE_NS);
                // The height still to go, of the whole height, by the
                // share of the time that is left.
                let left =
                    i64::from(picker.area().size.h) * (SLIDE_NS - passed) as i64 / SLIDE_NS as i64;
                picker.move_to(going.rest - Point::from((0, left as i32)));
                going.stepped_ns = now_ns;
                if passed == SLIDE_NS {
                    *slide = None;
                }
            }
            State::Away => return false,
        }
        true
    }

    /// The screen, the layout and its zone the pointer at `at` is on.
    pub fn zone_at(&self, at: Point<f64, Logical>) -> Option<(&str, Layout, Zone)> {
        let State::Down { screen, picker, .. } = &self.state else { return None };
        let (layout, zone) = picker.zone_at(at)?;
        Some((screen, layout, zone))
    }

    /// The bar's picture, while it shows.
    pub fn over(&self) -> Option<Over<'_>> {
        match &self.state {
            State::Down { picker, .. } => Some(picker.over()),
            _ => None,
        }
    }

    /// The name of the screen the bar shows on, and on no other: on its way
    /// down it reaches past the top of that one, where another may lie.
    pub fn screen(&self) -> Option<&str> {
        match &self.state {
            State::Down { screen, .. } => Some(screen),
            _ => None,
        }
    }
}
