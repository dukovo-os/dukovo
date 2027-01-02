// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `meter(value, range)`: a value in a known range that is not progress,
//! such as storage used, a battery or a password's strength (section 12).
//!
//! `.low(v)`, `.high(v)` and `.optimum(v)` color the fill as HTML's
//! `<meter>` does: the range is cut at `low` and `high` into three
//! regions, and the fill is the good color where the value is in the
//! region the optimum is in, the caution color in a region next to it, and
//! the bad color two regions away. With no thresholds the fill is the
//! accent, or the color `.fill_color(..)` gives it, as each power of a game
//! has one. A meter never moves toward done, so it draws no shine and runs
//! no loop; the screen reader reads it as a value with its range, and says
//! "low" or "high" after it when the value is outside the middle region
//! ("Storage, 81 percent, high").
//!
//! `.runs_out(duration)` has the bar run from its value down to the range's
//! start, for a power that lasts a while, and `.held(paused)` stops it
//! where it is (`run`). The screen reader has the seconds left, and is told
//! nothing as it runs. Such a bar has no tooltip, as what its color means
//! changes with no new view.
//!
//! `.slim()` leaves the frame and half the height out, for the rows of a list
//! that each have one: frames there make a fence of what is to be compared.
//!
//! The color is never the only sign: the node says the region, a meter
//! with thresholds says what its color means in its node's description and
//! in the tooltip that shows when the pointer rests on it (`host::tips`),
//! and a tick marks each threshold on the track. When a meter reads
//! wrongly, compare `Region`'s tests with the thresholds the view gave.

mod run;

use std::any::Any;
use std::cmp::Ordering;
use std::ops::RangeInclusive;
use std::rc::Rc;
use std::time::Duration;

use dukui_render::geometry::{Point, Rect, RoundedRect, Size};
use dukui_tokens::Token;

use self::run::Run;
use super::look::{data_color, from_start};
use super::progress::paint_track;
use crate::Text;
use crate::access::{self, Role};
use crate::element::{Element, ElementKind, IntoElement, Kind, MadeAt};
use crate::format;
use crate::log;
use crate::render::Painter;
use crate::style::DataColor;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, PaintCx, UpdateCx,
};
use crate::window_tree::env::Direction;

/// How wide a meter is when its parent does not say: the width of a bar.
const WIDTH: f64 = 150.0;

/// How high a slim meter is, and the radius of its corners.
const SLIM: f64 = 8.0;
const SLIM_CORNER: f64 = 2.0;

/// The longest a bar runs out over, a day: what lasts longer is not watched.
const LONGEST: Duration = Duration::from_hours(24);

/// A third of the range the thresholds cut: where a value is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Region {
    /// Below `low`.
    Low,
    /// From `low` to `high`.
    Middle,
    /// Above `high`.
    High,
}

/// How good a value is, as the optimum judges it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Level {
    /// In the optimum's region.
    Good,
    /// In a region next to it.
    Fair,
    /// Two regions away.
    Poor,
}

/// A meter, as `meter(value, range)` makes it.
#[derive(Clone, Debug, PartialEq)]
pub struct Meter {
    value: f64,
    from: f64,
    to: f64,
    low: Option<f64>,
    high: Option<f64>,
    optimum: Option<f64>,
    runs_out: Option<Duration>,
    held: bool,
    color: Option<DataColor>,
    slim: bool,
    /// Where the app's code made it.
    made: MadeAt,
}

/// Shows how much of a range is taken up, such as a disk's use. A value outside the range is held
/// inside it, and one that is not a number is the start.
///
/// # Panics
///
/// In a debug build, when the range ends before it starts or is not finite.
#[must_use]
#[track_caller]
pub fn meter(value: f64, range: RangeInclusive<f64>) -> Meter {
    let (from, to) = (*range.start(), *range.end());
    let (from, to) = if from.is_finite() && to.is_finite() && from <= to {
        (from, to)
    } else {
        log::bug(format_args!("a meter spans {from} to {to}, which is no range"));
        (0.0, 1.0)
    };
    let value = if value.is_nan() { from } else { value.clamp(from, to) };
    let made = MadeAt::here();
    let (low, high, optimum, runs_out, held) = (None, None, None, None, false);
    let (color, slim) = (None, false);
    Meter { value, from, to, low, high, optimum, runs_out, held, color, slim, made }
}

impl Meter {
    /// The value below which the meter is in its low region.
    #[must_use]
    pub fn low(mut self, low: f64) -> Meter {
        self.low = Some(self.inside(low));
        self
    }

    /// The value above which the meter is in its high region.
    #[must_use]
    pub fn high(mut self, high: f64) -> Meter {
        self.high = Some(self.inside(high));
        self
    }

