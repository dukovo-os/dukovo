// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `graph_cell(&lanes, row)`: one row's piece of the lines, as high as its
//! row.
//!
//! In a list, a tree or a table the lines are drawn from the row's top to
//! its bottom, whatever else the row holds, so those of two rows meet. A
//! line stands straight in its lane and bends into a point with a quarter of
//! a circle. Every row of a view is given the same `.most(..)` and
//! `.always(..)`, or its lanes do not meet those of the next. Where a row is
//! too narrow, the words beside the piece give way before it does.

use std::any::Any;
use std::marker::PhantomData;
use std::rc::Rc;
use std::sync::Arc;

use dukui_render::color::Color;
use dukui_render::geometry::{Circle, Line, Path, Point, Rect, RoundedRect, Size};
use dukui_render::glyph::Antialias;
use dukui_render::stroke::{Cap, StrokeStyle};
use dukui_text::{Laid, Numerals, TextStyle};
use dukui_tokens::Token;

use super::{GraphWords, Lanes, RowLanes, Strand, sentences};
use crate::Text;
use crate::access::{self, Action, Role, State};
use crate::command::{Commands, Uses};
use crate::controls::look::{Shown, data_color, same_act};
use crate::element::{Act, Element, ElementKind, IntoElement, Kind, MadeAt};
use crate::format;
use crate::render::Painter;
use crate::style::Scheme;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, PaintCx,
    PointerButton, PointerPhase, UpdateCx,
};
use crate::window_tree::env::{Direction, Under};

/// How wide a lane is. Text size scales it with everything else.
const LANE: f64 = 15.0;

/// The room at the end for the lanes that run together, and their number.
const EDGE: f64 = 54.0;

/// How far into that room the middle of the two thin lines is that stand for
/// those lanes, as far as a point there needs to stay clear of the last
/// lane's, how far each is from it, and where the number begins, past a point.
const BUNDLE: f64 = 8.0;
const APART: f64 = 2.5;
const NUMBER: f64 = 20.0;

/// How thick those two are.
const THIN_LINE: f64 = 1.0;

/// How thick a line is, and the chosen one.
const LINE: f64 = 2.0;
const LIT_LINE: f64 = 3.0;

/// How much of the other lines' color shows while one is lit.
const QUIET: f32 = 0.45;

/// The point's radius, that of the ring around the one the person is on, and
/// half the side of a square that opens.
const POINT: f64 = 4.5;
const RING: f64 = 7.0;
const SQUARE: f64 = 6.5;

/// The radius of a bend.
const BEND: f64 = 8.0;

/// How far from the square's middle a press still reaches it.
const REACH: f64 = 10.0;

/// The lanes drawn at most, where the view does not say.
const MOST: usize = 12;

/// What kind of point a row has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mark {
    /// Filled, or hollow for a merge.
    Done,
    Pending,
    Current,
}

#[derive(Clone)]
struct Spec {
    piece: Option<RowLanes>,
    widest: usize,
    most: usize,
    always: Vec<usize>,
    lit: Option<u32>,
    mark: Mark,
    /// Whether what the square opens is open, and the command for a press.
    fold: Option<(bool, Act)>,
}

impl Spec {
    fn same(&self, other: &Spec) -> bool {
        let fold = match (&self.fold, &other.fold) {
            (Some((open, act)), Some((other_open, other_act))) => {
                open == other_open && same_act(act, other_act)
            }
            (None, None) => true,
            _ => false,
        };
        fold && self.piece == other.piece
            && self.widest == other.widest
            && self.most == other.most
            && self.always == other.always
            && self.lit == other.lit
            && self.mark == other.mark
    }

    /// What the reader hears of the piece.
    fn words(&self) -> Option<Text> {
        let said = GraphWords::of(self.piece.as_ref()?).text();
        Some(match self.mark {
            Mark::Done => said,
            Mark::Pending => sentences(Text::message("dukui-graph-pending"), said),
            Mark::Current => sentences(Text::message("dukui-graph-current"), said),
        })
    }
}

/// One row's piece of a graph, as [`graph_cell`] makes it.
pub struct GraphCell<C> {
    spec: Spec,
    /// Where the app's code made it.
    made: MadeAt,
    _commands: PhantomData<fn() -> C>,
}

