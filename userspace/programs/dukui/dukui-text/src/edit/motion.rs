// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Moving a cursor: through the places it stops on each line as drawn,
//! through the text's order, by words, lines and pages, and to where a
//! point lands; and the ranges a deletion and a selection by unit take.

use std::ops::Range;

use dukui_render::geometry::Point;

use super::geometry::{Affinity, Para, Pos};
use super::segment::Reader;
use super::{Layouts, Motion, Movement, Selection, Unit};

/// What one intent reads: the source, the layouts, and where the
/// composition was shown when they were laid out.
pub(crate) struct Cx<'a, 'l> {
    pub(crate) reader: Reader<'a>,
    layouts: &'l mut dyn Layouts,
    shown: Option<(usize, usize)>,
}

impl<'a, 'l> Cx<'a, 'l> {
    pub(crate) fn new(
        reader: Reader<'a>,
        layouts: &'l mut dyn Layouts,
        shown: Option<(usize, usize)>,
    ) -> Cx<'a, 'l> {
        Cx { reader, layouts, shown }
    }

    /// The layout of the paragraph `range`.
    fn para(&mut self, range: Range<usize>) -> Para {
        let (laid, top) = self.layouts.laid(range.clone());
        Para::new(range, laid, top, self.shown)
    }

    /// The layout of the paragraph that holds `offset`.
    pub(crate) fn para_at(&mut self, offset: usize) -> Para {
        let range = self.reader.paragraph(offset);
        self.para(range)
    }

    /// `pos` moved onto a grapheme boundary if it is not on one.
    fn snapped(&mut self, pos: Pos) -> Pos {
        let offset = self.reader.snap(pos.offset);
        if offset == pos.offset { pos } else { Pos::downstream(offset) }
    }

    /// Where a click at `at`, in the text coordinates, puts the cursor.
    pub(crate) fn hit(&mut self, at: Point) -> Pos {
        let range = self.layouts.paragraph_at(at.y);
        let para = self.para(range);
        let line = para.line_at(at.y);
        let pos = para.hit(at.x, line);
        self.snapped(pos)
    }

    /// Where `motion` takes `selection`'s cursor, and the x a run of Up
    /// and Down keeps to.
    pub(crate) fn motion(
        &mut self,
        selection: Selection,
        motion: Motion,
        extend: bool,
        movement: Movement,
    ) -> (Pos, Option<f64>) {
        // A line as laid out may break inside a character where it must,
        // and then its edges are moved onto the character's.
        let (pos, goal) = self.unsnapped(selection, motion, extend, movement);
        (self.snapped(pos), goal)
    }

    fn unsnapped(
        &mut self,
        selection: Selection,
        motion: Motion,
        extend: bool,
        movement: Movement,
    ) -> (Pos, Option<f64>) {
        let head = selection.head_pos();
        match motion {
            Motion::Left | Motion::Right => {
                let right = motion == Motion::Right;
                if !extend && !selection.is_empty() {
                    // A selection collapses to its end the arrow points
                    // to, in the paragraph's direction.
                    let toward_end = right != self.para_at(head.offset).rtl();
                    let range = selection.range();
                    return (
                        Pos::downstream(if toward_end { range.end } else { range.start }),
                        None,
                    );
                }
                let pos = match movement {
                    Movement::Visual => self.visual(head, right),
                    Movement::Logical => self.logical(head, right),
                };
                (pos, None)
            }
            Motion::WordLeft | Motion::WordRight => {
                let forward = (motion == Motion::WordRight) != self.para_at(head.offset).rtl();
                let offset =
                    if forward { self.word_end(head.offset) } else { self.word_start(head.offset) };
                (Pos::downstream(offset), None)
            }
            Motion::LineStart | Motion::LineEnd => {
                let para = self.para_at(head.offset);
                let (line, _) = para.place(head);
                let range = para.line_range(line);
                let pos = if motion == Motion::LineStart {
                    Pos::downstream(range.start)
                } else {
                    Pos::upstream(range.end)
                };
                (pos, None)
            }
            Motion::Up | Motion::Down => self.vertical(selection, motion == Motion::Down),
            Motion::PageUp(height) => self.page(selection, -height.abs()),
            Motion::PageDown(height) => self.page(selection, height.abs()),
            Motion::Start => (Pos::downstream(0), None),
            Motion::End => (Pos::downstream(self.reader.len()), None),
        }
    }

