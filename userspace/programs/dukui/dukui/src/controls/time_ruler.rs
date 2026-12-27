// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `time_ruler(range, at, make)`: a span of time the person goes along, with
//! one place chosen, and with `.trim(..)` two ends of a part to keep.
//!
//! The ruler is a band with ticks on the clock of the person's zone
//! (`time::steps`), and time runs to the right in every language. Its children
//! are what is drawn behind the band, the moments, and the handles: the
//! chosen place and the two ends, each a stop of the focus and a slider for
//! the screen reader. The ruler paints the band and takes the pointer; the
//! handles take the keys. The ruler keeps no value of its own: it sends the
//! app's command and shows what the next view says.

use std::any::Any;
use std::cell::Cell;
use std::marker::PhantomData;
use std::ops::RangeInclusive;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use dukui_platform::{Key, Named};
use dukui_render::geometry::{Point, Rect, RoundedRect, Size};
use dukui_render::glyph::Antialias;
use dukui_render::stroke::StrokeStyle;
use dukui_text::{Laid, TextStyle};
use dukui_tokens::Token;

use super::look::Shown;
use crate::access::{self, Action, Role};
use crate::command::{Commands, SetsValue, Uses};
use crate::element::{Act, Element, ElementKind, IntoElement, Kind, MadeAt};
use crate::format::{self, DateStyle};
use crate::render::Painter;
use crate::text::Text;
use crate::time::DateTime;
use crate::time::steps::{self, TimeStep, Wall};
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Direction, Event, EventCx, Focus, Handled, KeyPhase,
    LayoutCx, PaintCx, PointerButton, PointerPhase, UpdateCx,
};

/// How much of what lies behind the band the ground under its words covers.
const WORDS_GROUND: f32 = 0.85;

/// The height of the band, and of the room above it for the chosen time.
const BAND: f64 = 72.0;
const ABOVE: f64 = 24.0;

/// How far the line of the chosen time goes over the band.
const OVER: f64 = 4.0;

/// How wide a ruler is when its parent does not say.
const WIDTH: f64 = 320.0;

/// How long the small and the named ticks are.
const SMALL: f64 = 8.0;
const LARGE: f64 = 20.0;

/// The room a tick's name takes, with the room to the next.
const NAME_ROOM: f64 = 90.0;

/// How near to an end of a trim a press takes hold of it.
const GRAB: f64 = 8.0;

type Choose = Rc<dyn Fn(DateTime) -> Act>;
type Keep = Rc<dyn Fn(RangeInclusive<DateTime>) -> Act>;

/// A ruler of time, as [`time_ruler`] makes it.
pub struct TimeRuler<C> {
    from: DateTime,
    span: f64,
    at: f64,
    choose: Choose,
    trim: Option<(f64, f64, Keep)>,
    moments: Vec<(f64, Text)>,
    gaps: Vec<(f64, f64)>,
    behind: Option<Element<C>>,
    made: MadeAt,
    _commands: PhantomData<fn() -> C>,
}

/// A ruler over `range` whose chosen place is `at`, which `make` gives the
/// command to move. An end of `range` before its start is taken as it.
#[track_caller]
pub fn time_ruler<C, G>(
    range: RangeInclusive<DateTime>,
    at: DateTime,
    make: impl Fn(DateTime) -> G + 'static,
) -> TimeRuler<C>
where
    C: Uses<G>,
    G: Commands + SetsValue<DateTime>,
{
    let (from, to) = range.into_inner();
    let span = to.since(from).as_secs_f64().max(1.0);
    let choose: Choose = Rc::new(move |at| {
        let mut act = Act::new(Rc::new(make(at)), C::route());
        act.edit = true;
        act
    });
    TimeRuler {
        from,
        span,
        at: at.since(from).as_secs_f64().min(span),
        choose,
        trim: None,
        moments: Vec::new(),
        gaps: Vec::new(),
        behind: None,
        made: MadeAt::here(),
        _commands: PhantomData,
    }
}

impl<C> TimeRuler<C> {
    /// Seconds from the start to `time`, held within the ruler.
    fn along(&self, time: DateTime) -> f64 {
        time.since(self.from).as_secs_f64().min(self.span)
    }

