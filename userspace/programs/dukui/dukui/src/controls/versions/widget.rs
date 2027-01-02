// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The widget of two versions: what it keeps, and when what it shows is found
//! again.

use std::any::Any;
use std::collections::{BTreeMap, HashMap};
use std::ops::Range;
use std::rc::Rc;
use std::time::Duration;

use dukui_render::geometry::{Point, Rect, Size};

use super::cursor::Cursor;
use super::find::Found;
use super::lanes::{Lane, Needs, lanes};
use super::page::ShownRow;
use super::pointer::Drag;
use super::rows::{Form, Opened, RowKind, Rows};
use super::texts::{Texts, style};
use super::words::Words;
use super::{PastEnd, VersionsKind};
use crate::access;
use crate::collection::heights::Heights;
use crate::controls::field::find_bar::{self, FindBar};
use crate::controls::look::{Shown, same_act};
use crate::element::{Act, ElementKind, Node};
use crate::keep::{Kept, RowPlace};
use crate::layout::TRACK;
use crate::render::Painter;
use crate::standard::Standard;
use crate::versions::Side;
use crate::widget::clicks::Clicks;
use crate::widget::{
    AccessCx, AnyWidget, Constraints, Event, EventCx, Focus, Handled, InSight, KeyPhase, LayoutCx,
    PaintCx, TextInputState, UpdateCx,
};
use crate::window_tree::env::Env;
use crate::{CommandState, Text};

#[cfg(test)]
thread_local! {
    /// How many lines the views of this thread laid out, and in how many they
    /// looked for words, as of the last layout.
    pub(super) static WORK: std::cell::Cell<(usize, usize)> = const { std::cell::Cell::new((0, 0)) };
}

/// How many letters wide the text is where the room has no end.
const LETTERS: f64 = 80.0;

/// What the next layout brings into view.
#[derive(Clone, Debug)]
pub(super) enum Goal {
    /// The cursor, with as little scrolling as it takes.
    Cursor,
    /// A change, from its first row on.
    Rows(Range<usize>),
}

pub(super) struct VersionsWidget {
    pub(super) kind: VersionsKind,
    /// Whether the app can take ticks now, chosen lines, and the wish to go on
    /// from the first change and from the last.
    pub(super) can_tick: Shown,
    pub(super) can_choose: Shown,
    pub(super) can_go_on: [Shown; 2],
    pub(super) form: Form,
    pub(super) rows: Rows,
    pub(super) opened: BTreeMap<usize, Opened>,
    pub(super) heights: Heights,
    /// The notes under each row, by their places among the children.
    pub(super) notes: BTreeMap<usize, Vec<usize>>,
    /// How far under its row each note that was in view stands, and its size.
    pub(super) note_places: HashMap<usize, (f64, Size)>,
    pub(super) texts: Texts,
    pub(super) words: Words,
    pub(super) lanes: Vec<Lane>,
    /// How wide a digit is.
    pub(super) digit: f64,
    pub(super) size: Size,
    /// Where the rows show, in the widget.
    pub(super) view: Rect,
    /// Whether the rows scroll in the widget, and are not all there.
    pub(super) scrolls: bool,
    /// The first row in view, and how far it is scrolled out.
    pub(super) first: (usize, f64),
    /// How far the text of both sides is scrolled sideways, and how wide the
    /// widest line that was laid out is.
    pub(super) across: f64,
    pub(super) widest: f64,
    pub(super) shown: Vec<ShownRow>,
    pub(super) cursor: Cursor,
    /// Where the caret is, in the widget, when its row is in view.
    pub(super) caret: Option<Rect>,
    pub(super) goal: Option<Goal>,
    pub(super) drag: Option<Drag>,
    /// Where the pointer is, over something that can be pressed.
    pub(super) pointed: Option<Point>,
    pub(super) clicks: Clicks,
    pub(super) focused: bool,
    /// Whether what is selected is offered to a middle click.
    pub(super) offers: bool,
    /// Whether the rows are to be made anew in the next layout.
    pub(super) stale: bool,
    pub(super) find: Box<FindBar>,
    pub(super) found: Found,
}

