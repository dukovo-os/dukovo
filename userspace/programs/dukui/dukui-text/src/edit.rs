// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The editing core every text control shares (section 14.6 of the DukUI
//! design): the selections, kept on grapheme cluster boundaries of the text
//! a control edits, moved by the person's keys and pointer; the changes
//! their typing makes, each with its kind and whether it begins an undo step
//! of its own; and the composition an input method shows in place.
//!
//! The control owns its text: a `String` for a field, a document for an
//! editor. The core reads it through [`Source`], a paragraph at a time, and
//! the control's layouts through [`Layouts`], so the work for a key is
//! bounded by the paragraphs it touches, whatever the text's length.
//! [`Editing::act`] takes the person's [`Intent`] and gives the
//! [`Changes`] for the control to send; it has already moved the
//! selections to where they are once the changes are made.
//!
//! Offsets are bytes of the source throughout. A paragraph is a hard line,
//! without the line break that ends it; lines are the paragraph's lines as
//! laid out for the control's width.

mod geometry;
mod motion;
mod segment;
mod stacked;
mod steps;

#[cfg(test)]
mod tests;

use std::borrow::Cow;
use std::collections::VecDeque;
use std::ops::Range;
use std::time::Duration;

use dukui_render::geometry::{Point, Rect, Size};

use geometry::{Affinity, Pos};
use motion::Cx;
use segment::Reader;
use steps::Steps;

pub use geometry::Block;
pub use segment::{graphemes, is_break, word_starts};
pub use stacked::{Over, ShownAs, Stacked};

/// The width of the mark that shows a selected line break, as a share of
/// its line's height.
const BREAK_MARK: f64 = 0.25;

/// The most changes the core keeps while waiting to see them come back in
/// the control's value.
const PENDING: usize = 64;

/// Text the core edits, read in pieces. `str` is one, and so is DukUI's
/// `TextDocument`.
///
/// A paragraph ends at any of Unicode's mandatory line breaks: a line
/// feed, a carriage return, both together, a line or paragraph separator,
/// a vertical tab, a form feed or a next line. The core asks only for
/// ranges on character boundaries within the text.
pub trait Source {
    /// The text's length in bytes.
    fn len(&self) -> usize;

    /// Whether the text is empty.
    fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The paragraph that holds `offset`, without its line break. An offset
    /// at the end of a paragraph's text belongs to that paragraph.
    fn paragraph(&self, offset: usize) -> Range<usize>;

    /// The text of `range`.
    fn slice(&self, range: Range<usize>) -> Cow<'_, str>;

    /// The bytes of the line break that starts at `at`, where a paragraph
    /// ends: 0 at the text's end. The default slices to the text's end; a
    /// source whose slices copy overrides it.
    fn break_at(&self, at: usize) -> usize {
        segment::break_starting(&self.slice(at..self.len()))
    }

    /// The bytes of the line break that ends at `at`, where a paragraph
    /// starts: 0 at the text's start. The default slices from the text's
    /// start; a source whose slices copy overrides it.
    fn break_before(&self, at: usize) -> usize {
        segment::break_ending(&self.slice(0..at))
    }

    /// The character boundary at or before `offset`. The default reads
    /// the paragraph that holds it; a source with long paragraphs
    /// overrides it.
    fn floor_char(&self, offset: usize) -> usize {
        let paragraph = self.paragraph(offset.min(self.len()));
        let text = self.slice(paragraph.clone());
        paragraph.start + floor_char(&text, offset.saturating_sub(paragraph.start))
    }

    /// Which paragraph holds `offset`, counted from 0. The default counts
    /// the paragraphs before it.
    fn paragraph_index(&self, offset: usize) -> usize {
        let mut index = 0;
        let mut at = 0;
        loop {
            let paragraph = self.paragraph(at);
            let next = paragraph.end + self.break_at(paragraph.end);
            if offset <= paragraph.end || next == paragraph.end {
                return index;
            }
            index += 1;
            at = next;
        }
    }

    /// Where paragraph `index` starts, or `None` past the last. The default
    /// counts the paragraphs before it.
    fn paragraph_start(&self, index: usize) -> Option<usize> {
        let mut at = 0;
        for _ in 0..index {
            let end = self.paragraph(at).end;
            let gap = self.break_at(end);
            if gap == 0 {
                return None;
            }
            at = end + gap;
        }
        Some(at)
    }
}

impl Source for str {
    fn len(&self) -> usize {
        str::len(self)
    }

    fn paragraph(&self, offset: usize) -> Range<usize> {
        let offset = floor_char(self, offset);
        let start = self[..offset]
            .char_indices()
            .rev()
            .find(|&(_, c)| is_break(c))
            .map_or(0, |(at, c)| at + c.len_utf8());
        let end = self[offset..].find(is_break).map_or(self.len(), |at| offset + at);
        start..end
    }

    fn slice(&self, range: Range<usize>) -> Cow<'_, str> {
        Cow::Borrowed(&self[range])
    }

    fn floor_char(&self, offset: usize) -> usize {
        floor_char(self, offset)
    }

    fn break_at(&self, at: usize) -> usize {
        segment::break_starting(&self[floor_char(self, at)..])
    }

    fn break_before(&self, at: usize) -> usize {
        segment::break_ending(&self[..floor_char(self, at)])
    }

    fn paragraph_index(&self, offset: usize) -> usize {
        let before = &self[..floor_char(self, offset)];
        before.matches(is_break).count() - before.matches("\r\n").count()
    }
}

