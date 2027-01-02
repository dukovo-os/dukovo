// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What every text control shares (section 14.6 of the design): one
//! `Editing`, the layouts of the text it edits, the caret and the
//! highlights as they were last laid out, how far the text is scrolled,
//! and the translation of the window's events into the editing core's
//! intents.
//!
//! The control owns its text and hands it in as a `Source` on every call;
//! the input never keeps a copy. An event that changes the text comes back
//! as [`Outcome::Changed`] for the control to make and send, and the
//! control then tells the input of the change with [`Input::made`], or of
//! a text made afresh with [`Input::replaced`]. The input lays out only
//! the paragraphs the editing core reaches and those in view and a screen
//! above and below (`Stacked`), so a key costs the same in a field as in a
//! document of millions of lines; those paragraphs are what it paints and
//! gives the screen reader. `events` holds what an event does and `draw`
//! what is drawn and read. When a caret or a selection is drawn in the wrong
//! place, start at `Input::settle`.

mod draw;
mod events;

use std::borrow::Cow;
use std::cell::RefCell;
use std::num::NonZeroU8;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use dukui_render::geometry::{Point, Rect, Size, Vector};
use dukui_text::edit::{
    Block, Changes, Editing, Intent, Layouts, Selection, ShownAs, Source, Splice, Stacked, Unit,
    is_break,
};
use dukui_text::{Direction, Laid, Options, TextAlign, TextStyle};

use super::super::look::text_options;
use super::frame::free_before;
use crate::keep::{ScrollPlace, TextPlace};
use crate::widget::{Content, LayoutCx, TextInputState};

pub(super) use draw::{Dress, Plain, cover};

/// How long after a press a second one on the same place is a double
/// click, in the microseconds of a pointer event's time.
const MULTI_CLICK: u64 = 500_000;

/// The most times the text above the view is laid out to find how tall it is.
/// Each pass lays out some of the paragraphs of one view's height, and a few
/// do.
const PASSES_MOST: usize = 16;

/// How far a second press may be from the first, in logical pixels.
const MULTI_CLICK_REACH: f64 = 4.0;

/// The most bytes of a paste a field takes: the size a text area's text
/// goes up to (section 14.6), and far more than a line can be read at. A
/// longer one, as of a whole file, would be shaped again on every key.
pub(super) const PASTE_MOST: usize = 64 * 1024;

/// The width of the caret, in logical pixels.
const CARET: f64 = 1.0;

/// The farthest a text comes back scrolled from a file, in logical pixels:
/// farther than any text reaches.
const FARTHEST: f64 = 1e12;

/// What a control lets the person do, which an event is read by.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Rules {
    /// Enter puts a line break in, and a paste keeps its breaks.
    pub(super) multiline: bool,
    /// Nothing the person types or pastes changes the text.
    pub(super) read_only: bool,
    /// The text is a secret: it is never copied, cut or offered as the
    /// primary selection.
    pub(super) secret: bool,
    /// The most characters (grapheme clusters) the text holds.
    pub(super) max_length: Option<usize>,
    /// The most bytes one paste puts in, where the text is a string that
    /// crosses whole on each change.
    pub(super) paste_most: Option<usize>,
}

/// What an event came to, for the control that owns the text.
#[derive(Debug, PartialEq)]
pub(super) enum Outcome {
    /// The event is no business of the text.
    Ignored,
    /// The event was taken, and left the text as it was.
    Handled,
    /// The event changes the text by these changes, which the control
    /// makes and sends.
    Changed(Changes),
    /// Enter in a one-line control.
    Submit,
    /// Escape.
    Cancel,
}

/// What a control says of a paste of which it took only the first part.
pub(super) const PASTE_CUT: &str = "dukui-field-paste-cut";

#[cfg(test)]
thread_local! {
    /// How many paragraphs the control that laid out the most has laid
    /// out, for tests of the work a key does.
    pub(super) static LAID_OUT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// A run of presses on one place: a click, a double click, a triple click.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Clicks {
    at: Point,
    time: u64,
    count: u8,
}