    /// The value that is best: in the low region for a disk's use, in the
    /// high one for a battery's charge. Without it the middle region is
    /// the best.
    #[must_use]
    pub fn optimum(mut self, optimum: f64) -> Meter {
        self.optimum = Some(self.inside(optimum));
        self
    }

    /// The bar runs from its value down to the range's start over
    /// `duration`, at most a day, with no command and no new view, and
    /// sends nothing when it is there. It begins again when a view gives
    /// another value or duration, and otherwise goes on as it was.
    #[must_use]
    pub fn runs_out(mut self, duration: Duration) -> Meter {
        self.runs_out = Some(duration.min(LONGEST));
        self
    }

    /// While `held`, a bar that runs out stands where it is, as for a game
    /// that is paused.
    #[must_use]
    pub fn held(mut self, held: bool) -> Meter {
        self.held = held;
        self
    }

    /// Fills the bar in `color` and not in the accent, for a meter beside
    /// others that each stand for something of their own: a
    /// [`NamedColor`](crate::style::NamedColor), which each scheme draws in
    /// its own look, or any color, such as that of the picture beside it.
    /// It is made lighter or darker as far as 3:1 contrast with the track
    /// needs, and high contrast keeps the accent. The color alone tells
    /// nobody what the meter is of: name it, or put a sign beside it.
    ///
    /// With `.low(..)` or `.high(..)` the color says how good the value is,
    /// and this one is not used.
    #[must_use]
    pub fn fill_color(mut self, color: impl Into<DataColor>) -> Meter {
        self.color = Some(color.into());
        self
    }

    /// A low bar without a frame, for the rows of a list or a table: many
    /// framed ones under each other are hard to compare. High contrast keeps
    /// the frame, as the track has the color of the page there.
    #[must_use]
    pub fn slim(mut self) -> Meter {
        self.slim = true;
        self
    }

    fn inside(&self, value: f64) -> f64 {
        if value.is_nan() { self.from } else { value.clamp(self.from, self.to) }
    }

    /// The thresholds as HTML reads them: `low` and `high` default to the
    /// ends of the range and `high` is never below `low`.
    fn cuts(&self) -> (f64, f64) {
        let low = self.low.unwrap_or(self.from);
        let high = self.high.unwrap_or(self.to).max(low);
        (low, high)
    }

    fn region_of(&self, value: f64) -> Region {
        let (low, high) = self.cuts();
        if value < low {
            Region::Low
        } else if value > high {
            Region::High
        } else {
            Region::Middle
        }
    }

    /// The region the value is in.
    pub(crate) fn region(&self) -> Region {
        self.region_of(self.value)
    }

    /// How good the value is, or none when the view gave no threshold: the
    /// accent then colors the fill.
    pub(crate) fn level(&self) -> Option<Level> {
        if self.low.is_none() && self.high.is_none() {
            return None;
        }
        let optimum = self.region_of(self.optimum.unwrap_or((self.from + self.to) / 2.0));
        let rank = |region| match region {
            Region::Low => 0_i32,
            Region::Middle => 1,
            Region::High => 2,
        };
        Some(match (rank(self.region()) - rank(optimum)).abs() {
            0 => Level::Good,
            1 => Level::Fair,
            _ => Level::Poor,
        })
    }

    /// What the fill's color means, or none when the view gave no
    /// threshold and the accent colors it.
    fn meaning(&self) -> Option<Text> {
        Some(Text::message(match self.level()? {
            Level::Good => "dukui-meter-good",
            Level::Fair => "dukui-meter-fair",
            Level::Poor => "dukui-meter-poor",
        }))
    }

    /// How far along the track the value is, from 0 to 1.
    fn fraction(&self) -> f64 {
        self.fraction_of(self.value)
    }

    fn fraction_of(&self, value: f64) -> f64 {
        let span = self.to - self.from;
        if span > 0.0 { ((value - self.from) / span).clamp(0.0, 1.0) } else { 0.0 }
    }
}

impl<C> IntoElement<C> for Meter {
    fn into_element(self) -> Element<C> {
        let made = self.made;
        Element::new(Kind::Widget(Rc::new(self)), Vec::new(), false).made(made)
    }
}

impl ElementKind for Meter {
    fn name(&self) -> &'static str {
        "meter"
    }

    /// None for a bar that runs out: its color changes with no new view.
    fn tooltip(&self) -> Option<Text> {
        self.meaning().filter(|_| self.runs_out.is_none())
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        let run = self.runs_out.map(|lasts| Run::new(lasts, self.held));
        Box::new(MeterWidget { meter: self.clone(), run, width: 0.0, scale: 1.0, stepped: false })
    }
}

/// The widget half.
struct MeterWidget {
    meter: Meter,
    run: Option<Run>,
    /// The fill's room along the track and the device pixels in each of its
    /// points, as last laid out.
    width: f64,
    scale: f64,
    /// Whether the person reduces motion, so a running bar steps.
    stepped: bool,
}