    /// Gives the ruler the two ends of a part to keep, `range`, which `make`
    /// gives the command to move. The ends never cross.
    #[must_use]
    pub fn trim<G>(
        mut self,
        range: RangeInclusive<DateTime>,
        make: impl Fn(RangeInclusive<DateTime>) -> G + 'static,
    ) -> TimeRuler<C>
    where
        C: Uses<G>,
        G: Commands + SetsValue<RangeInclusive<DateTime>>,
    {
        let start = self.along(*range.start());
        let end = self.along(*range.end()).max(start);
        let keep: Keep = Rc::new(move |range| {
            let mut act = Act::new(Rc::new(make(range)), C::route());
            act.edit = true;
            act
        });
        self.trim = Some((start, end, keep));
        self
    }

    /// Marks moments on the band, each with its name, which shows on
    /// pointing and which the screen reader reads. Page Up and Page Down go
    /// from one to the next.
    #[must_use]
    pub fn moments(
        mut self,
        moments: impl IntoIterator<Item = (DateTime, impl Into<Text>)>,
    ) -> TimeRuler<C> {
        let moments = moments.into_iter();
        self.moments = moments.map(|(at, name)| (self.along(at), name.into())).collect();
        self.moments.sort_by(|a, b| a.0.total_cmp(&b.0));
        self
    }

    /// Spans with nothing there, such as while nothing was recorded.
    #[must_use]
    pub fn gaps(
        mut self,
        gaps: impl IntoIterator<Item = RangeInclusive<DateTime>>,
    ) -> TimeRuler<C> {
        let gaps = gaps.into_iter();
        self.gaps = gaps.map(|gap| (self.along(*gap.start()), self.along(*gap.end()))).collect();
        self
    }

    /// Draws `element` in the band, behind the ticks, such as a small chart
    /// of the same span.
    #[must_use]
    pub fn behind(mut self, element: impl IntoElement<C>) -> TimeRuler<C> {
        self.behind = Some(element.into_element());
        self
    }
}

impl<C> IntoElement<C> for TimeRuler<C> {
    fn into_element(self) -> Element<C> {
        let made = self.made;
        let ruler = Rc::new(Ruler {
            from: self.from,
            span: self.span,
            at: self.at,
            choose: self.choose,
            trim: self.trim,
            moments: self.moments,
            gaps: self.gaps,
            behind: self.behind.is_some(),
            step: Cell::new(TimeStep::at_least(self.span / WIDTH * NAME_ROOM)),
        });
        let mut children: Vec<Element<C>> = self.behind.into_iter().collect();
        for (at, name) in &ruler.moments {
            let moment = Moment { name: ruler.named_moment(*at, name) };
            let moment = Element::new(Kind::Widget(Rc::new(moment)), Vec::new(), false);
            children.push(moment.tooltip(name.clone()));
        }
        let ends: &[Which] = if ruler.trim.is_some() {
            &[Which::Start, Which::At, Which::End]
        } else {
            &[Which::At]
        };
        for &which in ends {
            let handle = Handle { ruler: Rc::clone(&ruler), which, act: ruler.act(which) };
            children.push(Element::new(Kind::Widget(Rc::new(handle)), Vec::new(), false));
        }
        let mut element = Element::new(Kind::Widget(Rc::new(Band(ruler))), children, false);
        Rc::make_mut(&mut element.node).made = made;
        element
    }
}

/// What the ruler and its handles share of a view. Times are seconds from
/// `from`.
struct Ruler {
    from: DateTime,
    span: f64,
    at: f64,
    choose: Choose,
    trim: Option<(f64, f64, Keep)>,
    moments: Vec<(f64, Text)>,
    gaps: Vec<(f64, f64)>,
    behind: bool,
    /// The step between two names and the one between two ticks, which the
    /// arrows go by: from the ruler's width, once it is laid out.
    step: Cell<(TimeStep, TimeStep)>,
}

/// Which handle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Which {
    At,
    Start,
    End,
}

impl Ruler {
    fn time(&self, along: f64) -> DateTime {
        self.from.plus(Duration::from_secs_f64(along.clamp(0.0, self.span)))
    }

    /// Where `along` is on a band `width` wide: to the right in every
    /// language.
    fn x(&self, along: f64, width: f64) -> f64 {
        along / self.span * width
    }

    /// The start in seconds since 1970, which steps count in.
    fn begins(&self) -> f64 {
        steps::seconds(self.from)
    }

