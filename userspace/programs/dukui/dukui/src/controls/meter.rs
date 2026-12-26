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
//! accent. A meter never moves toward done, so it draws no shine and runs
//! no loop; the screen reader reads it as a value with its range, and says
//! "low" or "high" after it when the value is outside the middle region
//! ("Storage, 81 percent, high").
//!
//! The color is never the only sign: the node says the region, a meter
//! with thresholds says what its color means in its node's description and
//! in the tooltip that shows when the pointer rests on it (`host::tips`),
//! and a tick marks each threshold on the track. When a meter reads
//! wrongly, compare `Region`'s tests with the thresholds the view gave.

use std::any::Any;
use std::ops::RangeInclusive;
use std::rc::Rc;

use dukui_render::geometry::{Point, Rect, RoundedRect, Size};
use dukui_tokens::Token;

use super::look::from_start;
use super::progress::paint_track;
use crate::Text;
use crate::access::{self, Role};
use crate::element::{Element, ElementKind, IntoElement, Kind, MadeAt};
use crate::format;
use crate::log;
use crate::render::Painter;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, PaintCx, UpdateCx,
};
use crate::window_tree::env::Direction;

/// How wide a meter is when its parent does not say: the width of a bar.
const WIDTH: f64 = 150.0;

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
    Meter { value, from, to, low: None, high: None, optimum: None, made: MadeAt::here() }
}

impl Meter {
    /// The value below which the meter is in its low region.
    #[must_use]
    pub fn low(mut self, low: f64) -> Meter {
        self.low = Some(self.held(low));
        self
    }

    /// The value above which the meter is in its high region.
    #[must_use]
    pub fn high(mut self, high: f64) -> Meter {
        self.high = Some(self.held(high));
        self
    }

    /// The value that is best: in the low region for a disk's use, in the
    /// high one for a battery's charge. Without it the middle region is
    /// the best.
    #[must_use]
    pub fn optimum(mut self, optimum: f64) -> Meter {
        self.optimum = Some(self.held(optimum));
        self
    }

    fn held(&self, value: f64) -> f64 {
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
        let span = self.to - self.from;
        if span > 0.0 { ((self.value - self.from) / span).clamp(0.0, 1.0) } else { 0.0 }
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

    fn tooltip(&self) -> Option<Text> {
        self.meaning()
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(self.clone())
    }
}

impl AnyWidget for Meter {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(next) = element.downcast_ref::<Meter>() else { return };
        if next != self {
            cx.repaint();
            cx.accessibility_changed();
        }
        *self = next.clone();
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        room.fit(Size::new(WIDTH, cx.token_size("control-size.progress")))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        paint_track(cx, painter, bounds);
        let inner = bounds.inset(1.0);
        let width = (inner.width() * self.fraction()).round();
        let reach = |fraction: f64| (inner.width() * fraction).round();
        let left = |extent: f64| from_start(inner, cx.direction(), 0.0, extent);
        if width > 0.0 {
            let fill =
                Rect::new(Point::new(left(width), inner.top()), Size::new(width, inner.height()));
            let color = match self.level() {
                None => cx.color(Token::Accent),
                Some(Level::Good) => cx.color(Token::Ok),
                Some(Level::Fair) => cx.color(Token::Warn),
                Some(Level::Poor) => cx.color(Token::Bad),
            };
            let radius = (cx.token_size("corner.field") - 1.0).max(0.0);
            painter.fill(&RoundedRect::new(fill, radius), color);
        }
        let (low, high) = self.cuts();
        for (given, at) in [(self.low, low), (self.high, high)] {
            if given.is_none() {
                continue;
            }
            let x = left(1.0) + reach(self.fraction_of(at)) * direction_sign(cx);
            let tick = Rect::new(Point::new(x, inner.top()), Size::new(1.0, inner.height()));
            painter.fill(&tick, cx.color(Token::Text).with_alpha(0.6));
        }
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::Meter);
        node.set_value(self.value, self.from..=self.to);
        let percent = format::percent(self.fraction());
        node.set_value_text(match (self.region(), self.low.is_some() || self.high.is_some()) {
            (Region::Low, true) => Text::message("dukui-meter-low").arg("value", percent),
            (Region::High, true) => Text::message("dukui-meter-high").arg("value", percent),
            _ => percent,
        });
        if let Some(meaning) = self.meaning() {
            node.set_description(meaning);
        }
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
