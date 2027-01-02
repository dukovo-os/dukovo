// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A line of a menu that is a slider (`slider_item`): its track at the end
//! of the item, before the value, and what sets the value there.
//!
//! Left and Right change the value by a step while the item is lit, along the
//! way the text runs. Up and Down are the menu's, which leaves the line. The
//! menu stays open, so the person sees what the value does. When the track
//! shows a value that the app does not hold, look at [`Slide::sent`].

use std::sync::Arc;

use dukui_platform::{Key, Named};
use dukui_render::geometry::{Point, Rect, Size};
use dukui_text::{Laid, TextStyle};

use super::spec::{Check, Spec, Track};
use crate::access::{self, Action, Role};
use crate::controls::look::from_start;
use crate::controls::slider::{THUMB, paint_thumb, paint_track};
use crate::render::Painter;
use crate::widget::{Event, EventCx, KeyPhase, LayoutCx, PaintCx, PointerButton, PointerPhase};
use crate::window_tree::env::Direction;

/// How long the track is.
const LONG: f64 = 110.0;
/// The room between the label and the track, and between it and the value.
const BEFORE: f64 = 24.0;
const AFTER: f64 = 8.0;
/// The room after the value, as after an item's shortcut.
const END: f64 = 8.0;

/// What the item holds of its slider.
#[derive(Default)]
pub(super) struct Slide {
    /// The place sent last, until a view shows what the app made of it: the
    /// next key steps from here.
    sent: Option<f64>,
    /// Whether the pointer drags the thumb.
    held: bool,
    /// How wide the widest of the values is.
    value: f64,
}

impl Slide {
    /// Forgets what was sent, as a new view says what the app holds.
    pub(super) fn answered(&mut self) {
        self.sent = None;
    }

    fn place(&self, track: &Track) -> f64 {
        self.sent.unwrap_or(track.place)
    }

    /// Where the track begins, from the start edge of an item `width` wide.
    fn start(&self, width: f64) -> f64 {
        width - END - self.value - AFTER - LONG
    }

    /// Sends the command for `place`, if it is another than the one held.
    fn move_to(&mut self, cx: &mut EventCx<'_>, track: &Track, place: f64) {
        let place = place.clamp(track.scale.low, track.scale.high);
        if place != self.place(track) {
            self.sent = Some(place);
            cx.send((track.make)(place));
            cx.repaint();
            cx.accessibility_changed();
        }
    }
}

/// The track of `spec`, where it is a slider.
pub(super) fn track(spec: &Spec) -> Option<&Track> {
    match spec {
        Spec::Command { check: Check::Slider(track), .. } => Some(track),
        _ => None,
    }
}

/// Adds the room of the track and the value to `width`, and gives the value's
/// words laid out. The room for the value is that of the longest it can be, so
/// the menu keeps its width while the value changes.
pub(super) fn layout(
    cx: &mut LayoutCx<'_>,
    track: &Track,
    slide: &mut Slide,
    width: &mut f64,
) -> Arc<Laid> {
    let line = |place| {
        let words = cx.env().text(&(track.words)(place));
        cx.line(&words, &TextStyle::caption(), None)
    };
    let shown = line(slide.place(track));
    let ends = [track.scale.low, track.scale.high].map(|place| line(place).size().width);
    slide.value = ends.into_iter().fold(shown.size().width, f64::max).ceil();
    *width += BEFORE + LONG + AFTER + slide.value;
    shown
}

pub(super) fn paint(cx: &PaintCx<'_>, painter: &mut Painter<'_>, track: &Track, slide: &Slide) {
    let bounds = cx.bounds();
    let left = from_start(bounds, cx.direction(), slide.start(bounds.width()), LONG);
    let area = Rect::new(Point::new(left, bounds.top()), Size::new(LONG, bounds.height()));
    let along = THUMB / 2.0 + track.scale.fraction(slide.place(track)) * (LONG - THUMB);
    paint_track(cx, painter, area, 0.0, along);
    paint_thumb(cx, painter, area, along, slide.held, false);
}

/// Answers a key, the pointer on the track or the screen reader. False for
/// what is the menu's.
pub(super) fn event(
    cx: &mut EventCx<'_>,
    event: &Event,
    track: &Track,
    slide: &mut Slide,
    lit: bool,
) -> bool {
    let place = slide.place(track);
    match event {
        Event::Key(key) => {
            let held = key.modifiers();
            if !lit || held.control || held.alt || held.logo {
                return false;
            }
            let forward = match cx.direction() {
                Direction::LeftToRight => Named::Right,
                Direction::RightToLeft => Named::Left,
            };
            match key.key() {
                Key::Named(side @ (Named::Left | Named::Right)) => {
                    if key.phase() != KeyPhase::Up {
                        let by = if *side == forward { 1.0 } else { -1.0 };
                        slide.move_to(cx, track, track.scale.moved(place, by, false));
                    }
                    true
                }
                // The item sends nothing by a press, and the menu stays.
                Key::Named(Named::Enter | Named::Space) => true,
                _ => false,
            }
        }
        Event::Pointer(pointer) => {
            if pointer.button().is_some_and(|button| button != PointerButton::Primary) {
                return false;
            }
            let width = cx.size().width;
            let x = pointer.position().x;
            let from = match cx.direction() {
                Direction::LeftToRight => x,
                Direction::RightToLeft => width - x,
            };
            let along = from - slide.start(width);
            match pointer.phase() {
                PointerPhase::Down if (0.0..=LONG).contains(&along) => slide.held = true,
                PointerPhase::Move if slide.held => {}
                PointerPhase::Up | PointerPhase::Cancel if slide.held => {
                    slide.held = false;
                    cx.repaint();
                    return true;
                }
                _ => return false,
            }
            let fraction = ((along - THUMB / 2.0) / (LONG - THUMB)).clamp(0.0, 1.0);
            let wanted = track.scale.low + fraction * (track.scale.high - track.scale.low);
            slide.move_to(cx, track, wanted);
            true
        }
        Event::Action(action) => {
            let wanted = match action {
                Action::Increment => track.scale.moved(place, 1.0, false),
                Action::Decrement => track.scale.moved(place, -1.0, false),
                Action::SetValue(wanted) => *wanted,
                _ => return false,
            };
            slide.move_to(cx, track, wanted);
            true
        }
        _ => false,
    }
}

/// Makes the item a slider for the screen reader.
pub(super) fn accessibility(
    node: &mut access::Node,
    track: &Track,
    slide: &Slide,
    available: bool,
) {
    let place = slide.place(track);
    node.set_role(Role::Slider);
    node.set_value(place, track.scale.low..=track.scale.high);
    node.set_value_text((track.words)(place));
    if available {
        node.add_action(Action::Increment);
        node.add_action(Action::Decrement);
        node.add_action(Action::SetValue(place));
    }
}
