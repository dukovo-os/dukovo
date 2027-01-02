// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The part of a chart's x that shows: how the wheel, a drag, the strip
//! under the plot and the keys move and size it.
//!
//! The part always goes from one item's x to another's, so that the app is
//! given its own values. Where a pan seems to stick, look at `drift`: what
//! the wheel went that is not yet as far as the next item.

use dukui_render::geometry::{Point, Rect, Size};

use super::plan::Plan;
use super::widget::ChartWidget;
use crate::widget::{EventCx, Handled, ScrollDelta};

/// How near an end of the frame in the strip the pointer takes hold of it.
const END_REACH: f64 = 8.0;

/// The room over and under the marks in the strip.
const STRIP_ROOM: f64 = 3.0;

/// How much a logical pixel of the wheel sizes the part, as a power of e: a
/// notch is about a fifth.
const WHEEL: f64 = 0.004;

/// How much `+` leaves of the part.
const KEY_ZOOM: f64 = 0.8;

/// What a drag took hold of.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Grip {
    /// The plot itself, which goes with the pointer.
    Plot,
    /// The frame in the strip, or one of its ends.
    Frame,
    Start,
    End,
}

/// A drag that moves the part or sizes it.
#[derive(Clone, Copy, Debug)]
pub(super) struct Hold {
    grip: Grip,
    /// Where it began, and what showed then.
    at: Point,
    part: (f64, f64),
}

impl ChartWidget {
    /// The part along that shows, where the app says how it changes.
    pub(super) fn part(&self) -> Option<(f64, f64)> {
        self.kind.show.as_ref()?;
        let way = &self.model.along;
        let held = self.kind.visible.as_ref();
        let held = held.and_then(|(from, to)| Some((from.along(way)?, to.along(way)?)));
        held.filter(|(from, to)| from < to).or_else(|| self.model.ends())
    }

    /// Has the app show the part from the item at `from` to that at `to`.
    fn show_part(&mut self, cx: &mut EventCx<'_>, from: f64, to: f64) {
        if from >= to || self.part() == Some((from, to)) {
            return;
        }
        let items = self.item_at(from).zip(self.item_at(to));
        if let Some(act) = self.kind.show.as_ref().zip(items).and_then(|(show, items)| show(items))
        {
            cx.send_edit(act);
        }
    }

    /// The item at `along`, or the next one after it, or before it.
    fn item_from(&self, along: f64, forward: bool) -> Option<f64> {
        let near = self.model.nearest(along)?;
        if near == along { Some(near) } else { self.model.next(along, forward) }
    }

    /// Leaves `factor` of the part about the place `about`: a part of it
    /// for less than 1, and more than it for more.
    fn zoom(&mut self, cx: &mut EventCx<'_>, about: f64, factor: f64) {
        let (Some((low, high)), Some((first, last))) = (self.part(), self.model.ends()) else {
            return;
        };
        let about = about.clamp(low, high);
        let (from, to) = (about - (about - low) * factor, about + (high - about) * factor);
        let closer = factor < 1.0;
        let from = self.item_from(from, closer).unwrap_or(first);
        let to = self.item_from(to, !closer).unwrap_or(last);
        self.show_part(cx, from, to);
    }

    /// Moves `part` by `by` along, as far as the data goes, and returns how
    /// far its start went.
    fn pan(&mut self, cx: &mut EventCx<'_>, part: (f64, f64), by: f64) -> f64 {
        let Some((first, last)) = self.model.ends() else { return 0.0 };
        let by = by.min(last - part.1).max(first - part.0);
        let ends = self.model.nearest(part.0 + by).zip(self.model.nearest(part.1 + by));
        let Some((from, to)) = ends else { return 0.0 };
        self.show_part(cx, from, to);
        from - part.0
    }

    /// Moves the part so that `along` shows, when it does not.
    pub(super) fn keep_shown(&mut self, cx: &mut EventCx<'_>, along: f64) {
        let Some(part) = self.part() else { return };
        if along < part.0 {
            self.pan(cx, part, along - part.0);
        } else if along > part.1 {
            self.pan(cx, part, along - part.1);
        }
    }