    /// One character left or right as the text is drawn: to the next
    /// place the cursor stops on the line, past places at the same offset
    /// and inside a character, and on to the next line at a line's end.
    fn visual(&mut self, start: Pos, right: bool) -> Pos {
        let mut para = self.para_at(start.offset);
        let mut pos = start;
        // A line has a place at each edge of each cluster, and every step
        // reaches a new one, so a few more steps than the line's places
        // always arrive.
        let limit = para.laid.cells.len() + 8;
        let mut arrived = false;
        for _ in 0..limit {
            let Some((next, next_para)) = self.visual_step(para, pos, right) else {
                return start;
            };
            pos = next;
            para = next_para;
            if pos.offset != start.offset && self.reader.piece(pos.offset).is_boundary(pos.offset) {
                arrived = true;
                break;
            }
        }
        if !arrived {
            return start;
        }
        // At a soft line break, the cursor shows at the next line's start,
        // as typing there extends it.
        let (line, _) = para.place(pos);
        if pos.affinity == Affinity::Upstream
            && line + 1 < para.lines()
            && pos.offset == para.line_range(line).end
        {
            return Pos::downstream(pos.offset);
        }
        pos
    }

    /// The place beside `pos` on its line, or the first place on the line
    /// it goes on to, with that line's paragraph.
    fn visual_step(&mut self, para: Para, pos: Pos, right: bool) -> Option<(Pos, Para)> {
        let (line, x) = para.place(pos);
        let stops = para.stops(line);
        let mut at = 0;
        for (index, stop) in stops.iter().enumerate() {
            let nearer = (stop.0 - x).abs() < (stops[at].0 - x).abs();
            if nearer || ((stop.0 - x).abs() == (stops[at].0 - x).abs() && stop.1 == pos) {
                at = index;
            }
        }
        if right && at + 1 < stops.len() {
            return Some((stops[at + 1].1, para));
        }
        if !right && at > 0 {
            return Some((stops[at - 1].1, para));
        }
        // A line's end in the direction of travel: lines follow in the
        // text's order, so the next line comes after a left-to-right
        // paragraph's right end and a right-to-left one's left end.
        let later = right != para.rtl();
        let (para, line) = if later {
            if line + 1 < para.lines() {
                (para, line + 1)
            } else {
                let next = self.reader.next_paragraph(&para.range)?;
                (self.para(next), 0)
            }
        } else if line > 0 {
            (para, line - 1)
        } else {
            let previous = self.reader.previous_paragraph(&para.range)?;
            let para = self.para(previous);
            let last = para.lines() - 1;
            (para, last)
        };
        let stops = para.stops(line);
        let stop = if right { stops[0] } else { stops[stops.len() - 1] };
        Some((stop.1, para))
    }

    /// One character on through the text's order: forward when the arrow
    /// points the paragraph's way.
    fn logical(&mut self, start: Pos, right: bool) -> Pos {
        let forward = right != self.para_at(start.offset).rtl();
        Pos::downstream(if forward { self.next(start.offset) } else { self.previous(start.offset) })
    }

    /// The character boundary after `offset`, across a line break.
    fn next(&mut self, offset: usize) -> usize {
        let piece = self.reader.piece(offset);
        if offset < piece.range.end {
            piece.next(offset)
        } else {
            self.reader.after_break(&piece.range)
        }
    }

    /// The character boundary before `offset`, across a line break.
    fn previous(&mut self, offset: usize) -> usize {
        let piece = self.reader.piece(offset);
        if offset > piece.range.start {
            piece.previous(offset)
        } else if offset > 0 {
            self.reader.before_break(&piece.range)
        } else {
            0
        }
    }

    /// The end of the word after `offset`: in the next paragraph when the
    /// cursor ends its own.
    fn word_end(&mut self, offset: usize) -> usize {
        let piece = self.reader.piece(offset);
        if let Some(end) = piece.word_end_after(offset) {
            return end;
        }
        if offset < piece.range.end {
            return piece.range.end;
        }
        let Some(next) = self.reader.next_paragraph(&piece.range) else {
            return offset;
        };
        let piece = self.reader.piece(next.start);
        piece.word_end_after(next.start).unwrap_or(next.end)
    }

    /// The start of the word before `offset`: in the paragraph before when
    /// the cursor starts its own.
    fn word_start(&mut self, offset: usize) -> usize {
        let piece = self.reader.piece(offset);
        if let Some(start) = piece.word_start_before(offset) {
            return start;
        }
        if offset > piece.range.start {
            return piece.range.start;
        }
        let Some(previous) = self.reader.previous_paragraph(&piece.range) else {
            return offset;
        };
        let piece = self.reader.piece(previous.start);
        piece.word_start_before(previous.end).unwrap_or(previous.start)
    }