impl MeterWidget {
    /// The meter as it shows now: a running one at the value it has come
    /// down to.
    fn shown(&self) -> Meter {
        let mut shown = self.meter.clone();
        if let Some(run) = &self.run {
            shown.value = shown.from + (shown.value - shown.from) * run.share_left(self.stepped);
        }
        shown
    }
}

impl AnyWidget for MeterWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(next) = element.downcast_ref::<Meter>() else { return };
        if next == &self.meter {
            return;
        }
        let again = next.runs_out != self.meter.runs_out
            || next.value.total_cmp(&self.meter.value) != Ordering::Equal;
        if again {
            self.run = next.runs_out.map(|lasts| Run::new(lasts, next.held));
        } else if let Some(run) = &mut self.run {
            run.held = next.held;
        }
        self.meter = next.clone();
        cx.repaint();
        cx.accessibility_changed();
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let height = if self.meter.slim { SLIM } else { cx.token_size("control-size.progress") };
        let size = room.fit(Size::new(WIDTH, height));
        self.width = (size.width - 2.0).max(0.0);
        self.scale = cx.scale();
        self.stepped = cx.env().reduce_motion;
        size
    }

    fn wants_window(&self) -> bool {
        self.run.is_some()
    }

    fn due(&self) -> Option<Duration> {
        let full = self.width * self.scale * self.meter.fraction();
        self.run.as_ref()?.due(full, self.stepped)
    }

    fn tick(&mut self, now: Duration) -> bool {
        if let Some(run) = &mut self.run {
            run.tick(now);
        }
        self.run.is_some()
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let meter = self.shown();
        let bounds = cx.bounds();
        let frameless = meter.slim && !cx.high_contrast();
        let inner = if frameless {
            let track = RoundedRect::new(bounds, SLIM_CORNER);
            painter.fill(&track, cx.color_named("progress.track"));
            bounds
        } else {
            paint_track(cx, painter, bounds);
            bounds.inset(1.0)
        };
        // A running bar shortens by device pixels, not by points.
        let scale = if meter.runs_out.is_some() { self.scale } else { 1.0 };
        let width = (inner.width() * meter.fraction() * scale).round() / scale;
        let reach = |fraction: f64| (inner.width() * fraction).round();
        let left = |extent: f64| from_start(inner, cx.direction(), 0.0, extent);
        if width > 0.0 {
            let fill =
                Rect::new(Point::new(left(width), inner.top()), Size::new(width, inner.height()));
            let color = match meter.level() {
                None => match meter.color.filter(|_| !cx.high_contrast()) {
                    Some(own) => data_color(
                        own.in_scheme(cx.inherited.tokens),
                        cx.color_named("progress.track"),
                    ),
                    None => cx.color(Token::Accent),
                },
                Some(Level::Good) => cx.color(Token::Ok),
                Some(Level::Fair) => cx.color(Token::Warn),
                Some(Level::Poor) => cx.color(Token::Bad),
            };
            let framed = (cx.token_size("corner.field") - 1.0).max(0.0);
            let radius = if frameless { SLIM_CORNER } else { framed };
            painter.fill(&RoundedRect::new(fill, radius), color);
        }
        let (low, high) = meter.cuts();
        for (given, at) in [(meter.low, low), (meter.high, high)] {
            if given.is_none() {
                continue;
            }
            let x = left(1.0) + reach(meter.fraction_of(at)) * direction_sign(cx);
            let tick = Rect::new(Point::new(x, inner.top()), Size::new(1.0, inner.height()));
            painter.fill(&tick, cx.color(Token::Text).with_alpha(0.6));
        }
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::Meter);
        let meter = self.shown();
        if let Some(meaning) = meter.meaning() {
            node.set_description(meaning);
        }
        if let Some(run) = &self.run {
            let (left, whole) = (run.seconds_left(), run.seconds());
            node.set_value(left as f64, 0.0..=whole as f64);
            node.set_value_text(Text::message("dukui-meter-seconds-left").arg("seconds", left));
            return;
        }
        node.set_value(meter.value, meter.from..=meter.to);
        let percent = format::percent(meter.fraction());
        let given = meter.low.is_some() || meter.high.is_some();
        node.set_value_text(match (meter.region(), given) {
            (Region::Low, true) => Text::message("dukui-meter-low").arg("value", percent),
            (Region::High, true) => Text::message("dukui-meter-high").arg("value", percent),
            _ => percent,
        });
    }
}

/// Which way along the track grows, in a region that reads in `cx`'s
/// direction: a tick's offset from the start edge is added in it.
fn direction_sign(cx: &PaintCx<'_>) -> f64 {
    match cx.direction() {
        Direction::LeftToRight => 1.0,
        Direction::RightToLeft => -1.0,
    }
}

#[cfg(test)]
mod tests;
