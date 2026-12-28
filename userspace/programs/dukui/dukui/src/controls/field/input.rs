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
//! gives the screen reader. When a key does something unexpected, start at
//! `key_intent` and `Input::event`; when a caret or a selection is drawn in
//! the wrong place, at `Input::settle`.

use std::borrow::Cow;
use std::ops::Range;
use std::sync::Arc;
use std::time::Duration;

use dukui_platform::{CursorShape, Key, Named};
use dukui_render::color::Color;
use dukui_render::geometry::{Point, Rect, Size, Vector};
use dukui_render::glyph::Antialias;
use dukui_text::edit::{
    Change, ChangeKind, Changes, Editing, Intent, Layouts, Motion, Selection, Source, Splice,
    Stacked, Unit, graphemes, is_break, word_starts,
};
use dukui_text::{Laid, Options, TextAlign, TextStyle};
use dukui_tokens::Token;

use super::super::look::{text_options, underline};
use super::frame::free_before;
use crate::access::{self, Action, TextRun};
use crate::clipboard::ClipboardData;
use crate::keep::{ScrollPlace, TextPlace};
use crate::render::Painter;
use crate::standard::Standard;
use crate::widget::{
    AccessCx, Content, Event, EventCx, KeyEvent, KeyPhase, LayoutCx, PaintCx, PointerButton,
    PointerEvent, PointerPhase, ScrollDelta, TextInputState,
};
use crate::{CommandState, Text};

/// How long after a press a second one on the same place is a double
/// click, in the microseconds of a pointer event's time.
const MULTI_CLICK: u64 = 500_000;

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

/// The whole characters of `text` in its first `most` bytes.
fn first_part(text: &str, most: usize) -> &str {
    if text.len() <= most {
        return text;
    }
    // Cut a little further on, so that the last cluster within `most` is
    // seen whole.
    let ends = graphemes(&text[..text.floor_char_boundary(most.saturating_add(64))]);
    &text[..ends[ends.partition_point(|end| *end <= most) - 1]]
}

/// A run of presses on one place: a click, a double click, a triple click.
#[derive(Clone, Copy, Debug, Default)]
struct Clicks {
    at: Point,
    time: u64,
    count: u8,
}

impl Clicks {
    /// Counts the press at `at` at `time`: 1, 2 or 3, and then 1 again.
    fn press(&mut self, at: Point, time: u64) -> u8 {
        let near = (at.x - self.at.x).abs() <= MULTI_CLICK_REACH
            && (at.y - self.at.y).abs() <= MULTI_CLICK_REACH;
        let soon = time.saturating_sub(self.time) <= MULTI_CLICK;
        self.count = if self.count > 0 && near && soon { self.count % 3 + 1 } else { 1 };
        self.at = at;
        self.time = time;
        self.count
    }
}

/// A paragraph laid out, with its range in the source and its top.
type Shown = (Range<usize>, Arc<Laid>, f64);

