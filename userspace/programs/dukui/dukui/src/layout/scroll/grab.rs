// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a press on a scroll's bars does: on the thumb it takes it along
//! with the pointer, and on the bare track it goes a page toward the press,
//! as on a list's bar (`collection/marks/bar.rs`). The slim thumb that a
//! touchpad leaves over the content takes no press.

use super::{Bar, ScrollWidget};
use crate::layout::{Point, Rect};
use crate::widget::{EventCx, Handled, PointerButton, PointerEvent, PointerPhase};
use crate::window_tree::env::Direction;

/// The thumb that a press holds.
#[derive(Clone, Copy)]
pub(super) struct Grab {
    /// Whether it is that of the bar down the end edge.
    down: bool,
    /// How far along the thumb the pointer has it.
    inside: f64,
}

/// How far along `bar`, whose track is `track`, the point `at` is, from the
/// end where the thumb is while nothing is scrolled.
fn along(bar: &Bar, track: Rect, at: Point, direction: Direction) -> f64 {
    match direction {
        _ if bar.down => at.y - track.top(),
        Direction::LeftToRight => at.x - track.left(),
        Direction::RightToLeft => track.right() - at.x,
    }
}

impl ScrollWidget {
    /// What the primary button does on the bars, if the event is for one.
    pub(super) fn bar_pointer(
        &mut self,
        cx: &mut EventCx<'_>,
        pointer: &PointerEvent,
    ) -> Option<Handled> {
        match pointer.phase() {
            PointerPhase::Move => self.grab.map(|grab| self.drag_thumb(cx, grab, pointer)),
            PointerPhase::Up | PointerPhase::Cancel => self.grab.take().map(|_| Handled::Yes),
            PointerPhase::Down if pointer.button() == Some(PointerButton::Primary) => {
                self.press_bar(cx, pointer.position())
            }
            _ => None,
        }
    }

    /// The bar that runs `down` or across and its track, while it shows.
    fn track_of(&self, cx: &EventCx<'_>, down: bool) -> Option<(Bar, Rect)> {
        let bounds = Rect::new(Point::default(), cx.size());
        let bar = Some(self.bar(bounds, down)).filter(|bar| bar.limit > 0.0 && !bar.touchpad)?;
        if self.is_shelf {
            return None;
        }
        Some((bar, bar.track(bounds, cx.direction())))
    }

    fn press_bar(&mut self, cx: &mut EventCx<'_>, at: Point) -> Option<Handled> {
        let bars = [true, false].into_iter().filter_map(|down| self.track_of(cx, down));
        let (bar, track) = bars.into_iter().find(|(_, track)| track.contains(at))?;
        let at = along(&bar, track, at, cx.direction());
        let (length, start) = bar.thumb();
        if (start..start + length).contains(&at) {
            self.grab = Some(Grab { down: bar.down, inside: at - start });
        } else {
            let page = if at < start { -bar.length } else { bar.length };
            self.go_along(cx, bar.down, bar.offset + page);
        }
        Some(Handled::Yes)
    }

    /// Moves the thumb that `grab` holds to the pointer, and the content
    /// with it.
    fn drag_thumb(&mut self, cx: &mut EventCx<'_>, grab: Grab, pointer: &PointerEvent) -> Handled {
        // The bar may have gone since, as its content got short.
        let Some((bar, track)) = self.track_of(cx, grab.down) else { return Handled::Yes };
        let travel = bar.length - bar.thumb().0;
        if travel > 0.0 {
            let start = along(&bar, track, pointer.position(), cx.direction()) - grab.inside;
            self.go_along(cx, grab.down, start / travel * bar.limit);
        }
        Handled::Yes
    }

    /// Scrolls down or across to `offset`, ending what moved the content.
    fn go_along(&mut self, cx: &mut EventCx<'_>, down: bool, offset: f64) {
        self.returning = None;
        if down {
            self.coasting.rested();
            self.offset.y = offset.clamp(0.0, self.limit.y);
        } else {
            self.glide = None;
            self.offset.x = offset.clamp(0.0, self.limit.x);
        }
        cx.relayout();
    }
}