    /// The place `times` small ticks on from `along`, or back.
    fn go(&self, along: f64, times: i32) -> f64 {
        let (_, small) = self.step.get();
        small.go(self.begins() + along, times, Wall::of_person()) - self.begins()
    }

    /// Whether it shows what `other` does.
    fn looks_like(&self, other: &Ruler) -> bool {
        let trim = |ruler: &Ruler| ruler.trim.as_ref().map(|trim| (trim.0, trim.1));
        self.from == other.from
            && self.span == other.span
            && self.at == other.at
            && trim(self) == trim(other)
            && self.moments == other.moments
            && self.gaps == other.gaps
            && self.behind == other.behind
    }

    fn value(&self, which: Which) -> f64 {
        match (which, &self.trim) {
            (Which::Start, Some(trim)) => trim.0,
            (Which::End, Some(trim)) => trim.1,
            _ => self.at,
        }
    }

    /// The bounds of a handle: an end stops at the other one.
    fn bounds(&self, which: Which) -> (f64, f64) {
        match (which, &self.trim) {
            (Which::Start, Some(trim)) => (0.0, trim.1),
            (Which::End, Some(trim)) => (trim.0, self.span),
            _ => (0.0, self.span),
        }
    }

    /// The command that moves `which` to `along`, if that moves it.
    fn moved(&self, which: Which, along: f64) -> Option<Act> {
        let (low, high) = self.bounds(which);
        let along = along.clamp(low, high);
        if along == self.value(which) {
            return None;
        }
        Some(match (which, &self.trim) {
            (Which::Start, Some(trim)) => (trim.2)(self.time(along)..=self.time(trim.1)),
            (Which::End, Some(trim)) => (trim.2)(self.time(trim.0)..=self.time(along)),
            _ => (self.choose)(self.time(along)),
        })
    }

    /// The named moment after `along`, or the one before it.
    fn next_moment(&self, along: f64, later: bool) -> Option<f64> {
        let mut at = self.moments.iter().map(|(at, _)| *at);
        if later { at.find(|at| *at > along) } else { at.rfind(|at| *at < along) }
    }

    /// The time at `along`, with its day where the ruler has several.
    fn clock(&self, along: f64) -> Text {
        let at = self.time(along);
        let clock = format::time_with_seconds(at.time());
        if self.time(0.0).date() == self.time(self.span).date() {
            return clock;
        }
        let date = format::date(at.date(), DateStyle::Medium);
        Text::message("dukui-chart-moment").arg("date", date).arg("time", clock)
    }

    fn named_moment(&self, along: f64, name: &Text) -> (Text, Text) {
        (name.clone(), self.clock(along))
    }

    /// The command of `which`, which says whether it can run.
    fn act(&self, which: Which) -> Act {
        match (which, &self.trim) {
            (Which::Start | Which::End, Some(trim)) => {
                (trim.2)(self.time(trim.0)..=self.time(trim.1))
            }
            _ => (self.choose)(self.time(self.at)),
        }
    }
}

#[derive(Clone)]
struct Band(Rc<Ruler>);

impl ElementKind for Band {
    fn name(&self) -> &'static str {
        "time_ruler"
    }

    fn build(&self, cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        let shown = Shown::of(cx.env, &self.0.act(Which::At));
        let ruler = Rc::clone(&self.0);
        Box::new(BandWidget { ruler, shown, grab: None, names: Vec::new(), above: None })
    }
}

struct BandWidget {
    ruler: Rc<Ruler>,
    shown: Shown,
    /// The handle the pointer drags.
    grab: Option<Which>,
    /// The ticks: where each is, and its name where it has one.
    names: Vec<(f64, Option<Arc<Laid>>)>,
    /// The chosen time, which stands above its line.
    above: Option<Arc<Laid>>,
}

impl BandWidget {
    /// The child that is the handle `which`, among `children`.
    fn child(&self, which: Which) -> usize {
        let first = usize::from(self.ruler.behind) + self.ruler.moments.len();
        first
            + match which {
                Which::Start => 0,
                Which::At => usize::from(self.ruler.trim.is_some()),
                Which::End => 2,
            }
    }
}

