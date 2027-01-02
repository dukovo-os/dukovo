// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The two sides of a merge, beside each other or in one lane where there is
//! no room for two: one widget that draws its lines itself and scrolls both as
//! one.
//!
//! The element has two children, what the app shows at the head of each side.
//! Every row is a line high, so that what is where follows from a row's number
//! ([`rows::Rows`]) and how far the rows are scrolled. A layout finds the rows
//! in view once, into `shown`; `paint` draws them, `reader` tells of them,
//! `pointer` finds what is under a point, and `keys` moves through them, in
//! view or not. `ruler` has the places of the whole text along one strip.
//!
//! The widget keeps how far it is scrolled and which lines are picked. Which
//! are ticked, and at which place the person is, is in the draft.

mod keys;
mod lanes;
mod paint;
mod pointer;
mod reader;
mod rows;
mod ruler;
mod view;

use std::any::Any;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use dukui_render::geometry::{Point, Rect, Size};
use dukui_text::Laid;

use self::lanes::{Lane, lanes};
use self::pointer::Drag;
use self::rows::{Row, Rows};
use self::ruler::RULER;
use super::Sends;
use super::link::{End, Link, Top};
use crate::CommandState;
use crate::Text;
use crate::access;
use crate::controls::field::Decorations;
use crate::controls::look::Shown;
use crate::controls::versions::texts::{LaidLine, Texts, style};
use crate::controls::versions::words::Words;
use crate::element::{Act, ElementKind};
use crate::keep::{Kept, RowPlace};
use crate::layout::TRACK;
use crate::merging::{MergeDraft, MergeEdit, Side};
use crate::render::Painter;
use crate::standard::Standard;
use crate::versions::Side as Version;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Focus, Handled, KeyPhase, LayoutCx,
    PaintCx, UpdateCx,
};
use crate::window_tree::env::Env;

#[cfg(test)]
thread_local! {
    /// How many lines the views of this thread laid out, as of the last layout.
    pub(super) static LAID_OUT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How many lines high the view is where the room has no end.
const LINES: f64 = 12.0;

/// How many letters wide it is there.
const LETTERS: f64 = 100.0;

/// The height of the edge over a head in its side's color.
const EDGE: f64 = 3.0;

/// The room around a head.
const HEAD_PAD: f64 = 8.0;

/// How wide the sign of a side is, beside its head and its lines.
pub(super) const SIGN: f64 = 10.0;

/// The lines of both sides, as [`merge_editor`](crate::merge_editor) shows
/// them.
#[derive(Clone)]
pub(super) struct SidesKind {
    pub(super) draft: MergeDraft,
    /// What the one side and the other are called.
    pub(super) names: [Text; 2],
    pub(super) colors: [Option<Decorations>; 2],
    pub(super) sends: Sends,
    pub(super) link: Link,
}

impl ElementKind for SidesKind {
    fn name(&self) -> &'static str {
        "merge_sides"
    }

    fn sends(&self) -> Vec<Act> {
        vec![(self.sends)(MergeEdit::show_before(false))]
    }

    fn build(&self, cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(SidesWidget::new(self.clone(), cx.env))
    }
}

/// What the next layout brings into view.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Goal {
    Row(usize),
    Region(usize),
    /// The line that the result shows first is to be the first here too.
    Top(Top),
}

/// The lines that the keyboard is at, in one side.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Cursor {
    side: Side,
    row: usize,
    /// Where picking several lines began.
    from: usize,
}

impl Cursor {
    fn picked(&self) -> Range<usize> {
        self.row.min(self.from)..self.row.max(self.from) + 1
    }
}

/// A line of text in view.
struct Cell {
    lane: usize,
    side: Side,
    line: usize,
    /// Whether the side changed it, or it is from before and a side did.
    changed: bool,
    words: Rc<[Range<usize>]>,
    laid: LaidLine,
}

/// A row in view.
struct ShownRow {
    at: usize,
    row: Row,
    /// Where it begins, in the widget.
    top: f64,
    cells: Vec<Cell>,
    /// The words of a row that stands over others.
    words: Option<Arc<Laid>>,
}