/// The editing core and the layouts of one text control.
pub(super) struct Input {
    pub(super) editing: Editing,
    layouts: Stacked,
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
    /// what is painted and given the screen reader.
    band: Vec<Shown>,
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
            editing: Editing::default(),
            layouts: Stacked::new(shaper, style, Options::default(), None, scale),
            view: Rect::default(),
            free_before: 0.0,
            scroll: Vector::new(0.0, 0.0),
            size: Size::default(),
            band: Vec::new(),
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
        let options = text_options(cx.env(), cx.inherited.direction, &Options::default());
        let reformatted =
            self.layouts.set_format(options, wrap.then_some(view.width()), cx.scale());
        let free_before = if wrap { 0.0 } else { free_before(align, cx.inherited.direction) };
        let moved = reformatted || view != self.view || free_before != self.free_before;
        self.view = view;
        self.free_before = free_before;
        self.settle(source, moved);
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
        let options = text_options(cx.env(), cx.inherited.direction, &Options::default());
        self.layouts.set_format(options, Some(view.width()), cx.scale());
        let splice = self.editing.splice();
        let mut layouts = self.layouts.over(source, &splice);
        layouts.band(0.0..most);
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
            Some((range, laid, _)) if range.start == 0 => laid.first_baseline(),
            _ => self.layouts.line_baseline(),
        };
        self.view.top() - self.scroll.y + first
    }

    /// The box of the text in the control.
    pub(super) fn view(&self) -> Rect {
        self.view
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
        let height = self.view.height();
        let mut layouts = self.layouts.over(source, splice);
        let anchor = layouts.paragraph_at(self.scroll.y);
        let (_, before) = layouts.laid(anchor.clone());
        layouts.band(self.scroll.y - height..self.scroll.y);
        let (_, after) = layouts.laid(anchor);
        self.scroll.y += after - before;
        self.band = layouts.band(self.scroll.y - height..self.scroll.y + 2.0 * height);
        self.size = layouts.size();
        self.keep_scroll_in_text();
    }

    /// Finds the selection's rectangles in view.
    fn find_highlights(&mut self, source: &dyn Source, splice: &Splice) {
        let within = self.scroll.y..self.scroll.y + self.view.height();
        let mut layouts = self.layouts.over(source, splice);
        self.highlights = self.editing.highlights(&mut layouts, within);
    }

    /// Scrolls the text by a wheel's or a touchpad's `scroll`, within the
    /// text: a field of one line, which has nowhere to go down, moves
    /// across with the wheel. Ignored when the text cannot move that way,
    /// so a scroll area around the control moves instead.
    fn scroll_by(
        &mut self,
        cx: &mut EventCx<'_>,
        source: &dyn Source,
        scroll: &ScrollDelta,
    ) -> Outcome {
        let mut delta = scroll.delta();
        if self.size.height <= self.view.height() && delta.x == 0.0 {
            delta = Vector::new(delta.y, 0.0);
        }
        let before = self.scroll;
        self.scroll = Vector::new(self.scroll.x + delta.x, self.scroll.y + delta.y);
        self.keep_scroll_in_text();
        if self.scroll == before {
            return Outcome::Ignored;
        }
        self.returning = None;
        let splice = self.editing.splice();
        self.fill(source, &splice);
        self.find_highlights(source, &splice);
        cx.repaint();
        cx.accessibility_changed();
        Outcome::Handled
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

    /// Whether `at`, a place in the control, is in the text's box.
    pub(super) fn in_view(&self, at: Point) -> bool {
        self.view.contains(at)
    }

    /// The primary cursor in the control, which the input method and the
    /// emoji picker open beside.
    fn caret_in_control(&self) -> Rect {
        let origin = self.text_origin();
        Rect::new(
            Point::new(self.caret.left() + origin.x, self.caret.top() + origin.y),
            self.caret.size,
        )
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

    // Events.

    /// What the text does with `event`, which the control has not taken
    /// itself. The control makes the changes of [`Outcome::Changed`].
    pub(super) fn event(
        &mut self,
        cx: &mut EventCx<'_>,
        event: &Event,
        source: &dyn Source,
        rules: Rules,
    ) -> Outcome {
        let mut cut = false;
        let outcome = self.take_event(cx, event, source, rules, &mut cut);
        if cut || matches!(outcome, Outcome::Changed(_)) {
            if cut {
                cx.announce(Text::message(PASTE_CUT));
            }
            if std::mem::replace(&mut self.cut, cut) != cut {
                cx.relayout();
            }
        }
        outcome
    }

    /// [`Input::event`], which says in `cut` whether only the first part of
    /// a paste went in.
    fn take_event(
        &mut self,
        cx: &mut EventCx<'_>,
        event: &Event,
        source: &dyn Source,
        rules: Rules,
        cut: &mut bool,
    ) -> Outcome {
        match event {
            // Nothing can be typed here, so the key is for whoever else has
            // something to do with it.
            Event::Text(_) if rules.read_only => Outcome::Ignored,
            Event::Text(text) => self.insert(cx, source, rules, text, Intent::Type),
            Event::Pasted(text) => {
                self.place_middle(cx, source, rules);
                let fits = rules.paste_most.map_or(&text[..], |most| first_part(text, most));
                *cut = fits.len() < text.len() && !rules.read_only;
                self.insert(cx, source, rules, fits, Intent::Paste)
            }
            Event::Commit(text) => {
                let kind = ChangeKind::InputMethod;
                self.insert(cx, source, rules, text, |text| Intent::Commit { text, kind })
            }
            Event::Compose(composition) => {
                self.edit(cx, source, rules, Intent::Compose(composition.clone()))
            }
            Event::DeleteAround(before, after) => {
                let intent = Intent::DeleteAround { before: *before, after: *after };
                self.edit(cx, source, rules, intent)
            }
            Event::Standard(standard) => self.standard(cx, source, rules, *standard),
            Event::Key(key) => self.key(cx, source, rules, key),
            Event::Pointer(pointer) => self.pointer(cx, source, rules, pointer),
            Event::Scroll(scroll) => self.scroll_by(cx, source, scroll),
            Event::Action(Action::SetSelection(bytes)) => {
                let (anchor, head) = (
                    self.source_offset(source, bytes.start),
                    self.source_offset(source, bytes.end),
                );
                self.select(cx, source, rules, vec![Selection::new(anchor, head)]);
                Outcome::Handled
            }
            _ => Outcome::Ignored,
        }
    }

    /// Puts the caret where a middle press landed, once the primary
    /// selection it asked for comes to be pasted there.
    pub(super) fn place_middle(&mut self, cx: &mut EventCx<'_>, source: &dyn Source, rules: Rules) {
        if let Some(at) = self.middle.take() {
            self.act(cx, source, rules, Intent::Place { at, extend: false });
        }
    }

    /// Types, pastes or commits `text`, as `intent` makes it, within the
    /// rules.
    fn insert(
        &mut self,
        cx: &mut EventCx<'_>,
        source: &dyn Source,
        rules: Rules,
        text: &str,
        intent: impl FnOnce(String) -> Intent,
    ) -> Outcome {
        if rules.read_only {
            return Outcome::Handled;
        }
        let one_line = if rules.multiline { Cow::Borrowed(text) } else { on_one_line(text) };
        let fitted = match rules.max_length {
            Some(most) => self.limited(source, &one_line, most),
            None => (&*one_line, false),
        };
        if fitted.1 {
            let most = rules.max_length.unwrap_or_default();
            cx.announce(Text::message("dukui-field-length-limit").arg("count", most as f64));
        }
        if fitted.0.is_empty() {
            return Outcome::Handled;
        }
        self.edit(cx, source, rules, intent(fitted.0.to_owned()))
    }

    /// The part of `text` that fits in a text of at most `most` characters
    /// once what is selected is replaced, and whether some did not.
    fn limited<'t>(&self, source: &dyn Source, text: &'t str, most: usize) -> (&'t str, bool) {
        let count = |text: &str| graphemes(text).len() - 1;
        let held = count(&source.slice(0..source.len()));
        let replaced: usize = self
            .editing
            .selections()
            .iter()
            .map(|selection| count(&source.slice(selection.range())))
            .sum();
        let room = most.saturating_sub(held - replaced);
        let ends = graphemes(text);
        match ends.get(room) {
            Some(&end) if end < text.len() => (&text[..end], true),
            _ => (text, false),
        }
    }

    /// Does `intent` and says what came of it, unless the rules forbid an
    /// edit that it is.
    fn edit(
        &mut self,
        cx: &mut EventCx<'_>,
        source: &dyn Source,
        rules: Rules,
        intent: Intent,
    ) -> Outcome {
        if rules.read_only && edits(&intent) {
            return Outcome::Handled;
        }
        match self.act(cx, source, rules, intent) {
            Some(changes) => Outcome::Changed(changes),
            None => Outcome::Handled,
        }
    }

    /// Selects the bytes `range` and brings them into sight, as the app says
    /// and not the person.
    pub(super) fn choose(&mut self, range: &Range<usize>, source: &dyn Source) {
        self.returning = None;
        self.editing.select(vec![Selection::new(range.start, range.end)], source);
        self.relay(source);
    }

    /// Selects `selections`, as the reader's action or a script does.
    fn select(
        &mut self,
        cx: &mut EventCx<'_>,
        source: &dyn Source,
        rules: Rules,
        selections: Vec<Selection>,
    ) {
        self.returning = None;
        self.editing.select(selections, source);
        self.editing.moved_by_person();
        self.relay(source);
        cx.relayout();
        self.offer(cx, source, rules);
    }

    /// Hands `intent` to the editing core, and keeps what follows the
    /// selection: the caret, the redraw and the primary selection, which a
    /// drag offers once it ends. The control lays the text out itself when
    /// the intent changes it.
    fn act(
        &mut self,
        cx: &mut EventCx<'_>,
        source: &dyn Source,
        rules: Rules,
        intent: Intent,
    ) -> Option<Changes> {
        self.returning = None;
        let dragged = matches!(intent, Intent::Drag { .. });
        let splice = self.editing.splice();
        let mut layouts = self.layouts.over(source, &splice);
        let changes = self.editing.act(intent, source, &mut layouts, cx.now());
        cx.relayout();
        if changes.is_none() {
            self.relay(source);
        }
        if !dragged {
            self.offer(cx, source, rules);
        }
        changes
    }

    /// Offers the selected text as the primary selection when the
    /// selections differ from those it was last offered for, or takes the
    /// offer back when nothing is selected. An edit leaves a caret in every
    /// selection it replaces.
    fn offer(&mut self, cx: &mut EventCx<'_>, source: &dyn Source, rules: Rules) {
        if rules.secret || self.editing.selections() == self.offered_for.as_slice() {
            return;
        }
        self.offered_for = self.editing.selections().to_vec();
        match self.editing.selected_text(source) {
            Some(selected) => {
                self.offering = true;
                cx.set_primary_selection(Some(selected));
            }
            None if self.offering => {
                self.offering = false;
                cx.set_primary_selection(None);
            }
            None => {}
        }
    }

    /// Deletes all the text as a step of its own, as the clear button of a
    /// search field does.
    pub(super) fn clear(
        &mut self,
        cx: &mut EventCx<'_>,
        source: &dyn Source,
        rules: Rules,
    ) -> Outcome {
        self.replace_all_as(cx, source, rules, "", ChangeKind::Delete)
    }

    /// Replaces all the text with `text` as a step of its own, as a step
    /// of a number field does.
    pub(super) fn replace_all(
        &mut self,
        cx: &mut EventCx<'_>,
        source: &dyn Source,
        rules: Rules,
        text: &str,
    ) -> Outcome {
        self.replace_all_as(cx, source, rules, text, ChangeKind::Replace)
    }

    fn replace_all_as(
        &mut self,
        cx: &mut EventCx<'_>,
        source: &dyn Source,
        rules: Rules,
        text: &str,
        kind: ChangeKind,
    ) -> Outcome {
        self.editing.moved_by_person();
        if std::mem::take(&mut self.cut) {
            cx.relayout();
        }
        let everything = Change { range: 0..source.len(), text: text.to_owned() };
        self.edit(cx, source, rules, Intent::Replace(vec![everything], kind))
    }

    /// What `standard` does to the text.
    fn standard(
        &mut self,
        cx: &mut EventCx<'_>,
        source: &dyn Source,
        rules: Rules,
        standard: Standard,
    ) -> Outcome {
        let selected = self.editing.selected_text(source);
        match standard {
            Standard::Copy | Standard::Cut => {
                if rules.secret || (standard == Standard::Cut && rules.read_only) {
                    return Outcome::Handled;
                }
                let Some(selected) = selected else {
                    cx.announce(Text::message("dukui-field-nothing-selected"));
                    return Outcome::Handled;
                };
                cx.copy(ClipboardData::text(selected));
                if standard == Standard::Copy {
                    cx.announce(Text::message("dukui-field-copied"));
                    return Outcome::Handled;
                }
                self.edit(cx, source, rules, Intent::Cut)
            }
            Standard::Paste | Standard::PasteAsText => {
                if !rules.read_only {
                    self.middle = None;
                    cx.paste();
                }
                Outcome::Handled
            }
            Standard::SelectAll => {
                self.act(cx, source, rules, Intent::SelectAll);
                Outcome::Handled
            }
            Standard::Delete => {
                self.edit(cx, source, rules, Intent::DeleteForward(Unit::Character))
            }
            _ => Outcome::Handled,
        }
    }

    /// What a key does to the text: it moves the cursor, selects, deletes,
    /// or is Enter or Escape.
    fn key(
        &mut self,
        cx: &mut EventCx<'_>,
        source: &dyn Source,
        rules: Rules,
        key: &KeyEvent,
    ) -> Outcome {
        if !matches!(key.phase(), KeyPhase::Down | KeyPhase::Repeat) {
            return Outcome::Ignored;
        }
        match key.key() {
            Key::Named(Named::Enter) if rules.multiline => {
                self.edit(cx, source, rules, Intent::Type("\n".to_owned()))
            }
            Key::Named(Named::Enter) => Outcome::Submit,
            Key::Named(Named::Escape) => Outcome::Cancel,
            _ => {
                let page = self.view.height();
                match key_intent(key, rules.multiline, page) {
                    Some(intent) => self.edit(cx, source, rules, intent),
                    None => Outcome::Ignored,
                }
            }
        }
    }

    /// What a press, a drag and a release do to the selection. A middle
    /// press notes where it landed: the window pastes the primary selection
    /// there, when middle-click paste is on.
    fn pointer(
        &mut self,
        cx: &mut EventCx<'_>,
        source: &dyn Source,
        rules: Rules,
        pointer: &PointerEvent,
    ) -> Outcome {
        if self.in_view(pointer.position()) || self.dragging {
            cx.set_cursor(CursorShape::Text);
        }
        let at = self.text_point(pointer.position());
        match (pointer.phase(), pointer.button()) {
            (PointerPhase::Down, Some(PointerButton::Primary)) => {
                self.middle = None;
                let count = self.clicks.press(pointer.position(), pointer.time());
                let intent = match count {
                    1 => Intent::Place { at, extend: pointer.modifiers().shift },
                    _ => {
                        let unit = if count == 2 { Unit::Word } else { Unit::Paragraph };
                        let offset = self.offset_at(source, at);
                        Intent::Select(unit, offset)
                    }
                };
                self.dragging = true;
                self.act(cx, source, rules, intent);
                Outcome::Handled
            }
            (PointerPhase::Down, Some(PointerButton::Middle)) => {
                self.middle = Some(at);
                Outcome::Handled
            }
            (PointerPhase::Move, _) if self.dragging => {
                self.act(cx, source, rules, Intent::Drag { to: at });
                Outcome::Handled
            }
            (PointerPhase::Up, Some(PointerButton::Primary)) if self.dragging => {
                self.dragging = false;
                self.offer(cx, source, rules);
                Outcome::Handled
            }
            (PointerPhase::Leave | PointerPhase::Cancel, _) => {
                self.dragging = false;
                Outcome::Ignored
            }
            _ => Outcome::Ignored,
        }
    }

    /// The offset of `source` nearest `at`, in the text's coordinates.
    fn offset_at(&mut self, source: &dyn Source, at: Point) -> usize {
        let mut probe = self.editing.clone();
        let splice = self.editing.splice();
        let mut layouts = self.layouts.over(source, &splice);
        probe.act(Intent::Place { at, extend: false }, source, &mut layouts, Duration::ZERO);
        probe.selections()[0].head
    }

    // Drawing and describing.

    /// What the control offers in the Edit menu and the palette: Cut,
    /// Copy, Paste, Paste as Text, Select All, Delete and Emoji & Symbols,
    /// each with why it cannot run when it cannot.
    pub(super) fn standards(
        &self,
        source: &dyn Source,
        rules: Rules,
    ) -> Vec<(Standard, CommandState)> {
        let len = source.len();
        let selected = self
            .editing
            .selections()
            .iter()
            .any(|selection| !selection.is_empty() && selection.range().end <= len);
        let unavailable = |reason: &'static str| CommandState::unavailable(Text::message(reason));
        let copying = if rules.secret {
            unavailable("dukui-field-secret-not-copied")
        } else if !selected {
            unavailable("dukui-field-nothing-selected")
        } else {
            CommandState::available()
        };
        let editing = if rules.read_only {
            unavailable("dukui-field-read-only")
        } else {
            CommandState::available()
        };
        let cutting = if rules.read_only { editing.clone() } else { copying.clone() };
        vec![
            (Standard::Cut, cutting),
            (Standard::Copy, copying),
            (Standard::Paste, editing.clone()),
            (Standard::PasteAsText, editing.clone()),
            (Standard::SelectAll, CommandState::available()),
            (Standard::Delete, editing.clone()),
            (Standard::EmojiAndSymbols, editing),
        ]
    }

    /// Draws the highlights, the text and its composition, and the caret
    /// when `focused`, clipped to the text's box. `bounds` is where the
    /// control is in the window.
    pub(super) fn paint(
        &self,
        cx: &PaintCx<'_>,
        painter: &mut Painter<'_>,
        bounds: Rect,
        ink: Color,
        parts: &[(Range<usize>, Color)],
        focused: bool,
    ) {
        let origin = self.text_origin();
        let at = |point: Point| Point::new(bounds.left() + point.x, bounds.top() + point.y);
        let shown = Rect::new(at(self.view.origin), self.view.size);
        painter.clip(&shown, |painter| {
            let selection = cx.color_named("selection");
            for rect in &self.highlights {
                let place = Rect::new(
                    at(Point::new(rect.left() + origin.x, rect.top() + origin.y)),
                    rect.size,
                );
                painter.fill(&place, selection);
            }
            // The band reaches a screen past the view for the reader;
            // only the paragraphs in the view are drawn.
            let seen = self.scroll.y..self.scroll.y + self.view.height();
            let selected = cx.high_contrast().then(|| cx.color(Token::OnAccent));
            for (range, laid, top) in &self.band {
                if top + laid.size().height < seen.start || *top > seen.end {
                    continue;
                }
                let corner = at(Point::new(origin.x, origin.y + top));
                // Those of this paragraph, by the bytes in it. They are in
                // order, and most are not in view.
                let first = parts.partition_point(|(part, _)| part.end <= range.start);
                let its = parts[first..].iter().take_while(|(part, _)| part.start < range.end);
                let within = |at: usize| at.clamp(range.start, range.end) - range.start;
                let mut its: Vec<(Range<usize>, Color)> = its
                    .map(|(part, color)| (within(part.start)..within(part.end), *color))
                    .collect();
                // No other color reads on the selection's in high contrast.
                if let Some(color) = selected {
                    for selection in self.editing.selections() {
                        let Range { start, end } = selection.range();
                        its = with_part(its, within(start)..within(end), color);
                    }
                }
                if its.is_empty() {
                    laid.paint(painter, corner, ink, Antialias::Gray);
                } else {
                    laid.paint_parts(painter, corner, ink, &its, Antialias::Gray);
                }
                let (_, composing) = self.editing.shown(laid.text(), range.clone());
                if let Some(composed) = composing {
                    underline(painter, laid, corner, composed, ink);
                }
            }
            if focused {
                let caret = self.caret_in_control();
                let line = Rect::new(at(caret.origin), Size::new(CARET, caret.size.height));
                painter.fill(&line, ink);
            }
        });
    }

    /// Writes the lines of the paragraphs laid out, in view and a screen
    /// above and below, and the selection in them, on `node`. Each
    /// paragraph's last line holds the line break after it, as the reader
    /// reads a hard line's end, so an empty paragraph is a line of its own;
    /// its words are those the person's Ctrl+arrows stop at.
    pub(super) fn describe(&self, cx: &AccessCx, node: &mut access::Node, source: &dyn Source) {
        let bounds = cx.bounds();
        let origin = self.text_origin();
        for (range, laid, top) in &self.band {
            let corner = Point::new(bounds.left() + origin.x, bounds.top() + origin.y + top);
            let mut runs =
                TextRun::lines_with_words(laid.text(), laid, corner, &word_starts(laid.text()));
            let gap = source.break_at(range.end);
            if gap > 0
                && let Some(last) = runs.last_mut()
            {
                last.text.push_str(&source.slice(range.end..range.end + gap));
                last.character_ends.push(last.text.len());
            }
            for run in runs {
                node.add_text_run(run);
            }
        }
        let selection = self.editing.selections()[0];
        node.set_text_selection(
            self.reader_offset(selection.anchor),
            self.reader_offset(selection.head),
        );
    }

    /// The source's bytes the reader is given, from the first paragraph
    /// laid out to the end of the last, before its line break: the places
    /// a cursor can be among them.
    fn read_range(&self) -> Range<usize> {
        match (self.band.first(), self.band.last()) {
            (Some((first, ..)), Some((last, ..))) => first.start..last.end,
            _ => 0..0,
        }
    }

    /// Where the composition is in the text the reader is given, and its
    /// length, while one shows there.
    fn read_composition(&self) -> Option<(usize, usize)> {
        let composition = self.editing.composition()?;
        let head = self.editing.selections()[0].head;
        let read = self.read_range();
        // A composition at a paragraph's end, where typing usually is,
        // shows in that paragraph too.
        (read.start <= head && head <= read.end)
            .then(|| (head - read.start, composition.text.len()))
    }

    /// Where `offset` of the source is in the text the reader is given,
    /// which holds the composition, after which the cursor stands. An
    /// offset outside it is at its nearer end.
    fn reader_offset(&self, offset: usize) -> usize {
        let read = self.read_range();
        let local = offset.clamp(read.start, read.end) - read.start;
        match self.read_composition() {
            Some((at, len)) if local >= at => local + len,
            _ => local,
        }
    }

    /// The offset of the source that is `read` bytes into the text the
    /// reader is given: the inverse of `reader_offset`, a byte of the
    /// composition being the cursor's.
    fn source_offset(&self, source: &dyn Source, read: usize) -> usize {
        let range = self.read_range();
        let local = match self.read_composition() {
            Some((at, _)) if read <= at => read,
            Some((at, len)) if read < at + len => at,
            Some((_, len)) => read - len,
            None => read,
        };
        // A byte past the last paragraph's end, in its line break, is at
        // that end.
        (range.start + local).min(range.end).min(source.len())
    }
}