impl AnyWidget for BandWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(band) = element.downcast_ref::<Band>() else { return };
        let before = std::mem::replace(&mut self.ruler, Rc::clone(&band.0));
        self.ruler.step.set(before.step.get());
        let shown = Shown::of(cx.env, &self.ruler.act(Which::At));
        if !self.ruler.looks_like(&before) || shown.available != self.shown.available {
            cx.relayout();
        }
        self.shown = shown;
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let width = if room.max.width.is_finite() { room.max.width } else { WIDTH };
        let size = room.fit(Size::new(width, ABOVE + BAND));
        let ruler = Rc::clone(&self.ruler);
        let width = size.width;
        let exact = |size: Size| Constraints { min: size, max: size };
        // A layout is mirrored where the text runs from the right; time is
        // not.
        let mirrored = cx.direction() == Direction::RightToLeft;
        let at_x = move |x: f64, wide: f64| if mirrored { width - x - wide } else { x };
        let mut index = 0;
        if ruler.behind {
            let band = Size::new(width, BAND);
            cx.measure(index, exact(band));
            cx.place(index, Point::new(0.0, ABOVE), band);
            index += 1;
        }
        for (at, _) in &ruler.moments {
            let mark = Size::new(GRAB, BAND / 2.0);
            cx.measure(index, exact(mark));
            let x = (ruler.x(*at, width) - GRAB / 2.0).clamp(0.0, width - GRAB);
            cx.place(index, Point::new(at_x(x, GRAB), ABOVE), mark);
            index += 1;
        }
        let handles: &[Which] = if ruler.trim.is_some() {
            &[Which::Start, Which::At, Which::End]
        } else {
            &[Which::At]
        };
        for &which in handles {
            let handle = Size::new(GRAB, BAND);
            cx.measure(index, exact(handle));
            let x = ruler.x(ruler.value(which), width) - GRAB / 2.0;
            cx.place(index, Point::new(at_x(x, GRAB), ABOVE), handle);
            index += 1;
        }
        let above = cx.env().text(&ruler.clock(ruler.at));
        self.above = Some(cx.line(&above, &TextStyle::body(), None));
        // The ticks stand on the clock of the person's zone.
        let wall = Wall::of_person();
        let names = (width / NAME_ROOM).floor().max(1.0);
        let (named, small) = TimeStep::at_least(ruler.span / names);
        ruler.step.set((named, small));
        let (from, to) = (ruler.begins(), ruler.begins() + ruler.span);
        let named_at = named.moments(from, to, wall);
        self.names.clear();
        // Weeks do not go into months, so some names stand between the small
        // ticks.
        let small_at = small.moments(from, to, wall).into_iter();
        let small_at =
            small_at.filter(|at| named_at.binary_search_by(|to| to.total_cmp(at)).is_err());
        self.names.extend(small_at.map(|at| (ruler.x(at - from, width), None)));
        for at in &named_at {
            let along = at - from;
            let words = cx.env().text(&named.name(ruler.time(along), wall));
            let name = cx.line(&words, &TextStyle::body(), None);
            self.names.push((ruler.x(along, width), Some(name)));
        }
        size
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        let width = bounds.width();
        let ruler = &self.ruler;
        let top = bounds.top() + ABOVE;
        let span = |from: f64, to: f64| {
            let left = bounds.left() + ruler.x(from, width);
            let right = bounds.left() + ruler.x(to, width);
            Rect::new(Point::new(left, top), Size::new((right - left).max(0.0), BAND))
        };
        let band = span(0.0, ruler.span);
        painter.fill(&band, cx.color(Token::Sunken));
        if ruler.behind {
            cx.paint_child(0, painter);
        }
        if let Some((start, end, _)) = &ruler.trim {
            painter.fill(&span(*start, *end), cx.color(Token::Accent).with_alpha(0.18));
        }
        for &(from, to) in &ruler.gaps {
            let gap = span(from, to);
            painter.fill(&gap, cx.color(Token::Background));
            painter.stroke(&gap.inset(0.5), cx.color(Token::Border), &StrokeStyle::new(1.0));
        }
        painter.stroke(&band.inset(0.5), cx.color(Token::Border), &StrokeStyle::new(1.0));
        let ink = cx.color(if self.shown.available { Token::Muted } else { Token::Border });
        for (x, name) in &self.names {
            let x = bounds.left() + x.round();
            let tall = if name.is_some() { LARGE } else { SMALL };
            let tick = Rect::new(Point::new(x, top + BAND - tall), Size::new(1.0, tall));
            painter.fill(&tick, ink);
            if let Some(name) = name {
                let size = name.size();
                let left = (x - size.width / 2.0)
                    .clamp(bounds.left() + 2.0, (bounds.right() - size.width - 2.0).max(2.0));
                let at = Point::new(left.round(), top + BAND - LARGE - size.height - 2.0);
                if ruler.behind {
                    // Words on the bars of a chart need a quiet ground.
                    let ground = RoundedRect::new(Rect::new(at, size).outset(2.0), 2.0);
                    painter.fill(&ground, cx.color(Token::Sunken).with_alpha(WORDS_GROUND));
                }
                name.paint(painter, at, ink, Antialias::Gray);
            }
        }
        for index in usize::from(ruler.behind)..cx.len() {
            cx.paint_child(index, painter);
        }
        if let Some(above) = &self.above {
            let ink = cx.color(if self.shown.available { Token::Warn } else { Token::Border });
            let size = above.size();
            // At the ends of the ruler it keeps within it.
            let left = bounds.left() + ruler.x(ruler.at, width) - size.width / 2.0;
            let left = left.min(bounds.right() - size.width).max(bounds.left());
            let at = Point::new(left.round(), top - OVER - size.height);
            above.paint(painter, at, ink, Antialias::Gray);
        }
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        let Event::Pointer(pointer) = event else { return Handled::No };
        if pointer.button().is_some_and(|button| button != PointerButton::Primary) {
            return Handled::No;
        }
        let width = cx.size().width;
        let ruler = Rc::clone(&self.ruler);
        let along = pointer.position().x / width * ruler.span;
        match pointer.phase() {
            PointerPhase::Down if self.shown.available => {
                let near = |which: Which| {
                    (ruler.x(ruler.value(which), width) - pointer.position().x).abs()
                };
                // Of two ends at one place, the one that can go further.
                let further = ruler.trim.as_ref().is_some_and(|trim| trim.0 < ruler.span / 2.0);
                let ends =
                    if further { [Which::End, Which::Start] } else { [Which::Start, Which::End] };
                let end = ends
                    .into_iter()
                    .filter(|_| ruler.trim.is_some())
                    .filter(|which| near(*which) <= GRAB)
                    .min_by(|a, b| near(*a).total_cmp(&near(*b)));
                let which = end.unwrap_or(Which::At);
                self.grab = Some(which);
                cx.focus_child(self.child(which));
                if which == Which::At
                    && let Some(act) = ruler.moved(which, along)
                {
                    cx.send(act);
                }
            }
            PointerPhase::Move => {
                let Some(which) = self.grab else { return Handled::No };
                if let Some(act) = ruler.moved(which, along) {
                    cx.send(act);
                }
            }
            PointerPhase::Up | PointerPhase::Cancel => self.grab = None,
            _ => return Handled::No,
        }
        Handled::Yes
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::Group);
        node.set_name(Text::message("dukui-ruler"));
    }
}