struct SidesWidget {
    kind: SidesKind,
    /// Whether the app can take an answer now.
    can: Shown,
    rows: Rows,
    texts: [Texts; 2],
    words: [Words; 2],
    lanes: Vec<Lane>,
    size: Size,
    /// Where each side's head is, in the widget.
    heads: [Rect; 2],
    /// Where the rows show, in the widget.
    view: Rect,
    scroll: f64,
    /// How far the text of both sides is scrolled sideways, and how wide the
    /// widest line that was laid out is.
    across: f64,
    widest: f64,
    shown: Vec<ShownRow>,
    cursor: Cursor,
    goal: Option<Goal>,
    drag: Option<Drag>,
    /// Where the pointer is.
    pointed: Option<Point>,
    focused: bool,
    /// Whether the rows are to be made anew in the next layout.
    stale: bool,
}

/// The name of a side among two, as an index.
fn index(side: Side) -> usize {
    usize::from(side == Side::Other)
}

/// Where the lines of `side` are: in which comparison with the text before, and
/// in which of its two texts.
fn version(side: Side) -> (Side, Version) {
    match side {
        Side::Base => (Side::One, Version::Old),
        side => (side, Version::New),
    }
}

/// The view scrolled, or the lines that are picked are others.
fn moved(cx: &mut EventCx<'_>) {
    cx.relayout();
    cx.accessibility_changed();
}

impl SidesWidget {
    fn new(kind: SidesKind, env: &Env) -> SidesWidget {
        let goal = kind.draft.at().map(Goal::Region);
        SidesWidget {
            can: Shown::of(env, &(kind.sends)(MergeEdit::show_before(false))),
            kind,
            rows: Rows::default(),
            texts: [Texts::new(env), Texts::new(env)],
            words: [Words::default(), Words::default()],
            lanes: Vec::new(),
            size: Size::default(),
            heads: [Rect::default(); 2],
            view: Rect::default(),
            scroll: 0.0,
            across: 0.0,
            widest: 0.0,
            shown: Vec::new(),
            cursor: Cursor { side: Side::One, row: 0, from: 0 },
            goal,
            drag: None,
            pointed: None,
            focused: false,
            stale: true,
        }
    }

    fn draft(&self) -> &MergeDraft {
        &self.kind.draft
    }

    fn row(&self, at: usize) -> Row {
        self.rows.row(&self.kind.draft, at)
    }

    fn line_height(&self) -> f64 {
        self.texts[0].line_height().max(1.0)
    }

    /// The place that the person is at, with the rows of it.
    fn here(&self) -> Option<(usize, Range<usize>)> {
        self.draft().at().map(|region| (region, self.rows.of_region(region)))
    }

    /// Sends `edit`, or says why it cannot be.
    fn send(&self, cx: &mut EventCx<'_>, edit: MergeEdit) {
        if self.can.available {
            cx.send((self.kind.sends)(edit));
        } else if let Some(reason) = &self.can.reason {
            cx.announce(reason.clone());
        }
    }

    /// What a side is called.
    fn name(&self, side: Side) -> Text {
        match side {
            Side::Base => Text::message("dukui-merge-before"),
            side => self.kind.names[index(side)].clone(),
        }
    }

    /// The words of a row that stands over others.
    fn row_name(&self, region: usize, of: Side) -> Text {
        match of {
            Side::Base if self.draft().regions()[region].lines.base.is_empty() => {
                Text::message("dukui-merge-nothing-before")
            }
            Side::Base => Text::message("dukui-merge-was-before"),
            side if self.draft().regions()[region].lines.of(side).is_empty() => {
                Text::message("dukui-merge-has-nothing").arg("side", self.name(side))
            }
            side => self.name(side),
        }
    }
}