impl Source for String {
    fn len(&self) -> usize {
        self.as_str().len()
    }

    fn paragraph(&self, offset: usize) -> Range<usize> {
        Source::paragraph(self.as_str(), offset)
    }

    fn slice(&self, range: Range<usize>) -> Cow<'_, str> {
        Cow::Borrowed(&self[range])
    }

    fn floor_char(&self, offset: usize) -> usize {
        floor_char(self, offset)
    }

    fn break_at(&self, at: usize) -> usize {
        Source::break_at(self.as_str(), at)
    }

    fn break_before(&self, at: usize) -> usize {
        Source::break_before(self.as_str(), at)
    }

    fn paragraph_index(&self, offset: usize) -> usize {
        Source::paragraph_index(self.as_str(), offset)
    }
}

/// A borrowed source, such as a `&str`, which `&dyn Source` cannot hold
/// unborrowed.
impl<T: Source + ?Sized> Source for &T {
    fn len(&self) -> usize {
        (**self).len()
    }

    fn paragraph(&self, offset: usize) -> Range<usize> {
        (**self).paragraph(offset)
    }

    fn slice(&self, range: Range<usize>) -> Cow<'_, str> {
        (**self).slice(range)
    }

    fn break_at(&self, at: usize) -> usize {
        (**self).break_at(at)
    }

    fn break_before(&self, at: usize) -> usize {
        (**self).break_before(at)
    }

    fn paragraph_index(&self, offset: usize) -> usize {
        (**self).paragraph_index(offset)
    }

    fn paragraph_start(&self, index: usize) -> Option<usize> {
        (**self).paragraph_start(index)
    }
}

/// `offset` within `text`, moved back to a character boundary.
fn floor_char(text: &str, offset: usize) -> usize {
    let mut offset = offset.min(text.len());
    while !text.is_char_boundary(offset) {
        offset -= 1;
    }
    offset
}

/// A control's laid-out paragraphs, which it lays out for its width as the
/// core asks. Lengths are logical pixels in the control's text
/// coordinates: the paragraphs are stacked from the first, whose top is 0.
///
/// A paragraph is one [`Block`], and a very long one may be several: parts
/// that follow one another down where the text wraps, and that lie side by
/// side on the paragraph's one line where it does not. A paragraph the
/// control hides, in a fold, has no height; its blocks are asked for only
/// by [`Layouts::block`].
pub trait Layouts {
    /// The block that shows `offset`. Of two parts that meet there, it is
    /// the one that ends there when `ending`, and the other when not.
    fn block(&mut self, offset: usize, ending: bool) -> Block;

    /// The block nearest `at`: the first one above the text, the last one
    /// below it. A gap between two paragraphs belongs to the one after it.
    fn block_at(&mut self, at: Point) -> Block;

    /// The block below `block`, or above it when not `down`: the one
    /// nearest the x `across` where several lie side by side.
    fn beside(&mut self, block: &Block, down: bool, across: f64) -> Option<Block>;

    /// The block whose text comes after that of `block`.
    fn after(&mut self, block: &Block) -> Option<Block>;

    /// The block whose text comes before that of `block`.
    fn before(&mut self, block: &Block) -> Option<Block>;

    /// The blocks that reach into the heights `down` and, where they lie
    /// side by side, the widths `across`, in the order of the text. There
    /// is always one.
    fn band(&mut self, down: Range<f64>, across: Range<f64>) -> Vec<Block>;
}

/// Whether Left and Right move the cursor the way the arrow points or
/// through the text's order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Movement {
    /// The way the arrow points, crossing a change of direction as the
    /// text is drawn.
    #[default]
    Visual,
    /// Through the text's order: Right toward the end of a left-to-right
    /// paragraph and toward the start of a right-to-left one.
    Logical,
}

/// A selection: the text from its anchor, where it began, to its head,
/// where the cursor is. A caret when the two are the same.
#[derive(Clone, Copy, Debug)]
pub struct Selection {
    /// Where it began, a byte offset of the source.
    pub anchor: usize,
    /// Where the cursor is, a byte offset of the source.
    pub head: usize,
    /// The x a run of Up and Down keeps to.
    goal: Option<f64>,
    /// Which line a head at a soft line break shows on.
    affinity: Affinity,
}

impl Selection {
    /// A caret at `at`.
    #[must_use]
    pub fn caret(at: usize) -> Selection {
        Selection::new(at, at)
    }

    /// The text from `anchor` to `head`.
    #[must_use]
    pub fn new(anchor: usize, head: usize) -> Selection {
        Selection { anchor, head, goal: None, affinity: Affinity::Downstream }
    }

    /// The bytes it covers, in order.
    #[must_use]
    pub fn range(&self) -> Range<usize> {
        self.anchor.min(self.head)..self.anchor.max(self.head)
    }

    /// Whether it is a caret.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.anchor == self.head
    }

    fn head_pos(&self) -> Pos {
        Pos { offset: self.head, affinity: self.affinity }
    }

    fn at(pos: Pos) -> Selection {
        Selection { anchor: pos.offset, head: pos.offset, goal: None, affinity: pos.affinity }
    }
}

/// Two selections are the same when they cover the same text from the
/// same end; where the cursor shows at a soft line break, and the x that Up
/// and Down keep, are how it is drawn.
impl PartialEq for Selection {
    fn eq(&self, other: &Selection) -> bool {
        self.anchor == other.anchor && self.head == other.head
    }
}