/// The piece of the row `row` of `lanes`. A row that is not known yet keeps
/// the graph's room and draws nothing.
///
/// ```
/// # use dukui::prelude::*;
/// # use dukui::graph::{Lanes, graph_cell};
/// # fn row(lanes: &Lanes, number: usize, subject: Text) -> Element<()> {
/// row![graph_cell(lanes, number), text(subject)].into_element()
/// # }
/// ```
#[must_use]
#[track_caller]
pub fn graph_cell<C>(lanes: &Lanes, row: usize) -> GraphCell<C> {
    graph_cell_of(lanes.row(row), lanes.widest())
}

/// A row's `piece` of a graph whose lanes the app works out itself, as where
/// rows fold into one or there are more of them than [`Lanes`] should hold.
/// `widest` is how many lanes the widest of the view's rows has, the same for
/// every row. A piece that is not known yet keeps the graph's room and draws
/// nothing.
///
/// ```
/// # use dukui::prelude::*;
/// # use dukui::graph::{RowLanes, graph_cell_of};
/// # fn row(piece: Option<RowLanes>, subject: Text) -> Element<()> {
/// row![graph_cell_of(piece, 3), text(subject)].into_element()
/// # }
/// ```
#[must_use]
#[track_caller]
pub fn graph_cell_of<C>(piece: Option<RowLanes>, widest: usize) -> GraphCell<C> {
    let spec = Spec {
        piece,
        widest,
        most: MOST,
        always: Vec::new(),
        lit: None,
        mark: Mark::Done,
        fold: None,
    };
    GraphCell { spec, made: MadeAt::here(), _commands: PhantomData }
}

impl<C> GraphCell<C> {
    /// Draws `count` lanes side by side at most, and the rest run together
    /// at the edge with their number. Fewer are drawn where the width does
    /// not allow that many.
    #[must_use]
    pub fn most(mut self, count: usize) -> GraphCell<C> {
        self.spec.most = count.max(1);
        self
    }

    /// Lanes that are among those drawn however far out they are: the
    /// chosen row's, and that of the branch the person is on.
    #[must_use]
    pub fn always(mut self, lanes: impl IntoIterator<Item = usize>) -> GraphCell<C> {
        self.spec.always = lanes.into_iter().collect();
        self.spec.always.sort_unstable();
        self.spec.always.dedup();
        self
    }

    /// Draws the line numbered `line` ([`RowLanes::line`]) brighter and the
    /// others quieter, as while it is dragged.
    #[must_use]
    pub fn lit(mut self, line: Option<u32>) -> GraphCell<C> {
        self.spec.lit = line;
        self
    }

    /// A dashed point: what is not done yet.
    #[must_use]
    pub fn pending(mut self) -> GraphCell<C> {
        self.spec.mark = Mark::Pending;
        self
    }

    /// A ring around the point: the row the person is on.
    #[must_use]
    pub fn current(mut self) -> GraphCell<C> {
        self.spec.mark = Mark::Current;
        self
    }

    /// A square for a point, with a minus while `open` and else a plus,
    /// which sends `command` when pressed. On the row of a list or a table
    /// that holds it, Right and Left send it too, and so does the screen
    /// reader, which hears of the row whether it is open. The branches of a
    /// tree open and close by themselves, so there `command` is the one that
    /// the tree sends.
    #[must_use]
    pub fn fold<G: Commands>(mut self, open: bool, command: G) -> GraphCell<C>
    where
        C: Uses<G>,
    {
        self.spec.fold = Some((open, Act::new(Rc::new(command), C::route())));
        self
    }
}

impl<C> IntoElement<C> for GraphCell<C> {
    fn into_element(self) -> Element<C> {
        // The words beside it give way first: with less room than the next
        // row's, its lanes would not meet those.
        Element::new(Kind::Widget(Rc::new(self.spec)), Vec::new(), false)
            .made(self.made)
            .shrink_priority(1)
    }
}

impl ElementKind for Spec {
    fn name(&self) -> &'static str {
        "graph_cell"
    }

    fn command(&self) -> Option<&Act> {
        self.fold.as_ref().map(|(_, act)| act)
    }

    fn build(&self, cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        let shown = self.fold.as_ref().map(|(_, act)| Shown::of(cx.env, act));
        Box::new(GraphWidget {
            spec: self.clone(),
            shown,
            columns: Columns::default(),
            count: None,
            pressed: false,
        })
    }
}

