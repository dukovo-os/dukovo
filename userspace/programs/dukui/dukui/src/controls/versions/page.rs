// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The rows in view, put together once in each layout.
//!
//! What is in view hangs on one row, the first that shows, and on how far that
//! is scrolled out. Rows that come into view are measured, and one that turns
//! out taller than was guessed then moves nothing above it that a person
//! reads.

use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use dukui_render::geometry::{Point, Rect, Size};
use dukui_text::{Laid, TextStyle};

use super::Heading;
use super::does::{Does, Opening};
use super::lanes::{Lane, PAD};
use super::rows::{Row, RowKind};
use super::texts::{LaidLine, style};
use super::widget::VersionsWidget;
use crate::Text;
use crate::collection::heights::Heights;
use crate::controls::look::Shown;
use crate::versions::{LineBreak, Side, VersionPart};
use crate::widget::{Constraints, LayoutCx};

/// How tall the row of a heading or a fold is, as a control is.
pub(super) const BAR: f64 = 24.0;

/// How many lines a press opens of a fold.
pub(super) const OPENS: usize = 20;

/// How tall a note is taken to be until it is measured.
const NOTE: f64 = 80.0;

/// The room between two notes, and around those of a row.
const AROUND_NOTE: f64 = 6.0;

/// How often the rows in view are found again when heights that were guessed
/// turn out otherwise. Each time more of them are known.
const TRIES: usize = 4;

/// What became of a line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Tone {
    Same,
    Added,
    Removed,
    /// It stands at the line of this number on the other side.
    Moved(usize),
}

/// A line of text in view.
pub(super) struct Cell {
    /// Which of the lanes it is in.
    pub(super) lane: usize,
    pub(super) side: Side,
    pub(super) line: usize,
    pub(super) tone: Tone,
    /// The words that changed in it, in bytes from its start.
    pub(super) words: Rc<[Range<usize>]>,
    pub(super) laid: LaidLine,
    /// How the line ends, where that is another way than in the other
    /// version: nothing else there may have changed.
    pub(super) end: Option<(Text, Arc<Laid>)>,
}

/// Something in a row that does something, but for the boxes of lines.
pub(super) struct Control {
    pub(super) does: Does,
    /// Where it is, in the widget.
    pub(super) place: Rect,
    /// Its words, but for a box.
    pub(super) words: Option<Arc<Laid>>,
    pub(super) name: Text,
    pub(super) state: Shown,
}

/// Words of the view's own, laid out, and where they stand in the widget.
pub(super) type LaidWords = (Text, Arc<Laid>, Point);

/// A row in view.
pub(super) struct ShownRow {
    pub(super) at: usize,
    pub(super) row: Row,
    /// Where it begins, in the widget.
    pub(super) top: f64,
    /// How high it is, without the notes under it.
    pub(super) height: f64,
    /// A line of text on each side it has one on.
    pub(super) cells: Vec<Cell>,
    pub(super) controls: Vec<Control>,
    /// The words of a heading or a fold, and how they are laid out.
    pub(super) words: Option<LaidWords>,
    pub(super) heading: Option<Heading>,
}

impl ShownRow {
    /// The line of a side in it that shows, or for a line that is the same in
    /// both versions the one that stands for it.
    pub(super) fn cell(&self, side: Side) -> Option<&Cell> {
        let own = self.cells.iter().find(|cell| cell.side == side);
        own.or_else(|| self.cells.first().filter(|_| self.row.kind == RowKind::Same))
    }
}

impl VersionsWidget {
    /// The heights of the rows before they are measured.
    pub(super) fn guess_heights(&self) -> Heights {
        let line = self.texts.line_height();
        let notes = |at: usize| self.notes.get(&at).map_or(0.0, |notes| notes.len() as f64 * NOTE);
        let Some(letters) = self.wraps_at() else {
            let mut heights = Heights::new(self.rows.len(), line);
            for at in self.rows.bars() {
                heights.measure(at, BAR + notes(at));
            }
            for at in self.notes.keys().filter(|at| self.rows.row(**at).has_text()) {
                heights.measure(*at, line + notes(*at));
            }
            return heights;
        };
        let lines = |side: Side, line: Option<usize>| {
            let bytes = line.map_or(0, |line| self.kind.versions.text(side).range(line).len());
            (bytes as f64 / letters).ceil().max(1.0)
        };
        let guessed: Vec<f64> = (self.rows.iter().enumerate())
            .map(|(at, row)| {
                let own = if row.has_text() {
                    line * lines(Side::Old, row.old).max(lines(Side::New, row.new))
                } else {
                    BAR
                };
                own + notes(at)
            })
            .collect();
        Heights::of(guessed.into_iter(), line)
    }