impl AnyWidget for SidesWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<SidesKind>() else { return };
        let can = Shown::of(cx.env, &(kind.sends)(MergeEdit::show_before(false)));
        let runs = can.available != self.can.available;
        self.can = can;
        let before = std::mem::replace(&mut self.kind, kind.clone());
        let named = before.names != self.kind.names;
        let recolored = before.colors != self.kind.colors;
        if before.draft.is(&self.kind.draft) && !named && !recolored && !runs {
            return;
        }
        let of_another = !before.draft.is_of(&self.kind.draft);
        if of_another {
            self.texts.iter_mut().for_each(Texts::forget);
            self.words.iter_mut().for_each(Words::forget);
            self.rows = Rows::default();
            (self.scroll, self.across, self.widest) = (0.0, 0.0, 0.0);
            self.cursor = Cursor { row: 0, from: 0, ..self.cursor };
            self.drag = None;
        }
        let there = |draft: &MergeDraft| (draft.at(), draft.shows_before());
        let went = of_another || there(&before.draft) != there(&self.kind.draft);
        // A region that became a place shows otherwise in one lane.
        let regions = before.draft.regions() != self.kind.draft.regions();
        self.stale |= went || regions;
        if went && let Some(region) = self.draft().at() {
            self.goal = Some(Goal::Region(region));
        }
        cx.relayout();
        cx.accessibility_changed();
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let digit = cx.line("0", &style(), None).size().width;
        let bounded = room.max_width().is_finite();
        let most = if bounded { room.max_width() } else { LETTERS * digit };
        let width = (most - TRACK - RULER).max(1.0).floor();
        let lines = [Side::One, Side::Other]
            .map(|side| self.draft().changed(side).line_count(Version::New));
        self.lanes = lanes(width, digit, lines);
        for texts in &mut self.texts {
            texts.set_format(cx.env(), None, cx.scale());
        }
        let beside = self.lanes.len() > 1;
        if self.stale || beside != self.rows.beside() {
            self.make_rows(beside);
            // Who goes to another place works on with the keyboard there.
            if let Some(Goal::Region(region)) = self.goal
                && self.rows.len() > 0
                && self.row(self.cursor.row).region() != region
            {
                self.begin_at(region);
            }
            if self.goal.is_none() && self.focused {
                self.goal = Some(Goal::Row(self.cursor.row));
            }
        }
        let top = self.place_heads(cx, (width, most));
        let wanted = top + LINES * self.line_height();
        let tall = if room.max_height().is_finite() { room.max_height() } else { wanted };
        self.size = room.fit(Size::new(most, tall));
        let goal = self.goal.take();
        // A bar across comes and goes with what is in view, and takes room.
        for _ in 0..2 {
            let under = if self.bar(false).is_some() { TRACK } else { 0.0 };
            let high = (self.size.height - top - under).max(1.0);
            self.view = Rect::new(Point::new(0.0, top), Size::new(width, high));
            if let Some(goal) = goal {
                self.go_to_goal(goal);
            }
            self.scroll_to(self.scroll);
            self.fill(cx);
            for (side, texts) in [Side::One, Side::Other].into_iter().zip(&mut self.texts) {
                self.widest = self.widest.max(texts.width(self.kind.draft.changed(side)));
            }
            self.slide_to(self.across);
            if self.bar(false).is_some() == (under > 0.0) {
                break;
            }
        }
        #[cfg(test)]
        LAID_OUT.set(self.texts.iter().map(Texts::laid_out).sum());
        self.size
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        self.draw(cx, painter);
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        match event {
            Event::Scroll(scroll) => self.wheel(cx, scroll),
            Event::Pointer(pointer) => self.pointer(cx, pointer),
            Event::Key(key) if matches!(key.phase(), KeyPhase::Down | KeyPhase::Repeat) => {
                self.key(cx, key)
            }
            Event::Standard(Standard::Copy) => {
                self.copy(cx);
                Handled::Yes
            }
            Event::Action(action) => self.reader_asks(cx, action),
            Event::Focus(gained) => {
                self.focused = *gained;
                cx.repaint();
                cx.accessibility_changed();
                Handled::Yes
            }
            _ => Handled::No,
        }
    }

    fn focus(&self) -> Focus {
        Focus::Stop
    }

    fn standards(&self) -> Vec<(Standard, CommandState)> {
        vec![(Standard::Copy, CommandState::available())]
    }

    fn wants_window(&self) -> bool {
        true
    }

    fn due(&self) -> Option<Duration> {
        let follows = self.kind.link.leads(End::Sides).then_some(Duration::ZERO);
        [follows, self.drag_due()].into_iter().flatten().min()
    }

    fn tick(&mut self, now: Duration) -> bool {
        if let Some(top) = self.kind.link.follow(End::Sides) {
            self.goal = Some(Goal::Top(top));
            return true;
        }
        self.drag_on(now)
    }

    fn accessibility(&self, cx: &AccessCx, node: &mut access::Node) {
        self.tell(cx, node);
    }

    fn kept(&self) -> Option<Kept> {
        let row = (self.scroll / self.line_height()).floor();
        let into = self.scroll - row * self.line_height();
        Some(Kept { rows: Some(RowPlace { row: row as i64, into }), ..Kept::default() })
    }

    fn inspect(&self) -> Vec<(&'static str, String)> {
        let first = self.shown.first().map_or(0, |first| first.at);
        vec![
            ("places", self.draft().places().count().to_string()),
            ("lanes", self.lanes.len().to_string()),
            ("shown rows", format!("{first}.. ({}) of {}", self.shown.len(), self.rows.len())),
        ]
    }
}