impl Clicks {
    /// Counts the press at `at` at `time`: 1, 2 or 3, and then 1 again.
    pub(crate) fn press(&mut self, at: Point, time: u64) -> u8 {
        let near = (at.x - self.at.x).abs() <= MULTI_CLICK_REACH
            && (at.y - self.at.y).abs() <= MULTI_CLICK_REACH;
        let soon = time.saturating_sub(self.time) <= MULTI_CLICK;
        self.count = if self.count > 0 && near && soon { self.count % 3 + 1 } else { 1 };
        self.at = at;
        self.time = time;
        self.count
    }
}

/// A line of the text in view, or a part of a long one, in the control.
pub(super) struct LineInView {
    /// Which line of the text it is, counted from 0.
    pub(super) number: usize,
    /// Its bytes, without the line break.
    pub(super) range: Range<usize>,
    /// Whether the line starts with it.
    pub(super) starts: bool,
    pub(super) top: f64,
    pub(super) height: f64,
    /// How tall the first of the lines it wraps to is.
    pub(super) line: f64,
    /// Its first baseline, from its top.
    pub(super) baseline: f64,
}

/// Where the words of some layouts start.
type Words = Vec<(Arc<Laid>, Rc<[usize]>)>;

/// The editing core and the layouts of one text control.
pub(super) struct Input {
    /// Whether its text reads from the left in every region, as a card's
    /// number or an address does.
    pub(super) left_to_right: bool,
    pub(super) editing: Editing,
    layouts: Stacked,
    /// How many columns there are from one tab stop to the next, for code,
    /// which reads left to right where nothing in a line says otherwise.
    code: Option<NonZeroU8>,
    /// Where the text box is in the control, in logical pixels from its
    /// top-left corner.
    view: Rect,
    /// The share of the box's free room that is left of a text narrower
    /// than the box: none of it for a left-to-right text at the start.
    free_before: f64,
    /// How far the text is scrolled in the box.
    scroll: Vector,
    /// The size of the text: the widest paragraph laid out, and the height
    /// of them all, those not laid out yet taken at one line each.
    size: Size,
    /// The paragraphs in view and a screen above and below, laid out:
    /// what is painted and given the screen reader, each with the bytes of
    /// the line break after it.
    band: Vec<(Block, usize)>,
    /// Where the words of the blocks the reader was last given start, so that
    /// a key finds those of the block it changed alone.
    words: RefCell<Words>,
    /// Where the first row in view starts, and how far below its top the
    /// view does.
    first: Option<(usize, f64)>,
    /// Where the line starts that the next layout brings to the top, and
    /// whether one did.
    goal: Option<(usize, bool)>,
    /// The primary cursor in the text's coordinates.
    caret: Rect,
    /// The selection's rectangles in the text's coordinates, of the part in
    /// view.
    highlights: Vec<Rect>,
    clicks: Clicks,
    /// Whether the last paste was longer than the control takes, and only
    /// its first part went in: the control says so under itself until the
    /// next edit.
    pub(super) cut: bool,
    /// Whether the pointer that pressed on the text still holds it.
    dragging: bool,
    /// Whether the selection is offered as the primary selection.
    offering: bool,
    /// The selections the primary selection was last offered or taken back
    /// for.
    offered_for: Vec<Selection>,
    /// Where a middle press landed, in the text's coordinates, until the
    /// primary selection it pastes comes: the caret moves there only then,
    /// so a middle press while middle-click paste is off moves nothing.
    middle: Option<Point>,
    /// The selection and the scroll of the window's last run, while the
    /// text is shorter than they reach, as before the app has read it, and
    /// nobody has moved them since.
    returning: Option<TextPlace>,
}

impl Input {
    /// An input for text in `style`, laid out once `lay_out` is called.
    pub(super) fn new(shaper: dukui_text::Shaper, style: TextStyle, scale: f64) -> Input {
        Input {
            left_to_right: false,
            editing: Editing::default(),
            layouts: Stacked::new(shaper, style, Options::default(), None, scale),
            code: None,
            view: Rect::default(),
            free_before: 0.0,
            scroll: Vector::new(0.0, 0.0),
            size: Size::default(),
            band: Vec::new(),
            words: RefCell::default(),
            first: None,
            goal: None,
            caret: Rect::default(),
            highlights: Vec::new(),
            clicks: Clicks::default(),
            cut: false,
            dragging: false,
            offering: false,
            offered_for: Vec::new(),
            middle: None,
            returning: None,
        }
    }

