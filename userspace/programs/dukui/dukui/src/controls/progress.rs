// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `progress(fraction)`, `progress::busy()` and `progress::ring()`: a bar
//! that fills as work is done, a bar that sweeps while the end is not
//! known, and a small ring for a row or a button (section 12).
//!
//! A busy bar's shine and a ring move by the window's clock, a step at a
//! time, and stand at the start of their round until it first reaches them,
//! as a golden image shows them. The shine goes on for a person who has less
//! motion, since it shows that work is going on, and a ring stands. The
//! shine is a motion for the render thread too (`AnyWidget::loops`), which
//! moves none of them so far (docs/deferred.md).

use std::any::Any;
use std::rc::Rc;
use std::time::Duration;

use dukui_render::color::Color;
use dukui_render::geometry::{Circle, Path, Point, Rect, RoundedRect, Size, Vector};
use dukui_render::gradient::Gradient;
use dukui_render::layer::Property;
use dukui_render::stroke::{Cap, StrokeStyle};
use dukui_tokens::Token;

use super::look::from_start;
use crate::access::{self, Role, State};
use crate::element::{Element, ElementKind, IntoElement, Kind, MadeAt};
use crate::render::Painter;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, Loop, PaintCx,
    UpdateCx,
};
use crate::window_tree::env::Direction;

/// How wide a bar is when its parent does not say: the spec's 150 px
/// field width.
const BAR_WIDTH: f64 = 150.0;

/// How wide and tall the ring is: 1.2 em of the spec's 13 px text.
const RING: f64 = 16.0;

/// How long a round of a busy bar's sweep takes.
const SWEEP: Duration = Duration::from_millis(1400);

/// How long the shine stays where it is before it is drawn farther on.
const SWEEP_STEP: Duration = Duration::from_millis(33);

/// How many steps a turn has that [`Turning`] draws, and how long each shows.
const STEPS: u32 = 12;
const STEP: Duration = Duration::from_millis(75);

/// What a bar shows.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Shows {
    /// How far the work is, and whether it holds still.
    Fraction(f64, bool),
    Busy,
    Ring,
}

/// A bar or a ring, as the functions of this module make it.
#[derive(Clone, Debug, PartialEq)]
pub struct Bar(Shows, MadeAt);

/// Shows a bar filled `fraction` of the way, from 0 to 1. A fraction outside that is held inside
/// it, and one that is not a number is 0.
#[must_use]
#[track_caller]
pub fn progress(fraction: f64) -> Bar {
    let fraction = if fraction.is_nan() { 0.0 } else { fraction.clamp(0.0, 1.0) };
    Bar(Shows::Fraction(fraction, false), MadeAt::here())
}

/// Shows a bar with a sweeping shine, for work whose end is not known.
#[must_use]
#[track_caller]
pub fn busy() -> Bar {
    Bar(Shows::Busy, MadeAt::here())
}

/// Shows a small ring that turns, for work in a row or a button.
#[must_use]
#[track_caller]
pub fn ring() -> Bar {
    Bar(Shows::Ring, MadeAt::here())
}

impl Bar {
    /// Shows whether the work holds still, paused by the person or by what
    /// it waits for: the bar is yellow then. Words beside it say why.
    #[must_use]
    pub fn paused(mut self, paused: bool) -> Bar {
        if let Shows::Fraction(_, still) = &mut self.0 {
            *still = paused;
        }
        self
    }
}

impl<C> IntoElement<C> for Bar {
    fn into_element(self) -> Element<C> {
        let made = self.1;
        Element::new(Kind::Widget(Rc::new(self)), Vec::new(), false).made(made)
    }
}

impl ElementKind for Bar {
    fn name(&self) -> &'static str {
        "progress"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        let bar = self.clone();
        Box::new(BarWidget { bar, turning: None, sweeping: None, is_still: false })
    }
}

/// A bar or a ring on the screen.
struct BarWidget {
    bar: Bar,
    /// How far a ring has turned; none until the window's clock first
    /// reached it.
    turning: Option<Turning>,
    /// How far a busy bar's shine has swept; none as for `turning`.
    sweeping: Option<Sweeping>,
    /// Whether the person has less motion, for whom the ring stands.
    is_still: bool,
}