/// A named moment's mark.
#[derive(Clone)]
struct Moment {
    /// Its name and its time.
    name: (Text, Text),
}

impl ElementKind for Moment {
    fn name(&self) -> &'static str {
        "moment"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(MomentWidget { name: self.name.clone(), spoken: String::new() })
    }
}

struct MomentWidget {
    name: (Text, Text),
    spoken: String,
}

impl AnyWidget for MomentWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(moment) = element.downcast_ref::<Moment>() else { return };
        if self.name != moment.name {
            self.name = moment.name.clone();
            cx.relayout();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let (name, time) = (cx.env().text(&self.name.0), cx.env().text(&self.name.1));
        let words = Text::message("dukui-ruler-moment").arg("name", name).arg("time", time);
        self.spoken = cx.env().text(&words);
        room.fit(Size::new(GRAB, BAND / 2.0))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        let middle = bounds.left() + bounds.width() / 2.0;
        let stem = Rect::new(Point::new(middle - 0.5, bounds.top()), Size::new(1.0, 14.0));
        painter.fill(&stem, cx.color(Token::Text));
        let dot = Rect::new(Point::new(middle - 3.0, bounds.top() + 1.0), Size::new(6.0, 6.0));
        painter.fill(&RoundedRect::new(dot, 3.0), cx.color(Token::Text));
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::Label);
        node.set_name(Text::data(&self.spoken));
    }
}