    /// The wheel with Ctrl sizes the part about the pointer, and sideways it
    /// moves it; up and down it is for what the chart lies in.
    pub(super) fn scroll(&mut self, cx: &mut EventCx<'_>, scroll: &ScrollDelta) -> Handled {
        let (Some(part), Some(plan)) = (self.part(), &self.plan) else { return Handled::No };
        let delta = scroll.delta();
        if scroll.modifiers().control {
            let about = plan.along_at(scroll.position());
            self.zoom(cx, about, (delta.y * WHEEL).exp());
            return Handled::Yes;
        }
        if plan.flat || delta.x.abs() <= delta.y.abs() {
            return Handled::No;
        }
        self.drift += delta.x / plan.plot.width().max(1.0) * plan.along.width();
        let went = self.pan(cx, part, self.drift);
        self.drift = if went == 0.0 { self.drift } else { self.drift - went };
        // What is left past the first or the last item is no way back.
        let most = wide(part) / 2.0;
        self.drift = self.drift.clamp(-most, most);
        Handled::Yes
    }

    /// Takes hold of what a press at `point` moves. Returns whether there is
    /// anything.
    pub(super) fn take_hold(&mut self, point: Point) -> bool {
        let (Some(part), Some(plan)) = (self.part(), &self.plan) else { return false };
        let grip = match (plan.strip, plan.frame()) {
            (Some(strip), Some(frame)) if strip.contains(point) => {
                let from_start = (point.x - frame.left()).abs();
                let from_end = (point.x - frame.right()).abs();
                if from_start.min(from_end) > END_REACH {
                    Grip::Frame
                } else if from_start < from_end {
                    Grip::Start
                } else {
                    Grip::End
                }
            }
            _ if plan.plot.contains(point) && self.kind.select_range.is_none() => Grip::Plot,
            _ => return false,
        };
        self.hold = Some(Hold { grip, at: point, part });
        true
    }

    /// Whether `point` is in the strip under the plot.
    pub(super) fn is_in_strip(&self, point: Point) -> bool {
        self.plan.as_ref().and_then(|plan| plan.strip).is_some_and(|strip| strip.contains(point))
    }

    /// Goes on with a drag to `point`.
    pub(super) fn go_on(&mut self, cx: &mut EventCx<'_>, hold: Hold, point: Point) {
        let Some(plan) = &self.plan else { return };
        let went = point - hold.at;
        let (from, to) = hold.part;
        let in_strip = went.x * plan.whole.width() / plan.plot.width().max(1.0);
        match hold.grip {
            Grip::Plot => {
                let (went, length) = if plan.flat {
                    (went.y, plan.plot.height())
                } else {
                    (went.x, plan.plot.width())
                };
                let by = -went / length.max(1.0) * wide(hold.part);
                self.pan(cx, hold.part, by);
            }
            Grip::Frame => {
                self.pan(cx, hold.part, in_strip);
            }
            Grip::Start => {
                let most = self.model.next(to, false).unwrap_or(from);
                let from = self.model.nearest(from + in_strip).unwrap_or(from);
                self.show_part(cx, from.min(most), to);
            }
            Grip::End => {
                let least = self.model.next(from, true).unwrap_or(to);
                let to = self.model.nearest(to + in_strip).unwrap_or(to);
                self.show_part(cx, from, to.max(least));
            }
        }
    }

    /// `+` and `-` size the part about what the keys are on, or its middle.
    /// Returns whether `typed` is one of them and there is a part.
    pub(super) fn zoom_by_key(&mut self, cx: &mut EventCx<'_>, typed: &str) -> bool {
        let Some((low, high)) = self.part() else { return false };
        let factor = match typed {
            "+" | "=" => KEY_ZOOM,
            "-" | "\u{2212}" => 1.0 / KEY_ZOOM,
            _ => return false,
        };
        let on = self.chosen_along().filter(|along| (low..=high).contains(along));
        self.zoom(cx, on.unwrap_or(f64::midpoint(low, high)), factor);
        true
    }
}

fn wide((from, to): (f64, f64)) -> f64 {
    to - from
}

impl Plan {
    /// The frame about what shows, in the strip.
    pub(super) fn frame(&self) -> Option<Rect> {
        let strip = self.strip?;
        let place =
            |along: f64| strip.left() + self.whole.fraction(along).clamp(0.0, 1.0) * strip.width();
        let (from, to) = (place(self.along.low), place(self.along.high));
        Some(Rect::new(Point::new(from, strip.top()), Size::new(to - from, strip.height())))
    }

    /// The strip as a plan of its own, of the whole data.
    pub(super) fn of_strip(&self) -> Option<Plan> {
        let strip = self.strip?;
        let at = Point::new(strip.left(), strip.top() + STRIP_ROOM);
        let size = Size::new(strip.width(), (strip.height() - 2.0 * STRIP_ROOM).max(1.0));
        let (along, up, up_end) = (self.whole, self.whole_up, self.whole_up_end);
        let blank = Plan::blank(Rect::new(at, size), self.flat, true, self.mirrored);
        Some(Plan { along, whole: along, up, up_end, ..blank })
    }
}