impl Eq for Selection {}

/// What a motion, a deletion or a selection takes: a person's character
/// (a grapheme cluster), a word, a line as laid out, a paragraph, or the
/// whole text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Unit {
    /// A character as a person sees one: a grapheme cluster.
    Character,
    /// A word, as ICU4X segments the language.
    Word,
    /// A line as laid out for the control's width.
    Line,
    /// A hard line, up to its line break.
    Paragraph,
    /// The whole text.
    Document,
}

/// Where a cursor moves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Motion {
    /// One character left: visually, or through the text's order (see
    /// [`Movement`]).
    Left,
    /// One character right.
    Right,
    /// To the start of the word to the left.
    WordLeft,
    /// To the end of the word to the right.
    WordRight,
    /// To the start of the line, in the text's order.
    LineStart,
    /// To the end of the line, in the text's order.
    LineEnd,
    /// A line up, keeping to the x where a run of Up and Down began.
    Up,
    /// A line down.
    Down,
    /// Up by a height, the control's visible height.
    PageUp(f64),
    /// Down by a height.
    PageDown(f64),
    /// To the start of the text.
    Start,
    /// To the end of the text.
    End,
}

/// What a change was, which names its undo step and decides where a run
/// of typing ends. It matches `dukui::EditKind`, which carries a format
/// change's command besides.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ChangeKind {
    /// Text typed.
    Typing,
    /// Text deleted with Backspace, Delete or their word and line forms.
    Delete,
    /// Text pasted.
    Paste,
    /// Text cut.
    Cut,
    /// Text dropped by a drag.
    Drop,
    /// A format change.
    Format,
    /// Replace or Replace All.
    Replace,
    /// A completion or suggestion taken.
    Completion,
    /// A task item's box checked or cleared.
    Check,
    /// Text an input method composed and committed, or deleted around
    /// the cursor.
    InputMethod,
    /// Text dictation produced.
    Dictation,
}

/// A range of the source replaced by new text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    /// The bytes replaced, in the source before the change.
    pub range: Range<usize>,
    /// What replaces them.
    pub text: String,
}

/// The changes one intent makes, made together: sorted, apart, and each in
/// the source's offsets before any of them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Changes {
    /// The changes, in order.
    pub changes: Vec<Change>,
    /// What they were.
    pub kind: ChangeKind,
    /// Whether they begin an undo step rather than join the run before.
    pub starts_new_step: bool,
}

impl Changes {
    /// Makes the changes in `text`, a control's `String` value.
    ///
    /// # Panics
    ///
    /// If a range reaches past the end of `text` or starts or ends inside
    /// a character, as `String::replace_range` does: changes made for
    /// another text.
    pub fn apply(&self, text: &mut String) {
        for change in self.changes.iter().rev() {
            text.replace_range(change.range.clone(), &change.text);
        }
    }
}

/// Holds the text an input method is composing, which is shown at the
/// cursor, underlined, and is not in the source until committed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Composition {
    /// The text composed so far.
    pub text: String,
    /// The input method's cursor or selection within it, in bytes of
    /// `text`; at its end when none.
    pub cursor: Option<Range<usize>>,
}

/// What the person did to a text control.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Intent {
    /// Typed text, replacing each selection.
    Type(String),
    /// Text an input method, the emoji picker or dictation committed: it
    /// replaces the composition and each selection.
    Commit {
        /// The text.
        text: String,
        /// `InputMethod` or `Dictation`.
        kind: ChangeKind,
    },
    /// The composition so far; empty text ends it.
    Compose(Composition),
    /// Backspace and its forms: the selection, or the unit before the
    /// cursor.
    DeleteBackward(Unit),
    /// Delete and its forms: the selection, or the unit after the cursor.
    DeleteForward(Unit),
    /// An input method's deletion around the selection, in characters
    /// (Unicode scalar values) before its start and after its end.
    DeleteAround {
        /// Characters before.
        before: usize,
        /// Characters after.
        after: usize,
    },
    /// Pasted text, replacing each selection.
    Paste(String),
    /// Cut: each selection deleted. The control copies them first.
    Cut,
    /// Changes the control made: a replace, a completion, a drop or a
    /// format change, by their kind.
    Replace(Vec<Change>, ChangeKind),
    /// A cursor key: each cursor moves, extending its selection when
    /// Shift is held.
    Move {
        /// Where to.
        motion: Motion,
        /// Whether the selection grows from its anchor.
        extend: bool,
    },
    /// The unit around a byte offset selected, as a double or triple click
    /// selects a word or a line; a drag that follows extends by the unit.
    Select(Unit, usize),
    /// Select All.
    SelectAll,
    /// A click at a point of the text coordinates, or a Shift+click that
    /// extends the selection.
    Place {
        /// Where.
        at: Point,
        /// Whether the selection grows to it.
        extend: bool,
    },
    /// The pointer dragged on from a click or a double click.
    Drag {
        /// Where it is.
        to: Point,
    },
}