/// The chosen place or an end of the trim.
#[derive(Clone)]
struct Handle {
    ruler: Rc<Ruler>,
    which: Which,
    /// The command it moves by, whose state the window asks.
    act: Act,
}

impl ElementKind for Handle {
    fn name(&self) -> &'static str {
        "time ruler handle"
    }

    fn command(&self) -> Option<&Act> {
        Some(&self.act)
    }

    fn build(&self, cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        let shown = Shown::of(cx.env, &self.act);
        Box::new(HandleWidget { handle: self.clone(), shown, said: String::new() })
    }
}

struct HandleWidget {
    handle: Handle,
    shown: Shown,
    said: String,
}

impl HandleWidget {
    fn go(&self, cx: &mut EventCx<'_>, along: f64) {
        if self.shown.available
            && let Some(act) = self.handle.ruler.moved(self.handle.which, along)
        {
            cx.send(act);
        }
    }
}

impl AnyWidget for HandleWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(handle) = element.downcast_ref::<Handle>() else { return };
        let before = std::mem::replace(&mut self.handle, handle.clone());
        let shown = Shown::of(cx.env, &self.handle.act);
        if !self.handle.ruler.looks_like(&before.ruler) || shown.available != self.shown.available {
            cx.relayout();
        }
        self.shown = shown;
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let ruler = &self.handle.ruler;
        self.said = cx.env().text(&ruler.clock(ruler.value(self.handle.which)));
        room.fit(Size::new(GRAB, BAND))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        let middle = bounds.left() + bounds.width() / 2.0;
        let chosen = self.handle.which == Which::At;
        let color = cx.color(match (self.shown.available, chosen) {
            (false, _) => Token::Border,
            (true, true) => Token::Warn,
            (true, false) => Token::Accent,
        });
        let wide = if chosen { 2.0 } else { 4.0 };
        let top = if chosen { bounds.top() - OVER } else { bounds.top() };
        let line =
            Rect::new(Point::new(middle - wide / 2.0, top), Size::new(wide, bounds.bottom() - top));
        painter.fill(&line, color);
        if cx.ringed() {
            cx.focus_ring(painter, &RoundedRect::new(bounds, 2.0));
        }
    }

    fn focus(&self) -> Focus {
        if self.shown.available { Focus::Stop } else { Focus::None }
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        let ruler = Rc::clone(&self.handle.ruler);
        let at = ruler.value(self.handle.which);
        match event {
            Event::Key(key) => {
                let held = key.modifiers();
                if key.phase() == KeyPhase::Up || held.control || held.alt || held.logo {
                    return Handled::No;
                }
                let times = if held.shift { 10 } else { 1 };
                let Key::Named(named) = key.key() else { return Handled::No };
                let (low, high) = ruler.bounds(self.handle.which);
                let to = match named {
                    Named::Right | Named::Up => ruler.go(at, times),
                    Named::Left | Named::Down => ruler.go(at, -times),
                    Named::PageUp => ruler.next_moment(at, true).unwrap_or(at),
                    Named::PageDown => ruler.next_moment(at, false).unwrap_or(at),
                    Named::Home => low,
                    Named::End => high,
                    _ => return Handled::No,
                };
                self.go(cx, to);
            }
            Event::Action(Action::Increment) => self.go(cx, ruler.go(at, 1)),
            Event::Action(Action::Decrement) => self.go(cx, ruler.go(at, -1)),
            // The ruler behind takes the pointer.
            _ => return Handled::No,
        }
        Handled::Yes
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        let (ruler, which) = (&self.handle.ruler, self.handle.which);
        node.set_role(Role::Slider);
        node.set_name(Text::message(match which {
            Which::At => "dukui-ruler-at",
            Which::Start => "dukui-ruler-start",
            Which::End => "dukui-ruler-end",
        }));
        let (low, high) = ruler.bounds(which);
        node.set_value(ruler.value(which), low..=high);
        node.set_value_text(Text::data(&self.said));
        match &self.shown.reason {
            Some(reason) if !self.shown.available => node.set_disabled(reason.clone()),
            _ => {
                node.add_action(Action::Increment);
                node.add_action(Action::Decrement);
            }
        }
    }
}

#[cfg(all(test, feature = "testing"))]
mod tests;