/// Where each lane stands.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Columns {
    /// How many lanes stand side by side.
    drawn: usize,
    /// Whether there are more, which run together at the edge.
    more: bool,
    /// The lanes from further out that take the last places.
    far: Vec<usize>,
}

impl Columns {
    /// The places of `widest` lanes in `drawn` columns, with `always` among
    /// them.
    pub(super) fn of(widest: usize, drawn: usize, always: &[usize]) -> Columns {
        let drawn = drawn.min(widest).max(1);
        let more = widest > drawn;
        let mut far: Vec<usize> = Vec::new();
        if more {
            // A lane that gives its place to one from further out may be
            // one that is to be drawn too.
            loop {
                let near = drawn.saturating_sub(far.len());
                let next: Vec<usize> =
                    always.iter().copied().filter(|lane| *lane >= near).take(drawn).collect();
                if next.len() == far.len() {
                    break;
                }
                far = next;
            }
        }
        Columns { drawn, more, far }
    }

    /// The column of `lane`, or `None` where it runs at the edge.
    pub(super) fn column(&self, lane: usize) -> Option<usize> {
        let near = self.drawn - self.far.len();
        match self.far.iter().position(|far| *far == lane) {
            Some(at) => Some(near + at),
            None => (lane < near).then_some(lane),
        }
    }

    fn width(&self) -> f64 {
        self.end() + if self.more { EDGE } else { 0.0 }
    }

    /// How far from the graph's start the middle of `lane` is.
    fn middle(&self, lane: usize) -> f64 {
        match self.column(lane) {
            Some(column) => (column as f64 + 0.5) * LANE,
            None => self.end() + BUNDLE,
        }
    }

    /// Where the lanes end and the edge begins.
    fn end(&self) -> f64 {
        self.drawn as f64 * LANE
    }

    /// How many of the lines of `piece` run at the edge.
    pub(super) fn hidden(&self, piece: &RowLanes) -> usize {
        piece.passing.iter().filter(|strand| self.column(strand.lane).is_none()).count()
    }
}

struct GraphWidget {
    spec: Spec,
    /// What the window says of the square's command.
    shown: Option<Shown>,
    columns: Columns,
    /// The number of the lanes that run at the edge.
    count: Option<Arc<Laid>>,
    pressed: bool,
}

/// What one painting of a row's piece goes by.
struct Pen<'a, 'b> {
    cx: &'a PaintCx<'b>,
    bounds: Rect,
    top: f64,
    bottom: f64,
    /// The height of the point.
    middle: f64,
    lit: Option<u32>,
}

impl Pen<'_, '_> {
    /// `value` moved so that a line `width` wide around it covers whole
    /// device pixels.
    fn sharp(&self, value: f64, width: f64) -> f64 {
        let scale = self.cx.scale();
        let wide = (width * scale).round().max(1.0);
        ((value * scale - wide / 2.0).round() + wide / 2.0) / scale
    }

    /// The place in the window of a line `width` wide that is `along` from
    /// the graph's start.
    fn across(&self, along: f64, width: f64) -> f64 {
        let at = match self.cx.direction() {
            Direction::LeftToRight => self.bounds.left() + along,
            Direction::RightToLeft => self.bounds.right() - along,
        };
        self.sharp(at, width)
    }

    /// A color of the series, which keeps 3 to 1 with the ground.
    fn series(&self, color: u8) -> Color {
        let token = Token::Series(color);
        if self.cx.inherited.under == Under::Region {
            data_color(self.cx.color(token), self.cx.color(Token::Background))
        } else {
            self.cx.ink(token)
        }
    }

    fn line(&self, strand: &Strand) -> (Color, StrokeStyle) {
        let mut color = self.series(strand.color);
        let mut width = LINE;
        if let Some(lit) = self.lit {
            if strand.line == lit {
                width = LIT_LINE;
            } else if self.cx.inherited.scheme != Scheme::HighContrast {
                color = color.with_alpha(QUIET);
            }
        }
        let scale = self.cx.scale();
        let width = (width * scale).round().max(1.0) / scale;
        (color, StrokeStyle::new(width).cap(Cap::Butt))
    }