/// One control's editing state: its selections, the composition, and where
/// the run of typing stands.
#[derive(Clone, Debug)]
pub struct Editing {
    movement: Movement,
    /// Never empty; the primary first.
    selections: Vec<Selection>,
    composition: Option<Composition>,
    /// Whether changes the core did not make may have left a selection off
    /// a grapheme boundary.
    stale: bool,
    steps: Steps,
    /// The unit a double or triple click selected, and what it selected,
    /// which a drag extends by.
    grain: Option<(Unit, Range<usize>)>,
    /// Changes `act` gave that the control's value has not shown yet.
    pending: VecDeque<Changes>,
}

impl Default for Editing {
    fn default() -> Editing {
        Editing::new(Movement::Visual)
    }
}

impl Editing {
    /// A caret at the text's start, moving by `movement`.
    #[must_use]
    pub fn new(movement: Movement) -> Editing {
        Editing {
            movement,
            selections: vec![Selection::caret(0)],
            composition: None,
            stale: false,
            steps: Steps::default(),
            grain: None,
            pending: VecDeque::new(),
        }
    }

    /// Has Left and Right move as `movement` says from the next intent on.
    pub fn set_movement(&mut self, movement: Movement) {
        self.movement = movement;
    }

    /// Does what the person did, and gives the changes it makes to the
    /// source, if any, for the control to send. The selections are already
    /// where they will be once the changes are made, so the control does
    /// not hand these back to [`applied`](Editing::applied); a document's
    /// edits since a revision may hold them, and
    /// [`rebased`](Editing::rebased) knows them. `now` is the frame's time,
    /// which decides where a run of typing ends.
    pub fn act(
        &mut self,
        intent: Intent,
        source: &dyn Source,
        layouts: &mut dyn Layouts,
        now: Duration,
    ) -> Option<Changes> {
        let mut cx = Cx::new(Reader::new(source), layouts);
        self.prepare(&mut cx.reader);
        let changes = match intent {
            Intent::Type(text) => self.insert(&mut cx, &text, ChangeKind::Typing, now),
            Intent::Commit { text, kind } => {
                self.composition = None;
                self.insert(&mut cx, &text, kind, now)
            }
            Intent::Compose(composition) => self.compose(&mut cx, composition, now),
            Intent::DeleteBackward(unit) => self.delete(&mut cx, unit, false, now),
            Intent::DeleteForward(unit) => self.delete(&mut cx, unit, true, now),
            Intent::DeleteAround { before, after } => {
                self.delete_around(&mut cx, before, after, now)
            }
            Intent::Paste(text) => self.insert(&mut cx, &text, ChangeKind::Paste, now),
            Intent::Cut => {
                let edits =
                    self.selections.iter().map(|selection| (selection.range(), String::new(), 0));
                let edits: Vec<_> = edits.filter(|(range, ..)| !range.is_empty()).collect();
                self.make(&mut cx, edits, ChangeKind::Cut, now)
            }
            Intent::Replace(changes, kind) => self.replace(&mut cx, changes, kind, now),
            Intent::Move { motion, extend } => {
                self.move_by(&mut cx, motion, extend);
                None
            }
            Intent::Select(unit, at) => {
                let at = cx.reader.snap(at);
                let range = cx.around(unit, Pos::downstream(at));
                self.grain = Some((unit, range.clone()));
                self.choose(vec![Selection::new(range.start, range.end)]);
                None
            }
            Intent::SelectAll => {
                self.choose(vec![Selection::new(0, cx.reader.len())]);
                None
            }
            Intent::Place { at, extend } => {
                let pos = cx.hit(at);
                let mut selection = Selection::at(pos);
                if extend {
                    selection.anchor = self.selections[0].anchor;
                }
                self.choose(vec![selection]);
                None
            }
            Intent::Drag { to } => {
                self.drag(&mut cx, to);
                None
            }
        };
        if let Some(changes) = &changes {
            self.grain = None;
            if self.pending.len() == PENDING {
                self.pending.pop_front();
            }
            self.pending.push_back(changes.clone());
        }
        changes
    }

    /// Maps the selections through changes the core did not make, such as
    /// an undo's or a collaborator's: a cursor before a change stays, one
    /// after it moves with its text, and one inside replaced text goes to
    /// the end of the new text.
    pub fn applied(&mut self, changes: &Changes) {
        map_selections(&mut self.selections, &changes.changes, false);
        for selection in &mut self.selections {
            selection.goal = None;
        }
        self.grain = None;
        self.stale = true;
        self.steps.moved();
        self.normalize();
    }

    /// Maps the selections through a value's edits since the control last
    /// showed it, in order. Those the core gave from [`act`](Editing::act)
    /// are passed over, since the selections already stand after them.
    pub fn rebased(&mut self, edits: &[Changes]) {
        for edit in edits {
            // A control that keeps no history of its value hands back
            // none of the changes before; those are passed over too.
            if let Some(at) = self.pending.iter().position(|mine| same_changes(mine, edit)) {
                self.pending.drain(..=at);
                continue;
            }
            self.applied(edit);
        }
    }

    /// Moves the selections onto the grapheme boundaries of `source`, the
    /// text after changes the core did not make ([`applied`](Editing::applied),
    /// [`rebased`](Editing::rebased) and
    /// [`select_changed`](Editing::select_changed)), as the next intent
    /// would: an insertion beside a cursor, such as a combining mark, can
    /// leave it inside a character, where it is neither drawn nor read.
    pub fn snap(&mut self, source: &dyn Source) {
        self.prepare(&mut Reader::new(source));
    }