/// Whether `intent` changes the text.
fn edits(intent: &Intent) -> bool {
    matches!(
        intent,
        Intent::Type(_)
            | Intent::Commit { .. }
            | Intent::Compose(_)
            | Intent::DeleteBackward(_)
            | Intent::DeleteForward(_)
            | Intent::DeleteAround { .. }
            | Intent::Paste(_)
            | Intent::Cut
            | Intent::Replace(..)
    )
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

/// What a key that moves the cursor, selects or deletes asks of the
/// editing core: Backspace and Delete by character or by word with Ctrl,
/// the arrows by character or word, Home and End by line or by text with
/// Ctrl, and Up, Down, Page Up and Page Down where the text has lines,
/// each extending the selection with Shift. `page` is the height of the
/// text's box.
fn key_intent(key: &KeyEvent, multiline: bool, page: f64) -> Option<Intent> {
    let modifiers = key.modifiers();
    if modifiers.alt || modifiers.logo {
        return None;
    }
    let (by_word, extend) = (modifiers.control, modifiers.shift);
    let motion = |motion| Some(Intent::Move { motion, extend });
    let Key::Named(named) = key.key() else { return None };
    match named {
        Named::Backspace => Some(Intent::DeleteBackward(unit_of(by_word))),
        Named::Delete => Some(Intent::DeleteForward(unit_of(by_word))),
        Named::Left => motion(if by_word { Motion::WordLeft } else { Motion::Left }),
        Named::Right => motion(if by_word { Motion::WordRight } else { Motion::Right }),
        Named::Home => motion(if by_word { Motion::Start } else { Motion::LineStart }),
        Named::End => motion(if by_word { Motion::End } else { Motion::LineEnd }),
        Named::Up if multiline => motion(Motion::Up),
        Named::Down if multiline => motion(Motion::Down),
        Named::PageUp if multiline => motion(Motion::PageUp(page)),
        Named::PageDown if multiline => motion(Motion::PageDown(page)),
        _ => None,
    }
}

/// The unit a deleting key takes: a word with Ctrl, else a character.
fn unit_of(by_word: bool) -> Unit {
    if by_word { Unit::Word } else { Unit::Character }
}

/// `parts`, which are in order, with the part `range` of the text in `color`
/// whatever they have there.
pub(super) fn with_part(
    parts: Vec<(Range<usize>, Color)>,
    range: Range<usize>,
    color: Color,
) -> Vec<(Range<usize>, Color)> {
    if range.is_empty() {
        return parts;
    }
    let before = parts.iter().map(|(part, color)| (part.start..part.end.min(range.start), *color));
    let after = parts.iter().map(|(part, color)| (part.start.max(range.end)..part.end, *color));
    let all = before.chain([(range.clone(), color)]).chain(after);
    all.filter(|(part, _)| !part.is_empty()).collect()
}