/// The view scrolled, or the cursor went somewhere: the rows in view are found
/// again.
pub(super) fn moved(cx: &mut EventCx<'_>) {
    cx.relayout();
    cx.accessibility_changed();
}

/// What `env` says of the commands that `kind` sends.
fn states(kind: &VersionsKind, env: &Env) -> (Shown, Shown, [Shown; 2]) {
    let free = || Shown { available: true, reason: None };
    let of = |act: Option<Act>| act.map_or_else(free, |act| Shown::of(env, &act));
    let on = |end| of(kind.past_end_act(end));
    (of(kind.tick_act()), of(kind.choose_act()), [on(PastEnd::Previous), on(PastEnd::Next)])
}

impl VersionsWidget {
    /// Whether the keyboard is in the view and not in the find bar over it.
    pub(super) fn keyboard_in_text(&self) -> bool {
        self.focused && self.find.at.is_none()
    }

    pub(super) fn new(kind: VersionsKind, env: &Env) -> VersionsWidget {
        let (can_tick, can_choose, can_go_on) = states(&kind, env);
        VersionsWidget {
            can_tick,
            can_choose,
            can_go_on,
            form: Form { beside: false, whole: kind.whole, headed: kind.headings.is_some() },
            kind,
            rows: Rows::default(),
            opened: BTreeMap::new(),
            heights: Heights::new(0, 0.0),
            notes: BTreeMap::new(),
            note_places: HashMap::new(),
            texts: Texts::new(env),
            words: Words::default(),
            lanes: Vec::new(),
            digit: 0.0,
            size: Size::default(),
            view: Rect::default(),
            scrolls: false,
            first: (0, 0.0),
            across: 0.0,
            widest: 0.0,
            shown: Vec::new(),
            cursor: Cursor::new(),
            caret: None,
            goal: None,
            drag: None,
            pointed: None,
            clicks: Clicks::default(),
            focused: false,
            offers: false,
            stale: true,
            find: Box::new(FindBar::new(env)),
            found: Found::default(),
        }
    }

    /// The width of a line of text in letters, where long ones wrap.
    pub(super) fn wraps_at(&self) -> Option<f64> {
        self.kind.wrapped.then(|| (self.text_room() / self.digit.max(1.0)).max(1.0))
    }

    /// How much of a line's text shows across.
    pub(super) fn text_room(&self) -> f64 {
        let widths = self.lanes.iter().map(Lane::text_width);
        widths.fold(f64::INFINITY, f64::min).clamp(0.0, 1e9)
    }

    /// Finds the lanes for a view `width` wide, and how the text is laid out
    /// in them.
    fn find_lanes(&mut self, cx: &LayoutCx<'_>, width: f64) {
        self.digit = cx.line("0", &style(), None).size().width;
        let versions = &self.kind.versions;
        let needs = Needs {
            width,
            digit: self.digit,
            old_lines: versions.line_count(Side::Old),
            new_lines: versions.line_count(Side::New),
            boxes: self.kind.ticks.is_some(),
            beside: !self.kind.inline,
        };
        self.lanes = lanes(&needs);
        let form = Form {
            beside: self.lanes.len() > 1,
            whole: self.kind.whole,
            headed: self.kind.headings.is_some(),
        };
        let wrap = self.kind.wrapped.then(|| self.text_room().floor().max(1.0));
        let other = self.texts.set_format(cx.env(), wrap, cx.scale());
        if form != self.form || other || self.stale {
            self.form = form;
            self.make_rows(Side::New, self.cursor.side);
        }
    }

    /// Scrolls to what the person went to, as far as the heights are known.
    fn go_to_goal(&mut self, goal: &Goal) {
        let line = self.texts.line_height();
        let (rows, room) = match goal {
            Goal::Cursor => (self.cursor.row..self.cursor.row + 1, line),
            Goal::Rows(rows) => (rows.clone(), 3.0 * line),
        };
        let tall = self.view.height();
        let (top, bottom) = (self.heights.top(rows.start), self.heights.top(rows.end));
        let from = self.scrolled();
        // What is higher than the view shows from its start.
        let long = bottom - top + 2.0 * room > tall;
        if top - room < from || long {
            self.scroll_to(top - room.min(tall / 4.0));
        } else if bottom + room > from + tall {
            self.scroll_to(bottom + room - tall);
        }
    }