    /// Keeps each cursor on its paragraph and column, counted in
    /// characters, when the value is made afresh and has no history with
    /// the `old` one the control showed. The composition ends.
    pub fn reset(&mut self, old: &dyn Source, new: &dyn Source) {
        let mut before = Reader::new(old);
        let mut after = Reader::new(new);
        let mut place = |offset: usize| {
            let (index, column) = before.line_and_column(offset);
            after.at_line_and_column(index, column)
        };
        for selection in &mut self.selections {
            selection.anchor = place(selection.anchor);
            selection.head = place(selection.head);
            selection.goal = None;
        }
        self.composition = None;
        self.grain = None;
        self.pending.clear();
        self.stale = false;
        self.steps.moved();
        self.normalize();
    }

    /// The selections, the primary first.
    #[must_use]
    pub fn selections(&self) -> &[Selection] {
        &self.selections
    }

    /// Selects `selections` (the primary first), as a find or a script
    /// selects. They are clamped to `source` and moved onto grapheme
    /// boundaries; none leaves a caret at the start.
    pub fn select(&mut self, selections: Vec<Selection>, source: &dyn Source) {
        let mut reader = Reader::new(source);
        self.selections =
            if selections.is_empty() { vec![Selection::caret(0)] } else { selections };
        for selection in &mut self.selections {
            selection.anchor = reader.snap(selection.anchor);
            selection.head = reader.snap(selection.head);
            selection.goal = None;
            selection.affinity = Affinity::Downstream;
        }
        self.composition = None;
        self.grain = None;
        self.stale = false;
        self.steps.moved();
        self.normalize();
    }

    /// Puts the selections where the control's own part of the person's
    /// typing leaves them, as between two brackets it put in: the run of
    /// typing goes on.
    pub fn place(&mut self, selections: Vec<Selection>, source: &dyn Source) {
        let steps = self.steps.clone();
        self.select(selections, source);
        self.steps = steps;
    }

    /// Selects the text `changes` brought, once made: where an undo or a
    /// redo puts the cursor. A deletion leaves a caret where its text was.
    pub fn select_changed(&mut self, changes: &Changes) {
        let mut shift: isize = 0;
        let mut selections = Vec::with_capacity(changes.changes.len());
        for change in &changes.changes {
            let start = change.range.start.saturating_add_signed(shift);
            selections.push(Selection::new(start, start + change.text.len()));
            shift += signed(change.text.len()) - signed(change.range.len());
        }
        if selections.is_empty() {
            return;
        }
        self.selections = selections;
        self.composition = None;
        self.grain = None;
        self.stale = true;
        self.steps.moved();
        self.normalize();
    }

    /// The selected text of each selection, one to a line: what Copy and
    /// Cut take. `None` when every selection is a caret.
    #[must_use]
    pub fn selected_text(&self, source: &dyn Source) -> Option<String> {
        let len = source.len();
        let mut ranges: Vec<Range<usize>> = self
            .selections
            .iter()
            .map(Selection::range)
            .filter(|range| !range.is_empty() && range.end <= len)
            .collect();
        if ranges.is_empty() {
            return None;
        }
        ranges.sort_by_key(|range| range.start);
        let texts: Vec<Cow<'_, str>> =
            ranges.into_iter().map(|range| source.slice(range)).collect();
        Some(texts.join("\n"))
    }

    /// The composition, while an input method composes.
    #[must_use]
    pub fn composition(&self) -> Option<&Composition> {
        self.composition.as_ref()
    }