    /// The input for code: a line of any length is laid out in parts as it
    /// comes into view, tabs end at stops, wrapped lines keep their
    /// indentation, and it is laid out as `shown_as` gives it.
    pub(super) fn for_code(mut self, stops: NonZeroU8, shown_as: ShownAs) -> Input {
        self.layouts = self.layouts.in_parts().shown_as(shown_as);
        self.set_tab_stops(stops);
        self
    }

    /// Lays code out with `stops` columns from one tab stop to the next, at
    /// the next layout.
    pub(super) fn set_tab_stops(&mut self, stops: NonZeroU8) {
        self.code = Some(stops);
    }

    /// The options the text is laid out in.
    fn options(&self, cx: &LayoutCx<'_>) -> Options {
        let from_left = self.code.is_some() || self.left_to_right;
        let direction = if from_left { Direction::LeftToRight } else { cx.inherited.direction };
        Options { tab_stops: self.code, ..text_options(cx.env(), direction, &Options::default()) }
    }

    /// The selection and the scroll, for the window's next run.
    pub(super) fn place(&self) -> TextPlace {
        self.returning.unwrap_or_else(|| {
            let selection = self.editing.selections()[0];
            let byte = |offset: usize| i64::try_from(offset).unwrap_or(i64::MAX);
            TextPlace {
                anchor: byte(selection.anchor),
                cursor: byte(selection.head),
                scroll: ScrollPlace { across: self.scroll.x, down: self.scroll.y },
            }
        })
    }

    /// Has the next layout select and scroll as `place` says.
    pub(super) fn return_to(&mut self, place: TextPlace) {
        self.returning = Some(place);
    }

    /// Selects and scrolls as the last run left the text, each offset at
    /// the whole character at or before it.
    fn take_place(&mut self, source: &dyn Source, place: TextPlace) {
        let byte = |offset: i64| usize::try_from(offset.max(0)).unwrap_or(usize::MAX);
        let (anchor, cursor) = (byte(place.anchor), byte(place.cursor));
        self.editing.select(vec![Selection::new(anchor, cursor)], source);
        // The selection restored is not one the person made just now.
        self.offered_for = self.editing.selections().to_vec();
        // The layouts count lines from it before it is held to the text.
        let along = |at: f64| if at.is_finite() { at.clamp(0.0, FARTHEST) } else { 0.0 };
        self.scroll = Vector::new(along(place.scroll.across), along(place.scroll.down));
        if anchor.max(cursor) <= source.len() {
            self.returning = None;
        }
    }

    /// Lays `source` out in a box of `view` in the control, wrapped at its
    /// width when `wrap`, in the region's direction and language. A text on
    /// one line lies in the box as `align` says. The text
    /// scrolls to the caret when the box or the way the text is set
    /// differs from the last layout's; otherwise it stays where the person
    /// scrolled it.
    pub(super) fn lay_out(
        &mut self,
        cx: &LayoutCx<'_>,
        source: &dyn Source,
        view: Rect,
        wrap: bool,
        align: TextAlign,
    ) {
        let options = self.options(cx);
        // A line lies where the window's language starts, also one that is
        // itself read from the left. Code starts at the left everywhere.
        let from = if self.code.is_some() { options.direction } else { cx.inherited.direction };
        let free_before = if wrap { 0.0 } else { free_before(align, from) };
        let reformatted =
            self.layouts.set_format(options, wrap.then_some(view.width()), cx.scale());
        let moved = reformatted || view != self.view || free_before != self.free_before;
        // Code whose caret is out of sight keeps its first line in view
        // where it is: a log is read while it grows.
        let still = moved && self.code.is_some() && self.view.width() > 0.0 && !self.caret_shows();
        self.view = view;
        self.free_before = free_before;
        let goal = self.goal.as_mut().map(|(start, is_reached)| {
            *is_reached = true;
            (*start, 0.0)
        });
        if let Some(first) = goal.or(self.first.filter(|_| still)) {
            self.scroll_back_to(source, first);
        }
        self.settle(source, moved && !still && goal.is_none());
    }