    /// A line from the point at `own`, out to `radius`, to the lane at
    /// `lane`, and along it to `end`: the top or the bottom of the row.
    fn branch(
        &self,
        painter: &mut Painter<'_>,
        strand: &Strand,
        (own, lane): (f64, f64),
        radius: f64,
        end: f64,
    ) {
        let (color, style) = self.line(strand);
        let down = (end - self.middle).signum();
        if (lane - own).abs() < 0.5 {
            let from = Point::new(own, self.middle + down * radius);
            painter.stroke(&Line::new(from, Point::new(own, end)), color, &style);
            return;
        }
        let toward = (lane - own).signum();
        let bend = BEND.min((lane - own).abs() - radius).min((end - self.middle).abs()).max(0.0);
        let mut path = Path::new();
        path.move_to(Point::new(own + toward * radius, self.middle));
        path.line_to(Point::new(lane - toward * bend, self.middle));
        path.quad_to(Point::new(lane, self.middle), Point::new(lane, self.middle + down * bend));
        path.line_to(Point::new(lane, end));
        painter.stroke(&path, color, &style);
    }
}

impl GraphWidget {
    /// The middle of the point from the graph's start.
    fn point(&self) -> f64 {
        self.spec.piece.as_ref().map_or(0.0, |piece| self.columns.middle(piece.lane))
    }

    fn radius(&self) -> f64 {
        match (&self.spec.fold, self.spec.mark) {
            (Some(_), _) => SQUARE,
            (None, Mark::Current) => RING,
            (None, _) => POINT,
        }
    }

    /// The lines that run together at the edge, as two thin ones. The line
    /// that is lit takes the place of the nearer one.
    fn paint_edge(&self, pen: &Pen<'_, '_>, painter: &mut Painter<'_>, piece: &RowLanes) {
        let hidden = |strands: &[Strand]| -> Vec<Strand> {
            let hidden = strands.iter().filter(|strand| self.columns.column(strand.lane).is_none());
            hidden.copied().collect()
        };
        let is_lit = |strand: &&Strand| Some(strand.line) == pen.lit;
        let edge = self.columns.end() + BUNDLE;
        let run = |painter: &mut Painter<'_>, strands: &[Strand], from: f64, to: f64| {
            let thin = || (pen.cx.ink(Token::Muted), StrokeStyle::new(THIN_LINE).cap(Cap::Butt));
            let lit = strands.iter().find(is_lit).map(|strand| (pen.line(strand), LINE));
            let (near, width) = lit.unwrap_or_else(|| (thin(), THIN_LINE));
            for (along, width, (color, style)) in
                [(edge - APART, width, near), (edge + APART, THIN_LINE, thin())]
            {
                let x = pen.across(along, width);
                painter.stroke(&Line::new(Point::new(x, from), Point::new(x, to)), color, &style);
            }
        };
        let passing = hidden(&piece.passing);
        // They stop at the row's own point where that is at the edge.
        let own = self.columns.column(piece.lane).is_none();
        if !own && !passing.is_empty() {
            run(painter, &passing, pen.top, pen.bottom);
        }
        for (ends, end) in [(&piece.incoming, pen.top), (&piece.outgoing, pen.bottom)] {
            let ends = hidden(ends);
            let half = end - pen.middle;
            let clear = if own { self.radius() } else { BEND };
            let from = pen.middle + half.signum() * clear.min(half.abs());
            if own {
                let all = [ends, passing.clone()].concat();
                if !all.is_empty() {
                    run(painter, &all, from, end);
                }
            } else if ends.iter().any(|strand| passing.is_empty() || is_lit(&strand)) {
                run(painter, &ends, from, end);
            }
        }
    }

    fn paint_point(&self, pen: &Pen<'_, '_>, painter: &mut Painter<'_>, piece: &RowLanes) {
        let strand = Strand { lane: piece.lane, color: piece.color, line: piece.line };
        let (color, _) = pen.line(&strand);
        let at = Point::new(pen.across(self.columns.middle(piece.lane), LINE), pen.middle);
        let style = StrokeStyle::new(LINE);
        if let Some((open, _)) = self.spec.fold {
            let usable = self.shown.as_ref().is_none_or(|shown| shown.available);
            let color = if usable { color } else { pen.cx.color(Token::Muted) };
            let side = 2.0 * SQUARE - 1.0;
            let square =
                Rect::new(Point::new(at.x - side / 2.0, at.y - side / 2.0), Size::new(side, side));
            painter.stroke(&RoundedRect::new(square, 3.0), color, &style);
            let sign = |dx: f64, dy: f64| {
                Line::new(Point::new(at.x - dx, at.y - dy), Point::new(at.x + dx, at.y + dy))
            };
            let mark = StrokeStyle::new(1.5);
            painter.stroke(&sign(3.0, 0.0), color, &mark);
            if !open {
                painter.stroke(&sign(0.0, 3.0), color, &mark);
            }
            return;
        }
        let merge = piece.parents > 1;
        match self.spec.mark {
            Mark::Pending => {
                let dashed = StrokeStyle::new(1.5).cap(Cap::Butt).dashes(&[3.0, 2.0]);
                painter.stroke(&Circle::new(at, POINT), color, &dashed);
            }
            Mark::Done if merge => {
                painter.stroke(&Circle::new(at, POINT - LINE / 2.0), color, &style);
            }
            Mark::Done => painter.fill(&Circle::new(at, POINT), color),
            Mark::Current => {
                painter.stroke(&Circle::new(at, RING - 0.75), color, &StrokeStyle::new(1.5));
                if merge {
                    painter.stroke(&Circle::new(at, 2.5), color, &StrokeStyle::new(1.5));
                } else {
                    painter.fill(&Circle::new(at, 3.5), color);
                }
            }
        }
    }

    /// Whether `at`, in the widget's own pixels, is on the square.
    fn on_square(&self, at: Point, size: Size, direction: Direction) -> bool {
        let along = match direction {
            Direction::LeftToRight => at.x,
            Direction::RightToLeft => size.width - at.x,
        };
        (along - self.point()).abs() <= REACH && (0.0..size.height).contains(&at.y)
    }

    fn usable(&self) -> bool {
        self.spec.fold.is_some() && self.shown.as_ref().is_some_and(|shown| shown.available)
    }
}