    /// The text to lay out for `paragraph`, a range of the source whose
    /// text is `text`: the composition spliced in at the primary cursor,
    /// with the range of the laid text to underline. Other paragraphs are
    /// shown as they are.
    #[must_use]
    pub fn shown<'t>(
        &self,
        text: &'t str,
        paragraph: Range<usize>,
    ) -> (Cow<'t, str>, Option<Range<usize>>) {
        self.splice().shown(text, paragraph)
    }

    /// Where the composition shows, as a value the control's [`Layouts`]
    /// keeps while the core acts.
    #[must_use]
    pub fn splice(&self) -> Splice {
        Splice {
            at: self.composition.as_ref().map(|composition| {
                (self.selections[0].head, composition.text.clone(), composition.cursor.clone())
            }),
        }
    }

    /// The primary cursor, as a rectangle of no width and its line's
    /// height in the text coordinates: where the caret is drawn, and where
    /// an input method's window and the emoji picker open. In a
    /// composition it is the input method's cursor.
    #[must_use]
    pub fn caret(&self, source: &dyn Source, layouts: &mut dyn Layouts) -> Rect {
        let selection = self.selections[0];
        let mut cx = Cx::new(Reader::new(source), layouts);
        let head = selection.head.min(cx.reader.len());
        // The composition is in the block after a cursor between two.
        let affinity =
            if self.composition.is_some() { Affinity::Downstream } else { selection.affinity };
        let para = cx.block(Pos { offset: head, affinity });
        let (line, x) = match &self.composition {
            Some(composition) => {
                let cursor =
                    composition.cursor.as_ref().map_or(composition.text.len(), |cursor| cursor.end);
                para.place_local(para.local(head) + cursor, Affinity::Upstream)
            }
            None => para.place(Pos { offset: head, affinity }),
        };
        let shape = para.line(line);
        Rect::new(Point::new(x, para.at.y + shape.top), Size::new(0.0, shape.height))
    }

    /// The rectangles that show the selections in the blocks that reach
    /// into the heights `down` and the widths `across`, the part of the text
    /// in view, in the text coordinates; a selected line break shows as a
    /// narrow mark at its line's end.
    #[must_use]
    pub fn highlights(
        &self,
        layouts: &mut dyn Layouts,
        down: Range<f64>,
        across: Range<f64>,
    ) -> Vec<Rect> {
        let mut rects = Vec::new();
        if self.selections.iter().all(Selection::is_empty) {
            return rects;
        }
        for block in layouts.band(down, across) {
            let range = &block.range;
            for selection in &self.selections {
                let selected = selection.range();
                if selected.is_empty() || selected.end < range.start || selected.start > range.end {
                    continue;
                }
                rects.extend(block.rects(selected.clone()));
                if selected.end > range.end && block.ends {
                    rects.push(block.break_mark(BREAK_MARK));
                }
            }
        }
        rects
    }

    /// Ends the run of typing, as a click, a find or the person's own move
    /// of the cursor does: the next change begins an undo step.
    pub fn moved_by_person(&mut self) {
        self.steps.moved();
    }

    /// Clamps the selections to the source and, after changes the core
    /// did not make, moves them onto grapheme boundaries.
    fn prepare(&mut self, reader: &mut Reader<'_>) {
        let len = reader.len();
        for selection in &mut self.selections {
            if self.stale || selection.anchor > len || selection.head > len {
                selection.anchor = reader.snap(selection.anchor);
                selection.head = reader.snap(selection.head);
            }
        }
        self.stale = false;
        self.normalize();
    }

    /// Keeps the primary first and the rest in order, merging selections
    /// that overlap and carets that meet.
    fn normalize(&mut self) {
        if self.selections.len() < 2 {
            return;
        }
        let mut all: Vec<(Selection, bool)> = self
            .selections
            .iter()
            .enumerate()
            .map(|(at, selection)| (*selection, at == 0))
            .collect();
        all.sort_by_key(|(selection, _)| (selection.range().start, selection.range().end));
        let mut merged: Vec<(Selection, bool)> = Vec::with_capacity(all.len());
        for (selection, primary) in all {
            let range = selection.range();
            if let Some((last, last_primary)) = merged.last_mut() {
                let kept = last.range();
                let touching = range.start == kept.end && (selection.is_empty() || last.is_empty());
                if range.start < kept.end || range.start == kept.start || touching {
                    let union = kept.start..kept.end.max(range.end);
                    let forward = if primary {
                        selection.anchor <= selection.head
                    } else {
                        last.anchor <= last.head
                    };
                    let (anchor, head) =
                        if forward { (union.start, union.end) } else { (union.end, union.start) };
                    *last = Selection::new(anchor, head);
                    *last_primary |= primary;
                    continue;
                }
            }
            merged.push((selection, primary));
        }
        let at = merged.iter().position(|(_, primary)| *primary).unwrap_or(0);
        let primary = merged.remove(at).0;
        self.selections =
            std::iter::once(primary).chain(merged.into_iter().map(|(s, _)| s)).collect();
    }

    /// Replaces the selections, as a person's click or key does.
    fn choose(&mut self, selections: Vec<Selection>) {
        if selections != self.selections {
            self.steps.moved();
        }
        self.selections = selections;
        self.composition = None;
        self.normalize();
    }

    /// Replaces each selection with `text`.
    fn insert(
        &mut self,
        cx: &mut Cx<'_, '_>,
        text: &str,
        kind: ChangeKind,
        now: Duration,
    ) -> Option<Changes> {
        self.composition = None;
        let edits = self
            .selections
            .iter()
            .map(|selection| (selection.range(), text.to_owned(), text.len()))
            .collect();
        self.make(cx, edits, kind, now)
    }

    /// Shows `composition` at the primary cursor; a selection is deleted
    /// first, as typing would replace it.
    fn compose(
        &mut self,
        cx: &mut Cx<'_, '_>,
        composition: Composition,
        now: Duration,
    ) -> Option<Changes> {
        if composition.text.is_empty() {
            self.composition = None;
            return None;
        }
        let edits: Vec<_> = self
            .selections
            .iter()
            .filter(|selection| !selection.is_empty())
            .map(|selection| (selection.range(), String::new(), 0))
            .collect();
        let changes = if edits.is_empty() {
            None
        } else {
            self.make(cx, edits, ChangeKind::InputMethod, now)
        };
        let cursor = composition.cursor.filter(|cursor| {
            cursor.start <= cursor.end
                && cursor.end <= composition.text.len()
                && composition.text.is_char_boundary(cursor.start)
                && composition.text.is_char_boundary(cursor.end)
        });
        self.composition = Some(Composition { text: composition.text, cursor });
        changes
    }

    /// Deletes each selection, or the unit before or after each cursor.
    fn delete(
        &mut self,
        cx: &mut Cx<'_, '_>,
        unit: Unit,
        forward: bool,
        now: Duration,
    ) -> Option<Changes> {
        self.composition = None;
        let edits = self
            .selections
            .iter()
            .map(|selection| {
                let range = if selection.is_empty() {
                    cx.deletion(selection.head_pos(), unit, forward)
                } else {
                    selection.range()
                };
                (range, String::new(), 0)
            })
            .collect();
        self.make(cx, edits, ChangeKind::Delete, now)
    }

    /// An input method's deletion of characters around the primary
    /// selection, which stays.
    fn delete_around(
        &mut self,
        cx: &mut Cx<'_, '_>,
        before: usize,
        after: usize,
        now: Duration,
    ) -> Option<Changes> {
        self.composition = None;
        let selected = self.selections[0].range();
        let start = cx.reader.chars_before(selected.start, before);
        let end = cx.reader.chars_after(selected.end, after);
        let mut changes = Vec::new();
        if start < selected.start {
            changes.push(Change { range: start..selected.start, text: String::new() });
        }
        if end > selected.end {
            changes.push(Change { range: selected.end..end, text: String::new() });
        }
        if changes.is_empty() {
            return None;
        }
        let starts_new_step = self.steps.starts_new_step(ChangeKind::InputMethod, now, || false);
        self.steps.record(ChangeKind::InputMethod, now, "");
        map_selections(&mut self.selections, &changes, false);
        for selection in &mut self.selections {
            selection.goal = None;
            selection.affinity = Affinity::Downstream;
        }
        self.stale = true;
        self.normalize();
        Some(Changes { changes, kind: ChangeKind::InputMethod, starts_new_step })
    }

    /// The control's own changes, such as a replace or a completion, with
    /// their ranges moved onto grapheme boundaries and any that overlap
    /// the one before dropped.
    fn replace(
        &mut self,
        cx: &mut Cx<'_, '_>,
        changes: Vec<Change>,
        kind: ChangeKind,
        now: Duration,
    ) -> Option<Changes> {
        self.composition = None;
        let mut snapped: Vec<Change> = changes
            .into_iter()
            .map(|change| {
                let start = cx.reader.snap(change.range.start);
                let end = cx.reader.snap(change.range.end.max(change.range.start));
                Change { range: start..end.max(start), text: change.text }
            })
            .filter(|change| !change.range.is_empty() || !change.text.is_empty())
            .collect();
        snapped.sort_by_key(|change| change.range.start);
        let mut apart: Vec<Change> = Vec::with_capacity(snapped.len());
        for change in snapped {
            if apart.last().is_some_and(|last| {
                change.range.start < last.range.end
                    || (change.range.is_empty()
                        && change.range.start == last.range.end
                        && last.range.is_empty())
            }) {
                continue;
            }
            apart.push(change);
        }
        if apart.is_empty() {
            return None;
        }
        let starts_new_step = self.steps.starts_new_step(kind, now, || false);
        let inserted: String = apart.iter().map(|change| change.text.as_str()).collect();
        self.steps.record(kind, now, &inserted);
        map_selections(&mut self.selections, &apart, true);
        for selection in &mut self.selections {
            selection.goal = None;
            selection.affinity = Affinity::Downstream;
        }
        self.stale = true;
        self.normalize();
        Some(Changes { changes: apart, kind, starts_new_step })
    }

    /// Makes `edits`, one for each selection in order: a range, its new
    /// text, and where in that text the selection's caret goes. Edits that
    /// overlap join.
    fn make(
        &mut self,
        cx: &mut Cx<'_, '_>,
        edits: Vec<(Range<usize>, String, usize)>,
        kind: ChangeKind,
        now: Duration,
    ) -> Option<Changes> {
        let count = edits.len();
        let mut order: Vec<_> = edits.into_iter().enumerate().collect();
        order.sort_by_key(|(_, (range, ..))| (range.start, range.end));
        // Each edit's change, and its caret's place in that change's text.
        let mut changes: Vec<Change> = Vec::with_capacity(count);
        let mut carets = vec![(0, 0); count];
        for (at, (range, text, caret)) in order {
            if let Some(last) = changes.last_mut()
                && range.start < last.range.end
            {
                last.range.end = last.range.end.max(range.end);
                let base = last.text.len();
                last.text.push_str(&text);
                carets[at] = (changes.len() - 1, base + caret);
                continue;
            }
            carets[at] = (changes.len(), caret);
            changes.push(Change { range, text });
        }
        if changes.iter().all(|change| change.range.is_empty() && change.text.is_empty()) {
            return None;
        }
        let typed = (kind == ChangeKind::Typing).then(|| changes[carets[0].0].text.clone());
        let head = self.selections[0].range().start;
        let starts_new_step = self.steps.starts_new_step(kind, now, || {
            typed.as_deref().is_some_and(|typed| cx.reader.word_ends_before(head, typed))
        });
        let inserted: String = changes.iter().map(|change| change.text.as_str()).collect();
        self.steps.record(kind, now, &inserted);
        let mut starts = Vec::with_capacity(changes.len());
        let mut shift: isize = 0;
        for change in &changes {
            starts.push(change.range.start.saturating_add_signed(shift));
            shift += signed(change.text.len()) - signed(change.range.len());
        }
        self.selections = carets
            .iter()
            .map(|&(change, caret)| Selection::caret(starts[change] + caret))
            .collect();
        // Text put in can join the character beside it, as a mark typed
        // before a mark does; the next intent moves the cursor out of it.
        self.stale = true;
        self.grain = None;
        self.normalize();
        let changes: Vec<Change> = changes
            .into_iter()
            .filter(|change| !change.range.is_empty() || !change.text.is_empty())
            .collect();
        Some(Changes { changes, kind, starts_new_step })
    }

    /// Moves each cursor by `motion`.
    fn move_by(&mut self, cx: &mut Cx<'_, '_>, motion: Motion, extend: bool) {
        let movement = self.movement;
        let before = self.selections.clone();
        let vertical =
            matches!(motion, Motion::Up | Motion::Down | Motion::PageUp(_) | Motion::PageDown(_));
        let moved: Vec<Selection> = self
            .selections
            .iter()
            .map(|selection| {
                let (pos, goal) = cx.motion(*selection, motion, extend, movement);
                Selection {
                    anchor: if extend { selection.anchor } else { pos.offset },
                    head: pos.offset,
                    goal: if vertical { goal } else { None },
                    affinity: pos.affinity,
                }
            })
            .collect();
        self.selections = moved;
        self.grain = None;
        self.composition = None;
        self.normalize();
        if self.selections != before {
            self.steps.moved();
        }
    }

    /// Extends the primary selection to the pointer, by the unit a double
    /// or triple click chose.
    fn drag(&mut self, cx: &mut Cx<'_, '_>, to: Point) {
        let pos = cx.hit(to);
        let mut selection = self.selections[0];
        match self.grain.clone() {
            Some((unit, chosen)) if unit != Unit::Character => {
                let range = cx.around(unit, pos);
                if range.start < chosen.start {
                    selection = Selection::new(chosen.end, range.start);
                } else {
                    selection = Selection::new(chosen.start, range.end.max(chosen.end));
                }
            }
            _ => {
                selection.head = pos.offset;
                selection.affinity = pos.affinity;
                selection.goal = None;
            }
        }
        self.choose(vec![selection]);
    }
}