    /// A line up or down, keeping to the goal x: to the text's start above
    /// the first line, and its end below the last.
    fn vertical(&mut self, selection: Selection, down: bool) -> (Pos, Option<f64>) {
        let head = selection.head_pos();
        let para = self.para_at(head.offset);
        let (line, x) = para.place(head);
        let goal = selection.goal.unwrap_or(x);
        let target = if down {
            if line + 1 < para.lines() {
                Some((para, line + 1))
            } else {
                self.reader.next_paragraph(&para.range).map(|next| (self.para(next), 0))
            }
        } else if line > 0 {
            Some((para, line - 1))
        } else {
            self.reader.previous_paragraph(&para.range).map(|previous| {
                let para = self.para(previous);
                let last = para.lines() - 1;
                (para, last)
            })
        };
        let pos = match target {
            Some((para, line)) => {
                let pos = para.hit(goal, line);
                self.snapped(pos)
            }
            None if down => Pos::downstream(self.reader.len()),
            None => Pos::downstream(0),
        };
        (pos, Some(goal))
    }

    /// Up or down by `by`, keeping to the goal x.
    fn page(&mut self, selection: Selection, by: f64) -> (Pos, Option<f64>) {
        let head = selection.head_pos();
        let para = self.para_at(head.offset);
        let (line, x) = para.place(head);
        let goal = selection.goal.unwrap_or(x);
        let shape = para.line(line);
        let y = para.top + shape.top + shape.height / 2.0 + by;
        let range = self.layouts.paragraph_at(y);
        let para = self.para(range);
        let line = para.line_at(y);
        let pos = para.hit(goal, line);
        (self.snapped(pos), Some(goal))
    }

    /// The line as laid out that shows a cursor at `pos`, its ends on
    /// characters' edges where the line broke inside one.
    fn line_around(&mut self, pos: Pos) -> Range<usize> {
        let para = self.para_at(pos.offset);
        let (line, _) = para.place(pos);
        let line = para.line_range(line);
        self.reader.snap(line.start)..self.reader.snap(line.end)
    }

    /// What deleting `unit` before or after a cursor at `pos` takes; at a
    /// paragraph's edge, the line break there.
    pub(crate) fn deletion(&mut self, pos: Pos, unit: Unit, forward: bool) -> Range<usize> {
        let offset = pos.offset;
        let piece = self.reader.piece(offset);
        let range = piece.range.clone();
        let at_edge = if forward { offset >= range.end } else { offset <= range.start };
        if at_edge && unit != Unit::Document {
            return if forward {
                offset..self.reader.after_break(&range)
            } else if offset > 0 {
                self.reader.before_break(&range)..offset
            } else {
                offset..offset
            };
        }
        match (unit, forward) {
            (Unit::Character, false) => piece.backspace(offset)..offset,
            (Unit::Character, true) => offset..piece.next(offset),
            (Unit::Word, false) => piece.word_start_before(offset).unwrap_or(range.start)..offset,
            (Unit::Word, true) => offset..piece.word_end_after(offset).unwrap_or(range.end),
            (Unit::Line, _) => {
                let line = self.line_around(pos);
                let taken = if forward { offset..line.end } else { line.start..offset };
                if taken.is_empty() { self.deletion(pos, Unit::Character, forward) } else { taken }
            }
            (Unit::Paragraph, false) => range.start..offset,
            (Unit::Paragraph, true) => offset..range.end,
            (Unit::Document, false) => 0..offset,
            (Unit::Document, true) => offset..self.reader.len(),
        }
    }

    /// The unit around a cursor at `pos`: the character after it (before
    /// it at a paragraph's end), its word, its line as laid out, its
    /// paragraph, or the whole text.
    pub(crate) fn around(&mut self, unit: Unit, pos: Pos) -> Range<usize> {
        let offset = pos.offset;
        match unit {
            Unit::Character => {
                let piece = self.reader.piece(offset);
                if offset < piece.range.end {
                    offset..piece.next(offset)
                } else {
                    piece.previous(offset)..offset
                }
            }
            Unit::Word => self.reader.piece(offset).word_around(offset),
            Unit::Line => self.line_around(pos),
            Unit::Paragraph => self.reader.paragraph(offset),
            Unit::Document => 0..self.reader.len(),
        }
    }
}