    /// How far down the rows are scrolled.
    pub(super) fn scrolled(&self) -> f64 {
        self.heights.top(self.first.0) + self.first.1
    }

    /// How far down they scroll.
    pub(super) fn limit(&self) -> f64 {
        (self.heights.total() - self.view.height()).max(0.0)
    }

    /// Scrolls so that the view begins at `y` of the rows. Returns whether
    /// that moves it.
    pub(super) fn scroll_to(&mut self, y: f64) -> bool {
        let before = self.first;
        let y = y.clamp(0.0, self.limit());
        let row = self.heights.at(y);
        self.first = (row, y - self.heights.top(row));
        self.first != before
    }

    /// Finds what is in view from the first row on, and scrolls back where
    /// the rows end above the view's end.
    pub(super) fn fill(&mut self, cx: &mut LayoutCx<'_>) {
        for _ in 0..TRIES {
            self.scroll_to(self.scrolled());
            let bottom = self.show_rows(cx);
            let short = self.view.bottom() - bottom;
            if short <= 0.5 || self.first == (0, 0.0) {
                return;
            }
            self.scroll_to(self.scrolled() - short);
        }
    }

    /// Lays out the rows from the first in view down to the view's end.
    /// Returns where the last of them ends.
    fn show_rows(&mut self, cx: &mut LayoutCx<'_>) -> f64 {
        self.shown.clear();
        let mut top = self.view.top() - self.first.1;
        for at in self.first.0..self.rows.len() {
            if top >= self.view.bottom() {
                break;
            }
            let row = self.rows.row(at);
            let shown = if row.has_text() {
                self.text_row(cx, at, row, top)
            } else {
                self.bar_row(cx, at, row, top)
            };
            let notes = self.measure_notes(cx, at);
            let height = shown.height + notes;
            self.heights.measure(at, height);
            self.shown.push(shown);
            top += height;
        }
        top
    }

    /// The lines of text of row `at`, which begins at `top`.
    fn text_row(&mut self, cx: &LayoutCx<'_>, at: usize, row: Row, top: f64) -> ShownRow {
        let sides: &[Side] = match row {
            // In one lane a line that is the same shows as it is today.
            Row { new: Some(_), .. } if self.lanes.len() == 1 => &[Side::New],
            _ => &[Side::Old, Side::New],
        };
        let mut cells = Vec::with_capacity(2);
        for side in sides {
            let Some(line) = row.line(*side) else { continue };
            let lane = (self.lanes.len() - 1).min(*side as usize);
            let across = self.across..self.across + self.lanes[lane].text_width();
            // A very long line is laid out where it is in view.
            let down = (self.view.top() - top).max(0.0)..(self.view.bottom() - top).max(1.0);
            let laid = self.texts.line(&self.kind.versions, (*side, line), &down, &across);
            let (tone, words) = self.look_of(row, *side, line);
            let end = match row.kind {
                RowKind::Changed(change) => self.line_end(change, *side, line),
                _ => None,
            };
            let end = end.map(|end| {
                let laid = cx.line(&cx.words(&end), &TextStyle::caption(), None);
                (end, laid)
            });
            cells.push(Cell { lane, side: *side, line, tone, words, laid, end });
        }
        let tallest = cells.iter().map(|cell| cell.laid.height).fold(0.0, f64::max);
        ShownRow {
            at,
            row,
            top,
            height: tallest.max(self.texts.line_height()),
            cells,
            controls: Vec::new(),
            words: None,
            heading: None,
        }
    }