impl AnyWidget for GraphWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(next) = element.downcast_ref::<Spec>() else { return };
        let shown = next.fold.as_ref().map(|(_, act)| Shown::of(cx.env, act));
        let seen = |shown: &Option<Shown>| {
            shown.as_ref().map(|shown| (shown.available, shown.reason.clone()))
        };
        if next.same(&self.spec) && seen(&shown) == seen(&self.shown) {
            return;
        }
        self.spec = next.clone();
        self.shown = shown;
        cx.relayout();
        cx.repaint();
        cx.accessibility_changed();
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        #[cfg(all(test, feature = "testing"))]
        super::counted::note(|counts| counts.laid_out += 1);
        let own = self.spec.piece.as_ref().map_or(0, |piece| piece.lane + 1);
        let widest = self.spec.widest.max(own);
        let mut columns = Columns::of(widest, self.spec.most, &self.spec.always);
        if columns.width() > room.max.width {
            let fit = ((room.max.width - EDGE) / LANE).floor().max(1.0);
            // Finite, and no more than the columns there were.
            columns = Columns::of(widest, fit as usize, &self.spec.always);
        }
        self.columns = columns;
        let hidden = self.spec.piece.as_ref().map_or(0, |piece| self.columns.hidden(piece));
        self.count = (hidden > 0).then(|| {
            let words = Text::message("dukui-graph-more").arg("count", format::number(hidden));
            let words = cx.env().text(&words);
            let style = TextStyle::body().size(11.0).numerals(Numerals::Tabular);
            cx.line(&words, &style, None)
        });
        // Where not even one lane and the edge have room, the two lines say
        // that there are more, and no number goes over what is beside them.
        let number_end = |count: &Arc<Laid>| self.columns.end() + NUMBER + count.size().width;
        self.count = self.count.take().filter(|count| number_end(count) <= room.max.width);
        let row = cx.token_size("control-size.row");
        room.fit(Size::new(self.columns.width(), row.max(room.min.height)))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        #[cfg(all(test, feature = "testing"))]
        super::counted::note(|counts| counts.painted += 1);
        let Some(piece) = &self.spec.piece else { return };
        let bounds = cx.bounds();
        let (top, bottom) = cx.inherited.row_extent.unwrap_or((bounds.top(), bounds.bottom()));
        let scale = cx.scale();
        // Rows meet on a device pixel, so that their lines do.
        let whole = |value: f64| (value * scale).round() / scale;
        let mut pen = Pen {
            cx,
            bounds,
            top: whole(top.min(bounds.top())),
            bottom: whole(bottom.max(bounds.bottom())),
            middle: 0.0,
            lit: self.spec.lit,
        };
        pen.middle = pen.sharp(bounds.center().y, LINE);
        let own = pen.across(self.columns.middle(piece.lane), LINE);
        for strand in &piece.passing {
            if self.columns.column(strand.lane).is_some() {
                let x = pen.across(self.columns.middle(strand.lane), LINE);
                let (color, style) = pen.line(strand);
                let line = Line::new(Point::new(x, pen.top), Point::new(x, pen.bottom));
                painter.stroke(&line, color, &style);
            }
        }
        self.paint_edge(&pen, painter, piece);
        let radius = self.radius();
        let own_drawn = self.columns.column(piece.lane).is_some();
        for (strands, end) in [(&piece.incoming, pen.top), (&piece.outgoing, pen.bottom)] {
            // The lit line lies over those that come to the point with it.
            let is_lit = |strand: &&Strand| Some(strand.line) == pen.lit;
            let quiet = strands.iter().filter(|strand| !is_lit(strand));
            for strand in quiet.chain(strands.iter().filter(is_lit)) {
                let middle = self.columns.middle(strand.lane);
                if self.columns.column(strand.lane).is_some() {
                    let lane = pen.across(middle, LINE);
                    pen.branch(painter, strand, (own, lane), radius, end);
                } else if own_drawn {
                    let lane = pen.across(middle - APART, LINE);
                    let end = pen.middle + (end - pen.middle).signum() * BEND;
                    pen.branch(painter, strand, (own, lane), radius, end);
                }
            }
        }
        if piece.cut && !piece.outgoing.iter().any(|strand| strand.lane == piece.lane) {
            let color = pen.series(piece.color);
            let dashed = StrokeStyle::new(LINE).cap(Cap::Butt).dashes(&[2.0, 2.0]);
            let from = Point::new(own, pen.middle + radius);
            painter.stroke(&Line::new(from, Point::new(own, pen.bottom)), color, &dashed);
        }
        if let Some(count) = &self.count {
            let (size, along) = (count.size(), self.columns.end() + NUMBER);
            let left = match cx.direction() {
                Direction::LeftToRight => bounds.left() + along,
                Direction::RightToLeft => bounds.right() - along - size.width,
            };
            let at = Point::new(left, pen.middle - (size.height / 2.0).round());
            count.paint(painter, at, cx.ink(Token::Muted), Antialias::Gray);
        }
        self.paint_point(&pen, painter, piece);
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        let Some((open, act)) = &self.spec.fold else { return Handled::No };
        let acts = match event {
            Event::Action(Action::Expand) => !open,
            Event::Action(Action::Collapse) => *open,
            Event::Pointer(pointer)
                if pointer.button().is_none_or(|button| button == PointerButton::Primary) =>
            {
                let on = self.on_square(pointer.position(), cx.size(), pointer.direction());
                match pointer.phase() {
                    PointerPhase::Down if on => {
                        self.pressed = true;
                        false
                    }
                    PointerPhase::Up if self.pressed => {
                        self.pressed = false;
                        on
                    }
                    PointerPhase::Cancel | PointerPhase::Leave => {
                        self.pressed = false;
                        return Handled::No;
                    }
                    _ => return Handled::No,
                }
            }
            _ => return Handled::No,
        };
        if acts && self.usable() {
            cx.send(act.clone());
        }
        Handled::Yes
    }

    fn folds_row(&self) -> Option<bool> {
        self.spec.fold.as_ref().map(|(open, _)| *open)
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        // The square is the row's, which has the focus and the keys: it is no
        // control of its own, and a list's row says and does all of this.
        node.set_role(Role::Image);
        if let Some(words) = self.spec.words() {
            node.set_name(words);
        }
        let Some((open, _)) = self.spec.fold else { return };
        if open {
            node.set_state(State::Expanded);
        }
        let usable = self.usable();
        let reason = self.shown.as_ref().and_then(|shown| shown.reason.clone());
        if usable {
            node.add_action(if open { Action::Collapse } else { Action::Expand });
        } else if let Some(reason) = &reason {
            node.set_disabled(reason.clone());
        }
        node.set_fold(access::RowFold { open, usable, reason: reason.filter(|_| !usable) });
    }
}