    /// Finds the caret, and with `follow` scrolls sideways to it. Returns
    /// whether it did.
    fn find_caret(&mut self, follow: bool) -> bool {
        self.caret = None;
        let mut slides = false;
        let Some((side, line)) = self.here() else { return false };
        let Some(shown) = self.shown.iter().find(|shown| shown.at == self.cursor.row) else {
            return false;
        };
        let top = shown.top;
        let caret = self.texts.caret(&self.kind.versions, (side, line), &self.cursor.editing);
        let lane = self.lanes[(self.lanes.len() - 1).min(side as usize)];
        if follow && !self.kind.wrapped {
            let margin = (4.0 * self.digit).min(lane.text_width() / 4.0);
            let (left, right) = (caret.left() - margin, caret.left() + margin);
            self.widest = self.widest.max(right);
            if left < self.across {
                slides = self.slide_to(left);
            } else if right > self.across + lane.text_width() {
                slides = self.slide_to(right - lane.text_width());
            }
        }
        let at = Point::new(lane.text + caret.left() - self.across, top + caret.top());
        self.caret = Some(Rect::new(at, caret.size));
        slides
    }
}

impl AnyWidget for VersionsWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<VersionsKind>() else { return };
        let (tick, choose, go_on) = states(kind, cx.env);
        let runs = tick != self.can_tick || choose != self.can_choose;
        let looks = kind.colors != self.kind.colors || !same_ticks(kind, &self.kind);
        (self.can_tick, self.can_choose, self.can_go_on) = (tick, choose, go_on);
        let other = !kind.versions.is(&self.kind.versions) && kind.versions != self.kind.versions;
        let form = kind.inline != self.kind.inline
            || kind.wrapped != self.kind.wrapped
            || kind.whole != self.kind.whole
            || kind.ticks.is_some() != self.kind.ticks.is_some()
            || kind.headings.is_some() != self.kind.headings.is_some();
        let notes = kind.notes != self.kind.notes;
        let headings = self.headings_differ(kind, cx.env);
        let name = kind.name != self.kind.name;
        let before = self.kind.versions.clone();
        self.kind = kind.clone();
        if other {
            self.kind.versions = before;
            self.take_versions(&kind.versions);
        }
        self.stale |= notes || form;
        if other || form || notes || headings || runs {
            cx.relayout();
        } else if looks {
            cx.repaint();
            cx.accessibility_changed();
        } else if name {
            cx.accessibility_changed();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        self.scrolls = room.max_height().is_finite();
        let bar = if self.scrolls { TRACK } else { 0.0 };
        let digit = cx.line("0", &style(), None).size().width;
        let most = if room.max_width().is_finite() { room.max_width() } else { LETTERS * digit };
        let width = (most - bar).max(1.0).floor();
        self.find_lanes(cx, width);
        self.refresh_finds();
        self.size.width = room.fit(Size::new(most, 0.0)).width;
        find_bar::lay_out(self, cx);
        let top = self.find.height();
        let tall = if self.scrolls { room.max_height() - top } else { f64::INFINITY };
        let goal = self.goal.take();
        // A bar across comes and goes with what is in view, and takes room.
        for _ in 0..2 {
            let under = if self.bar(false).is_some() { TRACK } else { 0.0 };
            let size = Size::new(width, (tall - under).max(1.0));
            self.view = Rect::new(Point::new(0.0, top), size);
            if let Some(goal) = goal.as_ref().filter(|_| self.scrolls) {
                self.go_to_goal(goal);
            }
            self.fill(cx);
            self.widest = self.texts.width(&self.kind.versions).max(self.widest);
            self.slide_to(self.across);
            if self.bar(false).is_some() == (under > 0.0) {
                break;
            }
        }
        if self.find_caret(goal.is_some()) {
            self.fill(cx);
        }
        let height = if self.scrolls { tall } else { self.heights.total() };
        self.size = room.fit(Size::new(most, top + height));
        self.view.size.height = self.view.height().min((self.size.height - top).max(0.0));
        self.carry_on();
        self.place_notes(cx);
        #[cfg(test)]
        WORK.set((self.texts.laid_out(), self.words.looked_in()));
        self.size
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        self.draw(cx, painter);
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        if !matches!(event, Event::Focus(_))
            && let Some(handled) = find_bar::event(self, cx, event)
        {
            return handled;
        }
        match event {
            Event::Scroll(scroll) => self.scroll(cx, scroll),
            Event::Pointer(pointer) => self.pointer(cx, pointer),
            Event::Key(key) if matches!(key.phase(), KeyPhase::Down | KeyPhase::Repeat) => {
                self.key(cx, key)
            }
            Event::Standard(standard) => self.run(cx, *standard),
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

    fn keeps_tab(&self) -> bool {
        self.find.at.is_some()
    }

    fn text_input(&self) -> Option<TextInputState> {
        self.find.text_input()
    }

    fn standards(&self) -> Vec<(Standard, CommandState)> {
        let mut standards = find_bar::standards(&self.find);
        if self.find.at.is_none() {
            standards.extend(self.standard_states());
        }
        standards
    }

    fn shows_at(&self, _child: usize, at: Point) -> bool {
        // A note that is scrolled under the find bar is not pressed there.
        self.view.contains(at)
    }

    fn wants_window(&self) -> bool {
        true
    }

    fn due(&self) -> Option<Duration> {
        [self.drag_due(), self.find_due()].into_iter().flatten().min()
    }

    fn tick(&mut self, now: Duration) -> bool {
        let scrolls = self.drag_on(now);
        self.find_tick(now) || scrolls
    }

    fn take_said(&mut self) -> Vec<Text> {
        self.find.take_said()
    }

    fn take_in_sight(&mut self) -> Option<InSight> {
        self.went_to()
    }

    fn part_card(&self, on_card: bool) -> Option<(Rc<Node>, Rect)> {
        self.find.resting_card(on_card)
    }

    fn accessibility(&self, cx: &AccessCx, node: &mut access::Node) {
        self.tell(cx, node);
    }

    fn kept(&self) -> Option<Kept> {
        let row = i64::try_from(self.first.0).ok().filter(|_| self.scrolls)?;
        Some(Kept { rows: Some(RowPlace { row, into: self.first.1 }), ..Kept::default() })
    }

    fn take_kept(&mut self, kept: &Kept) {
        let Some(place) = kept.rows else { return };
        // The first layout has the row where there are fewer.
        let row = usize::try_from(place.row).unwrap_or(0);
        self.first = (row, if place.into.is_finite() { place.into.max(0.0) } else { 0.0 });
    }

    fn inspect(&self) -> Vec<(&'static str, String)> {
        let shown = self.shown.first().map_or(0, |first| first.at);
        vec![
            ("parts", self.kind.versions.parts().len().to_string()),
            ("lanes", self.lanes.len().to_string()),
            ("shown rows", format!("{shown}.. ({}) of {}", self.shown.len(), self.rows.len())),
        ]
    }
}

/// Whether two views tick the same lines and say the same of them.
fn same_ticks(one: &VersionsKind, other: &VersionsKind) -> bool {
    match (&one.ticks, &other.ticks) {
        (Some(one), Some(other)) => one.lines == other.lines && one.words == other.words,
        (None, None) => true,
        _ => false,
    }
}

impl VersionsWidget {
    /// Whether `kind` has other headings for the parts in view, or ones whose
    /// commands can run where they could not.
    fn headings_differ(&self, kind: &VersionsKind, env: &Env) -> bool {
        let Some(make) = &kind.headings else { return false };
        self.shown.iter().any(|shown| {
            let (RowKind::Heading(part), Some(heading)) = (shown.row.kind, &shown.heading) else {
                return false;
            };
            let Some(part) = kind.versions.parts().get(part) else { return true };
            let now = make(part);
            let same = match (&now.act, &heading.act) {
                (Some(now), Some(before)) => {
                    let button = shown.controls.last();
                    same_act(now, before)
                        && button.is_some_and(|button| button.state == Shown::of(env, now))
                }
                (None, None) => true,
                _ => false,
            };
            !same || now.words != heading.words
        })
    }
}