/// Where the composition shows: the primary cursor and the text composed.
/// The control's [`Layouts`] keeps one to lay out the paragraph that holds
/// it while the core acts.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Splice {
    at: Option<(usize, String, Option<Range<usize>>)>,
}

impl Splice {
    /// As [`Editing::shown`].
    #[must_use]
    pub fn shown<'t>(
        &self,
        text: &'t str,
        paragraph: Range<usize>,
    ) -> (Cow<'t, str>, Option<Range<usize>>) {
        match &self.at {
            Some((head, composed, _)) if paragraph.start <= *head && *head <= paragraph.end => {
                let local = floor_char(text, head - paragraph.start);
                let mut shown = String::with_capacity(text.len() + composed.len());
                shown.push_str(&text[..local]);
                shown.push_str(composed);
                shown.push_str(&text[local..]);
                (Cow::Owned(shown), Some(local..local + composed.len()))
            }
            _ => (Cow::Borrowed(text), None),
        }
    }

    /// The primary cursor, while composing.
    fn head(&self) -> Option<usize> {
        self.at.as_ref().map(|(head, ..)| *head)
    }

    /// The bytes of the composition, while composing.
    fn composed(&self) -> usize {
        self.at.as_ref().map_or(0, |(_, composed, _)| composed.len())
    }
}