    /// What became of a line, and the words that changed in it.
    fn look_of(&mut self, row: Row, side: Side, line: usize) -> (Tone, Rc<[Range<usize>]>) {
        let none = || Rc::new([]);
        let RowKind::Changed(change) = row.kind else { return (Tone::Same, none()) };
        let versions = &self.kind.versions;
        if let Some(block) = versions.moved(side, line) {
            let (own, other) = match side {
                Side::Old => (&block.old, &block.new),
                Side::New => (&block.new, &block.old),
            };
            // A block is as long at both places.
            let there = other.start + (line - own.start).min(other.len().saturating_sub(1));
            return (Tone::Moved(there), none());
        }
        let tone = if side == Side::Old { Tone::Removed } else { Tone::Added };
        (tone, self.words.of(versions, change, (side, line)))
    }

    /// How a line of change `change` ends, where the line that it became ends
    /// otherwise, or for one that became none the other version's first line.
    fn line_end(&mut self, change: usize, side: Side, line: usize) -> Option<Text> {
        let versions = &self.kind.versions;
        let pair = self.words.pair(versions, change, (side, line));
        let other = versions.text(side.other());
        let usual = pair.or((other.lines() > 0).then_some(0)).map(|line| other.break_of(line));
        match versions.text(side).break_of(line) {
            LineBreak::None if usual != Some(LineBreak::None) => {
                Some(Text::message("dukui-diff-no-line-end"))
            }
            LineBreak::ReturnFeed if usual == Some(LineBreak::Feed) => Some(Text::data("CRLF")),
            LineBreak::Feed if usual == Some(LineBreak::ReturnFeed) => Some(Text::data("LF")),
            _ => None,
        }
    }

    /// The heading or the fold of row `at`, which begins at `top`.
    fn bar_row(&mut self, cx: &LayoutCx<'_>, at: usize, row: Row, top: f64) -> ShownRow {
        let hidden = self.rows.hidden(at);
        let (controls, words, heading) = match row.kind {
            RowKind::Heading(part) => self.heading_row(cx, part, hidden, top),
            RowKind::Fold(gap) => {
                let (controls, words) = self.fold_row(cx, gap, hidden, top);
                (controls, words, None)
            }
            RowKind::Same | RowKind::Changed(_) => (Vec::new(), None, None),
        };
        if self.cursor.row == at {
            // It may offer less than when the keyboard came to it.
            self.cursor.control = self.cursor.control.min(controls.len().saturating_sub(1));
        }
        ShownRow { at, row, top, height: BAR, cells: Vec::new(), controls, words, heading }
    }

    /// The heading of part `part`, which hides `hidden` lines: the box for all
    /// of its lines, its words, how many lines are left out before it, and its
    /// command at the end.
    fn heading_row(&self, cx: &LayoutCx<'_>, part: usize, hidden: usize, top: f64) -> Bar {
        let Some(make) = &self.kind.headings else { return (Vec::new(), None, None) };
        let heading = make(&self.kind.versions.parts()[part]);
        let words = cx.words(&heading.words);
        let mut controls = Vec::new();
        let lane = self.lanes[0];
        let mut left = lane.left + PAD;
        if self.kind.ticks.is_some() {
            left = lane.numbers;
            // A finger needs more room than the box has.
            let place = Rect::new(Point::new(lane.left, top), Size::new(left - lane.left, BAR));
            controls.push(Control {
                does: Does::TickPart(part),
                place,
                words: None,
                name: heading.words.clone(),
                state: self.can_tick.clone(),
            });
        }
        let mut right = self.view.right();
        let command = heading.act.as_ref().map(|act| {
            let label = cx.env().label(&*act.command);
            let laid = cx.line(&label, &TextStyle::body(), None);
            let (place, state) = (at_end(&laid, top, right), Shown::of(cx.env(), act));
            right = place.left();
            let name = Text::data(&label);
            Control { does: Does::Command(part), place, words: Some(laid), name, state }
        });
        let left_out = (hidden > 0).then(|| {
            let words = Text::message("dukui-diff-left-out").arg("lines", hidden);
            let laid = cx.line(&cx.words(&words), &TextStyle::caption(), None);
            let place = at_end(&laid, top, right);
            right = place.left();
            let name = Text::message("dukui-diff-show-left-out").arg("lines", hidden);
            (laid, place, name)
        });
        let laid = cx.line(&words, &style(), Some((right - PAD - left).max(0.0)));
        if let Some((words, mut place, name)) = left_out {
            // It stands after the words, which are cut where there is no room
            // for both.
            place.origin.x = place.left().min(left + laid.size().width.ceil() + PAD);
            let does = Does::Open(part, Opening::All);
            controls.push(Control { does, place, words: Some(words), name, state: FREE });
        }
        controls.extend(command);
        let words = (heading.words.clone(), laid, Point::new(left, top));
        (controls, Some(words), Some(heading))
    }