    /// Has the next layout bring line `line`, counted from 0, to the top. The
    /// cursor stays where it is.
    pub(super) fn go_to_line(&mut self, source: &dyn Source, line: usize) {
        self.goal = Some((source.paragraph_start(line).unwrap_or(source.len()), false));
    }

    /// The layouts are done, of which one frame may take several in rooms of
    /// different widths. The text goes where the person scrolls it from here.
    pub(super) fn laid(&mut self) {
        self.goal = self.goal.filter(|(_, is_reached)| !is_reached);
    }

    /// Whether the next layout brings another line to the top.
    pub(super) fn is_going(&self) -> bool {
        self.goal.is_some()
    }

    /// Scrolls so that the view starts `from` below the top of the row that
    /// holds the byte `start`, however the text is laid out.
    fn scroll_back_to(&mut self, source: &dyn Source, (start, from): (usize, f64)) {
        let start = start.min(source.len());
        let splice = self.editing.splice();
        // Each paragraph laid out says more of how tall the others are taken
        // to be, so the row is looked for once the caret's and its own are.
        self.find_caret(source, &splice);
        let mut layouts = self.layouts.over(source, &splice);
        layouts.block(start, false);
        let block = layouts.block(start, false);
        let at = block.local(start);
        let row = block.laid.lines().iter().rfind(|row| row.range.start <= at);
        self.scroll.y = block.at.y + row.map_or(0.0, |row| row.top) + from;
    }

    /// Whether some of the caret is in view.
    fn caret_shows(&self) -> bool {
        self.caret.bottom() > self.scroll.y && self.caret.top() < self.scroll.y + self.view.height()
    }

    /// Hides the lines `lines`, counted from 0, in order and apart, from the
    /// next layout on.
    pub(super) fn hide(&mut self, lines: Vec<Range<usize>>) {
        self.layouts.hide(lines);
    }

    /// The size of the text, and how far it is scrolled.
    pub(super) fn size(&self) -> Size {
        self.size
    }

    pub(super) fn scroll(&self) -> Vector {
        self.scroll
    }

    /// Whether the last line shows whole.
    pub(super) fn at_end(&self) -> bool {
        self.scroll.y + self.view.height() + 1.0 >= self.size.height
    }

    /// Scrolls to `to`, held to the text. Returns whether it moved.
    pub(super) fn scroll_to(&mut self, source: &dyn Source, to: Vector) -> bool {
        let before = self.scroll;
        self.scroll = to;
        self.keep_scroll_in_text();
        if self.scroll == before {
            return false;
        }
        self.returning = None;
        let splice = self.editing.splice();
        self.fill(source, &splice);
        self.find_highlights(source, &splice);
        true
    }

    /// The line at the height of the view that goes from its top to its foot
    /// as the text is scrolled from its start to its end, counted from 0 and
    /// with how far in it in the fraction, and how many lines there are.
    pub(super) fn line_shown(&mut self, source: &dyn Source) -> (f64, f64) {
        let limit = self.size.height - self.view.height();
        let share = (self.scroll.y / limit.max(1.0)).clamp(0.0, 1.0);
        let y = self.scroll.y + share * self.view.height();
        let splice = self.editing.splice();
        let mut layouts = self.layouts.over(source, &splice);
        (layouts.place_at(y), layouts.count() as f64)
    }

    /// Whether the text is taller than the view.
    pub(super) fn is_taller(&self) -> bool {
        self.size.height > self.view.height()
    }

    /// Scrolls so that [`Input::line_shown`] is `line`. Returns whether the
    /// text moves.
    pub(super) fn show_line(&mut self, source: &dyn Source, line: f64) -> bool {
        let before = self.scroll;
        // What comes into view is measured, and says better where the line is.
        for _ in 0..2 {
            let splice = self.editing.splice();
            let y = self.layouts.over(source, &splice).height_at(line);
            let limit = (self.size.height - self.view.height()).max(0.0);
            let y = y / self.size.height.max(1.0) * limit;
            self.scroll_to(source, Vector::new(self.scroll.x, y));
        }
        self.scroll != before
    }