impl AnyWidget for BarWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(next) = element.downcast_ref::<Bar>() else { return };
        if next.0 != self.bar.0 {
            cx.repaint();
            cx.accessibility_changed();
        }
        self.bar = next.clone();
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        self.is_still = cx.env().reduce_motion;
        match self.bar.0 {
            Shows::Ring => room.fit(Size::new(RING, RING)),
            Shows::Fraction(..) | Shows::Busy => {
                room.fit(Size::new(BAR_WIDTH, cx.token_size("control-size.progress")))
            }
        }
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        match self.bar.0 {
            Shows::Ring => {
                paint_ring(cx, painter, bounds, self.turning.map_or(0.0, Turning::turned));
            }
            Shows::Fraction(fraction, paused) => {
                paint_track(cx, painter, bounds);
                let width = ((bounds.width() - 2.0) * fraction).round();
                if width > 0.0 {
                    let left = from_start(bounds, cx.direction(), 1.0, width);
                    let fill = Rect::new(
                        Point::new(left, bounds.top() + 1.0),
                        Size::new(width, bounds.height() - 2.0),
                    );
                    paint_fill(cx, painter, fill, paused);
                }
            }
            Shows::Busy => {
                paint_track(cx, painter, bounds);
                let mut sweep = Bar::sweep(bounds, self.sweeping.map_or(0.0, Sweeping::part));
                if cx.direction() == Direction::RightToLeft {
                    sweep.origin.x = bounds.left() + bounds.right() - sweep.right();
                }
                painter.clip(&inside(cx, bounds), |painter| paint_shine(cx, painter, sweep));
            }
        }
    }

    fn loops(&self, bounds: Rect) -> Vec<Loop> {
        match self.bar.0 {
            // A ring turns by the window's clock alone.
            Shows::Fraction(..) | Shows::Ring => Vec::new(),
            Shows::Busy => vec![Loop {
                part: Bar::sweep(bounds, 0.0),
                property: Property::X,
                from: bounds.left() - Bar::sweep(bounds, 0.0).width(),
                to: bounds.right(),
                period: SWEEP,
                while_reduced: true,
            }],
        }
    }

    fn wants_window(&self) -> bool {
        matches!(self.bar.0, Shows::Ring | Shows::Busy)
    }

    fn due(&self) -> Option<Duration> {
        match self.bar.0 {
            Shows::Busy => Some(self.sweeping.map_or(Duration::ZERO, Sweeping::due)),
            Shows::Ring if !self.is_still => {
                Some(self.turning.map_or(Duration::ZERO, Turning::due))
            }
            Shows::Ring | Shows::Fraction(..) => None,
        }
    }

    fn tick(&mut self, now: Duration) -> bool {
        if self.bar.0 == Shows::Busy {
            let begun = self.sweeping.map_or(now, |sweeping| sweeping.begun);
            return self.sweeping.replace(Sweeping { begun, now }).is_some();
        }
        let has_begun = self.turning.is_some();
        self.turning.get_or_insert_with(|| Turning::from(now)).tick(now);
        has_begun
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::ProgressBar);
        match self.bar.0 {
            Shows::Fraction(fraction, _) => node.set_value(fraction, 0.0..=1.0),
            Shows::Busy | Shows::Ring => node.set_state(State::Busy),
        }
    }
}

impl Bar {
    /// The shine of a busy bar that is `part` of its round on: 28 percent of
    /// the bar, from 30 percent of it at the start, which goes out at one end
    /// and comes in at the other.
    fn sweep(bounds: Rect, part: f64) -> Rect {
        let width = (bounds.width() * 0.28).round();
        let round = bounds.width() + width;
        let left = (bounds.width() * 0.3 + width + part * round) % round.max(1.0) - width;
        Rect::new(
            Point::new(bounds.left() + left.round(), bounds.top() + 1.0),
            Size::new(width, bounds.height() - 2.0),
        )
    }
}

/// How far a busy bar's shine has swept.
#[derive(Clone, Copy, Debug)]
struct Sweeping {
    /// When the window's clock first reached the bar.
    begun: Duration,
    /// When the shine was last moved.
    now: Duration,
}

impl Sweeping {
    /// The part of its round that the shine is on.
    fn part(self) -> f64 {
        let on = self.now.saturating_sub(self.begun).as_secs_f64();
        on % SWEEP.as_secs_f64() / SWEEP.as_secs_f64()
    }

    fn due(self) -> Duration {
        self.now.saturating_add(SWEEP_STEP)
    }
}

/// The track's outline, inside its border.
fn inside(cx: &PaintCx<'_>, bounds: Rect) -> RoundedRect {
    RoundedRect::new(bounds.inset(1.0), cx.token_size("corner.field"))
}