    fn fold_row(
        &self,
        cx: &LayoutCx<'_>,
        gap: usize,
        hidden: usize,
        top: f64,
    ) -> (Vec<Control>, Option<LaidWords>) {
        let mut ways = vec![Opening::All];
        if hidden > OPENS {
            // At the text's start there is nothing above the fold to go on
            // from, and at its end nothing below.
            if gap < self.kind.versions.parts().len() {
                ways.push(Opening::Below);
            }
            if gap > 0 {
                ways.push(Opening::Above);
            }
        }
        let mut controls = Vec::new();
        let mut right = self.view.right();
        for way in ways {
            let name = way.words();
            let laid = cx.line(&cx.words(&name), &TextStyle::body(), None);
            let place = at_end(&laid, top, right);
            right = place.left();
            let does = Does::Open(gap, way);
            controls.push(Control { does, place, words: Some(laid), name, state: FREE });
        }
        // They were put from the end on.
        controls.reverse();
        let words = Text::message("dukui-diff-same-lines").arg("lines", hidden);
        let left = self.lanes[0].left + PAD;
        let room = (right - PAD - left).max(0.0);
        let laid = cx.line(&cx.words(&words), &TextStyle::body(), Some(room));
        (controls, Some((words, laid, Point::new(left, top))))
    }

    /// Measures the notes under row `at`, and returns how high they are with
    /// the room around them.
    fn measure_notes(&mut self, cx: &mut LayoutCx<'_>, at: usize) -> f64 {
        let Some(notes) = self.notes.get(&at) else { return 0.0 };
        let mut ends = [0.0, 0.0];
        for index in notes {
            let lane = self.lane_of_note(*index);
            let (left, right) = self.note_room(lane);
            let size = cx.measure(*index, Constraints::width((right - left).max(1.0)));
            self.note_places.insert(*index, (ends[lane] + AROUND_NOTE, size));
            ends[lane] += size.height + AROUND_NOTE;
        }
        let end: f64 = ends[0].max(ends[1]);
        end + AROUND_NOTE
    }

    fn lane_of_note(&self, index: usize) -> usize {
        let side = self.kind.notes.get(index).map_or(Side::New, |(side, _)| *side);
        (self.lanes.len() - 1).min(side as usize)
    }

    /// Where the notes of a lane are across: from its signs to its end.
    fn note_room(&self, lane: usize) -> (f64, f64) {
        let Lane { sign, right, .. } = self.lanes[lane];
        (sign, right - PAD)
    }

    /// Puts the notes of the rows in view in their places. The others get
    /// none and do not show.
    pub(super) fn place_notes(&self, cx: &mut LayoutCx<'_>) {
        for shown in &self.shown {
            for index in self.notes.get(&shown.at).into_iter().flatten() {
                let Some((down, size)) = self.note_places.get(index) else { continue };
                let (left, _) = self.note_room(self.lane_of_note(*index));
                // A child's place is from the start side of the window's way.
                let from = match cx.direction() {
                    crate::window_tree::env::Direction::LeftToRight => left,
                    crate::window_tree::env::Direction::RightToLeft => {
                        self.size.width - left - size.width
                    }
                };
                cx.place(*index, Point::new(from, shown.top + shown.height + down), *size);
            }
        }
    }

    /// The part that is the `at`th of the text.
    pub(super) fn part(&self, at: usize) -> Option<&VersionPart> {
        self.kind.versions.parts().get(at)
    }
}

/// The parts of a row that is no text.
type Bar = (Vec<Control>, Option<LaidWords>, Option<Heading>);

/// The state of what shows more of the texts, which the app is not asked about.
const FREE: Shown = Shown { available: true, reason: None };

/// The place of a button of `words` in the row at `top`, so that it ends at
/// `right`.
fn at_end(words: &Laid, top: f64, right: f64) -> Rect {
    let wide = words.size().width.ceil() + 2.0 * PAD;
    Rect::new(Point::new(right - wide, top), Size::new(wide, BAR))
}