    /// Where the lines that show at `heights` of the text start.
    pub(super) fn starts_at(
        &mut self,
        source: &dyn Source,
        heights: impl Iterator<Item = f64>,
    ) -> Vec<usize> {
        let splice = self.editing.splice();
        let mut layouts = self.layouts.over(source, &splice);
        heights.map(|height| layouts.start_at(height)).collect()
    }

    /// The lines in view, from the top, where they are in the control. The
    /// parts a long line is laid out in are each one of them, side by side
    /// ones together.
    pub(super) fn lines_in_view(&self) -> impl Iterator<Item = LineInView> + '_ {
        let top = self.text_origin().y;
        let from = self.scroll.y + 0.5;
        let mut before = None;
        self.seen().filter(move |block| block.bottom() > from).filter_map(move |block| {
            let first = block.row().is_none() || before != Some(block.paragraph);
            before = Some(block.paragraph);
            first.then(|| LineInView {
                number: block.paragraph,
                range: block.row().cloned().unwrap_or_else(|| block.range.clone()),
                starts: block.starts_paragraph() || block.row().is_some(),
                top: top + block.at.y,
                height: block.bottom() - block.at.y,
                line: block.laid.lines().first().map_or(0.0, |line| line.height),
                baseline: block.laid.first_baseline(),
            })
        })
    }

    /// The height `source` takes laid out in a box as wide as `view`,
    /// wrapped. Paragraphs are laid out until they are `most` tall, which
    /// is all a box no taller than that shows; the rest count a line each.
    pub(super) fn height_for(
        &mut self,
        cx: &LayoutCx<'_>,
        source: &dyn Source,
        view: Rect,
        most: f64,
    ) -> f64 {
        let options = self.options(cx);
        self.layouts.set_format(options, Some(view.width()), cx.scale());
        let splice = self.editing.splice();
        let mut layouts = self.layouts.over(source, &splice);
        layouts.band(0.0..most, 0.0..view.width());
        layouts.size().height
    }

    /// Takes in `changes`, which the control made to its text, which
    /// `source` holds: the paragraphs they touched are laid out again, and the
    /// text scrolls to the caret.
    pub(super) fn made(&mut self, source: &dyn Source, changes: &Changes) {
        self.layouts.changed(source, changes);
        self.relay(source);
    }

    /// Takes in `changes`, one of several made to the text in turn, after
    /// which it is `source`; the control lays the text out once they are
    /// all in, with [`Input::relay`].
    pub(super) fn changed(&mut self, source: &dyn Source, changes: &Changes) {
        self.layouts.changed(source, changes);
    }

    /// Lays `source`, a text made afresh, out anew.
    pub(super) fn replaced(&mut self, source: &dyn Source) {
        self.cut = false;
        self.reshaped(source);
    }

    /// Lays `source` out anew: the text the person has been typing, shown
    /// otherwise.
    pub(super) fn reshaped(&mut self, source: &dyn Source) {
        self.layouts.forget();
        self.relay(source);
    }

    /// Lays `source` out again after an edit of the composition, the
    /// selection or the text, and scrolls to the caret.
    pub(super) fn relay(&mut self, source: &dyn Source) {
        self.settle(source, true);
    }

    /// Where the first line's baseline is, from the control's top.
    pub(super) fn baseline(&self) -> f64 {
        let first = match self.band.first() {
            Some((block, _)) if block.range.start == 0 => block.laid.first_baseline(),
            _ => self.layouts.line_baseline(),
        };
        self.view.top() - self.scroll.y + first
    }

    /// The box of the text in the control.
    pub(super) fn view(&self) -> Rect {
        self.view
    }

    /// Lays `source` out again and leaves the text where it is scrolled.
    pub(super) fn relay_still(&mut self, source: &dyn Source) {
        self.settle(source, false);
    }

    /// Finds the caret, scrolls so that it shows when `reveal`, lays out
    /// the paragraphs in view and a screen above and below, and finds the
    /// highlights in view.
    fn settle(&mut self, source: &dyn Source, mut reveal: bool) {
        // Before the first layout there is no box to scroll in.
        if let Some(place) = self.returning
            && self.view.width() > 0.0
        {
            self.take_place(source, place);
            reveal = false;
        }
        let splice = self.editing.splice();
        self.find_caret(source, &splice);
        if reveal {
            self.reveal_caret();
        }
        self.fill(source, &splice);
        // The paragraphs laid out in view may be taller than they were
        // taken to be, which moves the caret down.
        self.find_caret(source, &splice);
        if reveal && self.reveal_caret() {
            self.fill(source, &splice);
            self.find_caret(source, &splice);
        }
        self.find_highlights(source, &splice);
        #[cfg(test)]
        LAID_OUT.set(LAID_OUT.get().max(self.layouts.laid_out()));
    }

    /// Finds the caret, and the text's size with its paragraph laid out.
    fn find_caret(&mut self, source: &dyn Source, splice: &Splice) {
        let mut layouts = self.layouts.over(source, splice);
        self.caret = self.editing.caret(source, &mut layouts);
        self.size = layouts.size();
    }

    /// Scrolls so that the caret shows; whether the text moved.
    fn reveal_caret(&mut self) -> bool {
        let before = self.scroll;
        let (view_width, view_height) = (self.view.width(), self.view.height());
        let caret = self.caret;
        if caret.right() + CARET > self.scroll.x + view_width {
            self.scroll.x = caret.right() + CARET - view_width;
        }
        if caret.left() < self.scroll.x {
            self.scroll.x = caret.left();
        }
        if caret.bottom() > self.scroll.y + view_height {
            self.scroll.y = caret.bottom() - view_height;
        }
        if caret.top() < self.scroll.y {
            self.scroll.y = caret.top();
        }
        self.keep_scroll_in_text();
        self.scroll != before
    }

    /// Keeps the scroll within the text: no further than its end shows.
    fn keep_scroll_in_text(&mut self) {
        let (view_width, view_height) = (self.view.width(), self.view.height());
        self.scroll.x = self.scroll.x.clamp(0.0, (self.size.width + CARET - view_width).max(0.0));
        self.scroll.y = self.scroll.y.clamp(0.0, (self.size.height - view_height).max(0.0));
    }

    /// Lays out the paragraphs in view and a screen above and below. A
    /// paragraph above the view found taller or shorter than it was taken
    /// to be moves the text under it, so the scroll moves with it and the
    /// text in view stays still (section 13.4).
    fn fill(&mut self, source: &dyn Source, splice: &Splice) {
        let (width, height) = (self.view.width(), self.view.height());
        let across = |x: f64| x - width..x + 2.0 * width;
        let mut layouts = self.layouts.over(source, splice);
        let anchor = layouts.block_at(Point::new(self.scroll.x, self.scroll.y));
        let mut stood = anchor.at;
        for _ in 0..PASSES_MOST {
            // Taller paragraphs fill the height sooner than they were taken
            // to, and leave some below them that are not laid out.
            layouts.band(self.scroll.y - height..self.scroll.y, across(self.scroll.x));
            let stands = layouts.block(anchor.range.start, false).at;
            if stands == stood {
                break;
            }
            self.scroll.x += stands.x - stood.x;
            self.scroll.y += stands.y - stood.y;
            stood = stands;
        }
        let band = layouts
            .band(self.scroll.y - height..self.scroll.y + 2.0 * height, across(self.scroll.x));
        self.band = band
            .into_iter()
            .map(|block| {
                let gap = if block.ends_paragraph() { source.break_at(block.range.end) } else { 0 };
                (block, gap)
            })
            .collect();
        self.size = layouts.size();
        self.keep_scroll_in_text();
        let first = self.seen().next().map(|block| {
            let from = self.scroll.y - block.at.y;
            let row = block.laid.lines().iter().find(|row| from < row.top + row.height);
            row.map_or((block.range.start, from), |row| {
                (block.source(row.range.start), from - row.top)
            })
        });
        self.first = first;
    }

    /// Finds the selection's rectangles in view.
    fn find_highlights(&mut self, source: &dyn Source, splice: &Splice) {
        let down = self.scroll.y..self.scroll.y + self.view.height();
        let across = self.scroll.x..self.scroll.x + self.view.width();
        let mut layouts = self.layouts.over(source, splice);
        self.highlights = self.editing.highlights(&mut layouts, down, across);
    }

    /// Where the text's top-left corner is in the control: the box's, moved
    /// by the scroll, and by its share of the free room for a short line,
    /// which leaves the cursor its room at the right edge.
    fn text_origin(&self) -> Point {
        let free = (self.view.width() - self.size.width - CARET).max(0.0);
        let left = self.view.left() + free * self.free_before;
        Point::new(left - self.scroll.x, self.view.top() - self.scroll.y)
    }

    /// The text's coordinates of `at`, a place in the control.
    fn text_point(&self, at: Point) -> Point {
        let origin = self.text_origin();
        Point::new(at.x - origin.x, at.y - origin.y)
    }

    /// Where `at`, a place in the control, is in the text's coordinates,
    /// when the text's box holds it.
    pub(super) fn in_text(&self, at: Point) -> Option<Point> {
        self.in_view(at).then(|| self.text_point(at))
    }

    /// Whether `at`, a place in the control, is in the text's box.
    pub(super) fn in_view(&self, at: Point) -> bool {
        self.view.contains(at)
    }

    /// The primary cursor in the control, which the input method and the
    /// emoji picker open beside.
    fn caret_in_control(&self) -> Rect {
        self.in_control(self.caret)
    }

    /// The primary cursor's place in the control.
    pub(super) fn caret_place(&self) -> Rect {
        self.caret_in_control()
    }

    /// The byte of the source whose letter is at `at`, a place in the
    /// control, and the letter's place: none beside the text.
    pub(super) fn over(&self, at: Point) -> Option<(usize, Rect)> {
        if !self.in_view(at) {
            return None;
        }
        let point = self.text_point(at);
        let (offset, rect) = self.seen().find_map(|block| block.over(point))?;
        Some((offset, self.in_control(rect)))
    }

    /// The word around `at`, or what is there when no word is.
    pub(super) fn word_at(&mut self, source: &dyn Source, at: usize) -> Range<usize> {
        let mut probe = self.editing.clone();
        let splice = self.editing.splice();
        let mut layouts = self.layouts.over(source, &splice);
        probe.act(Intent::Select(Unit::Word, at), source, &mut layouts, Duration::ZERO);
        probe.selections()[0].range()
    }

    /// Where the bytes `range` show in the control: the part of them that
    /// `near`, a place in the control, is on, or `near` itself.
    pub(super) fn place_of(&self, range: &Range<usize>, near: Rect) -> Rect {
        let on = |rect: &Rect| {
            rect.top() < near.bottom()
                && near.top() < rect.bottom()
                && rect.left() <= near.right()
                && near.left() <= rect.right()
        };
        self.seen()
            .flat_map(|block| block.rects(range.clone()))
            .map(|rect| self.in_control(rect))
            .find(on)
            .unwrap_or(near)
    }

    /// `rect` of the text, in the control.
    fn in_control(&self, rect: Rect) -> Rect {
        let origin = self.text_origin();
        Rect::new(Point::new(rect.left() + origin.x, rect.top() + origin.y), rect.size)
    }

    /// What the focused control tells the input method.
    pub(super) fn text_input(
        &self,
        source: &dyn Source,
        content: Content,
        rules: Rules,
    ) -> TextInputState {
        let mut state = TextInputState::of(&self.editing, source, content, self.caret_in_control());
        state.multiline = rules.multiline;
        state
    }
}

/// `text` with each line break, and a carriage return and line feed
/// together, made a space: what a one-line control takes of a paste.
pub(super) fn on_one_line(text: &str) -> Cow<'_, str> {
    if !text.chars().any(is_break) {
        return Cow::Borrowed(text);
    }
    let mut one = String::with_capacity(text.len());
    let mut characters = text.chars().peekable();
    while let Some(character) = characters.next() {
        if character == '\r' && characters.peek() == Some(&'\n') {
            characters.next();
        }
        one.push(if is_break(character) { ' ' } else { character });
    }
    Cow::Owned(one)
}