/// The track: its ground, its inner shade and its border.
pub(super) fn paint_track(cx: &PaintCx<'_>, painter: &mut Painter<'_>, bounds: Rect) {
    let radius = cx.token_size("corner.field");
    let outline = RoundedRect::new(bounds, radius);
    painter.fill(&outline, cx.color_named("progress.track"));
    if !cx.high_contrast() {
        let shade = Rect::new(bounds.origin, Size::new(bounds.width(), 3.0));
        painter.clip(&outline, |painter| {
            painter.fill(&shade, Color::rgb8(0, 0, 0).with_alpha(0.3));
        });
    }
    let edge = RoundedRect::new(bounds.inset(0.5), radius);
    painter.stroke(&edge, cx.color_named("field.border"), &StrokeStyle::new(1.0));
}

/// The filled part: three greens, or yellows where the work is `paused`,
/// with a shine along its top.
fn paint_fill(cx: &PaintCx<'_>, painter: &mut Painter<'_>, fill: Rect, paused: bool) {
    let radius = (cx.token_size("corner.field") - 1.0).max(0.0);
    let outline = RoundedRect::new(fill, radius);
    let colors = if paused {
        ["progress.paused.1", "progress.paused.2", "progress.paused.3"]
    } else {
        ["progress.1", "progress.2", "progress.3"]
    };
    let colors = colors.map(|name| cx.color_named(name));
    if cx.high_contrast() {
        painter.fill(&outline, colors[0]);
        return;
    }
    let gradient = Gradient::linear(
        Point::new(0.0, fill.top()),
        Point::new(0.0, fill.bottom()),
        [(0.0, colors[0]), (0.5, colors[1]), (1.0, colors[2])],
    );
    painter.fill(&outline, gradient);
    painter.clip(&outline, |painter| {
        let shine = Rect::new(fill.origin, Size::new(fill.width(), 1.0));
        painter.fill(&shine, Color::rgb8(255, 255, 255).with_alpha(0.65));
    });
}

/// The busy bar's sweeping shine.
fn paint_shine(cx: &PaintCx<'_>, painter: &mut Painter<'_>, sweep: Rect) {
    let (soft, edge) = (cx.color_named("progress.2"), cx.color_named("progress.3"));
    if cx.high_contrast() {
        painter.fill(&sweep, cx.color_named("progress.1"));
        return;
    }
    let clear = soft.with_alpha(0.0);
    let gradient = Gradient::linear(
        Point::new(sweep.left(), 0.0),
        Point::new(sweep.right(), 0.0),
        [(0.0, clear), (0.35, soft), (0.5, edge), (0.65, soft), (1.0, clear)],
    );
    painter.fill(&sweep, gradient);
}

/// A ring that a widget turns by its own `due` and `tick`: a twelfth of a
/// turn at a time, which reads as turning and draws only so often.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Turning {
    /// How many twelfths of a turn it is on.
    steps: u32,
    /// When it goes on.
    next: Duration,
}

impl Turning {
    /// The part of a whole turn it is on, for [`paint_ring`].
    pub(crate) fn turned(self) -> f64 {
        f64::from(self.steps) / f64::from(STEPS)
    }

    pub(crate) fn due(self) -> Duration {
        self.next
    }

    /// One that stands at the start of its turn after its first tick, which
    /// is `now`.
    fn from(now: Duration) -> Turning {
        Turning { steps: STEPS - 1, next: now }
    }

    /// Turns it on by a step, once it is due.
    pub(crate) fn tick(&mut self, now: Duration) {
        self.steps = (self.steps + 1) % STEPS;
        self.next = now.saturating_add(STEP);
    }
}

/// The ring: a faint circle and a quarter of it in the accent, `turned`
/// that part of a whole turn on.
pub(crate) fn paint_ring(cx: &PaintCx<'_>, painter: &mut Painter<'_>, bounds: Rect, turned: f64) {
    let width = 2.0;
    let center = bounds.center();
    let radius = bounds.width().min(bounds.height()) / 2.0 - width / 2.0;
    let accent = cx.color(Token::Accent);
    painter.stroke(&Circle::new(center, radius), accent.with_alpha(0.25), &StrokeStyle::new(width));
    let at = |quarters: f64| {
        let (sin, cos) = (std::f64::consts::TAU * (turned + quarters / 4.0)).sin_cos();
        Point::new(center.x + radius * sin, center.y - radius * cos)
    };
    let mut arc = Path::new();
    arc.move_to(at(0.0));
    arc.arc_to(Vector::new(radius, radius), 0.0, false, true, at(1.0));
    painter.stroke(&arc, accent, &StrokeStyle::new(width).cap(Cap::Round));
}