/// Each selection's anchor and head mapped through `changes`, sorted and
/// apart, in one walk over the marks in order beside the changes (section
/// 14.6), so ten thousand cursors follow ten thousand changes in twenty
/// thousand steps. A mark where an insertion is made stays before it,
/// unless `after_insertions`.
fn map_selections(selections: &mut [Selection], changes: &[Change], after_insertions: bool) {
    let mut marks: Vec<(usize, usize)> = Vec::with_capacity(selections.len() * 2);
    for (at, selection) in selections.iter().enumerate() {
        marks.push((selection.anchor, 2 * at));
        marks.push((selection.head, 2 * at + 1));
    }
    marks.sort_unstable();
    let mut shift: isize = 0;
    let mut next = 0;
    for (offset, mark) in marks {
        while let Some(change) = changes.get(next)
            && change.range.end < offset
        {
            shift += signed(change.text.len()) - signed(change.range.len());
            next += 1;
        }
        let mapped = match changes.get(next) {
            Some(change) if offset >= change.range.start => {
                let Range { start, end } = change.range;
                if offset == start && (start != end || !after_insertions) {
                    offset.saturating_add_signed(shift)
                } else {
                    start.saturating_add_signed(shift) + change.text.len()
                }
            }
            _ => offset.saturating_add_signed(shift),
        };
        let selection = &mut selections[mark / 2];
        if mark % 2 == 0 {
            selection.anchor = mapped;
        } else {
            selection.head = mapped;
        }
    }
}

/// `offset` mapped through `changes`, sorted and apart, one change after
/// another: the reference the tests hold [`map_selections`] to. An offset
/// where an insertion is made stays before it, unless `after_insertions`.
#[cfg(test)]
fn map(offset: usize, changes: &[Change], after_insertions: bool) -> usize {
    let mut shift: isize = 0;
    for change in changes {
        let Range { start, end } = change.range;
        if offset < start {
            break;
        }
        let new_end = start.saturating_add_signed(shift) + change.text.len();
        if offset == start && start == end {
            return if after_insertions { new_end } else { offset.saturating_add_signed(shift) };
        }
        if offset == start {
            return offset.saturating_add_signed(shift);
        }
        if offset <= end {
            return new_end;
        }
        shift += signed(change.text.len()) - signed(change.range.len());
    }
    offset.saturating_add_signed(shift)
}

/// A length as a signed number of bytes.
fn signed(len: usize) -> isize {
    isize::try_from(len).unwrap_or(isize::MAX)
}

/// Whether two sets of changes change the same text the same way.
fn same_changes(one: &Changes, other: &Changes) -> bool {
    one.changes == other.changes
}
