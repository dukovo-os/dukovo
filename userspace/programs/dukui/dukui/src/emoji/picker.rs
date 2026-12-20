// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the picker holds while it is open: its query, the cells that the
//! query leaves, laid in lines of [`COLUMNS`], and the one that Enter
//! picks. It knows nothing of windows or drawing; `host/emoji.rs` turns it
//! into pieces and its keys into calls here.

use std::ops::Range;

use super::data::{Group, Tone, data};

/// How many cells a line holds.
pub(crate) const COLUMNS: usize = 8;

/// How many lines of the list show at once.
pub(crate) const LINES: usize = 7;

/// What a titled part of the list holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Section {
    /// The person's recent picks.
    Recent,
    /// One of the groups.
    Group(Group),
}

/// One emoji or symbol the list shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Cell {
    /// What picking it commits.
    pub(crate) text: String,
    /// Its place in the data's entries, if the data has it.
    pub(crate) entry: Option<usize>,
    /// The skin tone `text` has, when the entry comes in tones.
    pub(crate) tone: Tone,
}

/// One line of the list.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Line {
    /// The title of the section whose cells follow.
    Title(Section),
    /// The cells at these places.
    Cells(Range<usize>),
}

/// A line of the list as it shows.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Row<'a> {
    Title(Section),
    /// The cells of the line, and the place of the first among all of them.
    Cells(&'a [Cell], usize),
}

/// How the choice moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Move {
    /// By cells along the lines: toward the end when the amount is
    /// positive.
    Along(isize),
    /// By lines, keeping the column.
    Down(isize),
    First,
    Last,
}

/// The picker's state.
#[derive(Debug)]
pub(crate) struct Picker {
    query: String,
    tone: Tone,
    recent: Vec<String>,
    cells: Vec<Cell>,
    lines: Vec<Line>,
    /// The cell Enter picks.
    chosen: usize,
    /// The first line that shows.
    top: usize,
}

impl Picker {
    /// A picker with an empty query, over the person's `recent` picks, the
    /// latest first, in `tone`.
    pub(crate) fn new(recent: Vec<String>, tone: Tone) -> Picker {
        let mut picker = Picker {
            query: String::new(),
            tone,
            recent,
            cells: Vec::new(),
            lines: Vec::new(),
            chosen: 0,
            top: 0,
        };
        picker.fill();
        picker
    }

    /// What was typed.
    pub(crate) fn query(&self) -> &str {
        &self.query
    }

    /// The skin tone the cells are shown in.
    pub(crate) fn tone(&self) -> Tone {
        self.tone
    }

    /// Whether the query leaves no cell.
    pub(crate) fn is_empty(&self) -> bool {
        self.cells.is_empty()
    }

    /// Adds what was `typed` to the query, leaving out control characters,
    /// and finds again.
    pub(crate) fn type_in(&mut self, typed: &str) {
        let before = self.query.len();
        self.query.extend(typed.chars().filter(|letter| !letter.is_control()));
        if self.query.len() != before {
            self.fill();
        }
    }

    /// Takes the last character off the query, and finds again.
    pub(crate) fn backspace(&mut self) {
        if self.query.pop().is_some() {
            self.fill();
        }
    }

    /// Shows the cells in `tone`, keeping the choice on the same emoji.
    pub(crate) fn set_tone(&mut self, tone: Tone) {
        let kept = self.cells.get(self.chosen).and_then(|cell| cell.entry);
        self.tone = tone;
        self.fill();
        if let Some(at) =
            kept.and_then(|entry| self.cells.iter().position(|c| c.entry == Some(entry)))
        {
            self.chosen = at;
            self.scroll();
        }
    }

    /// The tone `by` places after the current one, around the six.
    pub(crate) fn tone_after(&self, by: isize) -> Tone {
        let at = Tone::ALL.iter().position(|tone| *tone == self.tone).unwrap_or(0);
        let count = isize::try_from(Tone::ALL.len()).unwrap_or(0);
        let next = (isize::try_from(at).unwrap_or(0) + by).rem_euclid(count);
        Tone::ALL[usize::try_from(next).unwrap_or(0)]
    }

    /// Moves the choice, stopping at either end.
    pub(crate) fn go(&mut self, motion: Move) {
        if self.cells.is_empty() {
            return;
        }
        let last = self.cells.len() - 1;
        self.chosen = match motion {
            Move::Along(by) => self.chosen.saturating_add_signed(by).min(last),
            Move::Down(by) => self.down(by),
            Move::First => 0,
            Move::Last => last,
        };
        self.scroll();
    }

    /// The place of the cell Enter picks.
    pub(crate) fn chosen(&self) -> Option<usize> {
        (!self.cells.is_empty()).then_some(self.chosen)
    }

    /// The cell Enter picks.
    pub(crate) fn chosen_cell(&self) -> Option<&Cell> {
        self.cells.get(self.chosen)
    }

    /// The lines that show, the first first.
    pub(crate) fn visible(&self) -> Vec<Row<'_>> {
        self.lines
            .iter()
            .skip(self.top)
            .take(LINES)
            .map(|line| match line {
                Line::Title(section) => Row::Title(*section),
                Line::Cells(range) => Row::Cells(&self.cells[range.clone()], range.start),
            })
            .collect()
    }

    /// Makes the cells and lines for the query and the tone, with the
    /// choice on the first cell.
    fn fill(&mut self) {
        let entries = data().entries();
        self.cells.clear();
        self.lines.clear();
        if self.query.trim().is_empty() {
            let recent: Vec<Cell> = self.recent.iter().map(|text| remembered_cell(text)).collect();
            self.section(Some(Section::Recent), recent);
            for group in Group::ALL {
                let cells = (0..entries.len())
                    .filter(|index| entries[*index].group == group)
                    .map(|index| self.cell(index))
                    .collect();
                self.section(Some(Section::Group(group)), cells);
            }
        } else {
            let found = data().search(&self.query).into_iter().map(|index| self.cell(index));
            self.section(None, found.collect());
        }
        self.chosen = 0;
        self.top = 0;
    }

    /// The cell for the entry at `index`, in the tone shown.
    fn cell(&self, index: usize) -> Cell {
        let entry = &data().entries()[index];
        let tone = if entry.has_tones() { self.tone } else { Tone::Plain };
        Cell { text: entry.text(tone).to_owned(), entry: Some(index), tone }
    }

    /// Adds `cells` as a section, under a title when `title` names one.
    fn section(&mut self, title: Option<Section>, cells: Vec<Cell>) {
        if cells.is_empty() {
            return;
        }
        self.lines.extend(title.map(Line::Title));
        let mut start = self.cells.len();
        let end = start + cells.len();
        self.cells.extend(cells);
        while start < end {
            let stop = (start + COLUMNS).min(end);
            self.lines.push(Line::Cells(start..stop));
            start = stop;
        }
    }

    /// The line that holds the cell at `place`.
    fn line_of(&self, place: usize) -> usize {
        self.lines
            .iter()
            .position(|line| matches!(line, Line::Cells(range) if range.contains(&place)))
            .unwrap_or(0)
    }

    /// The choice `by` lines on, in the same column, or in the last cell
    /// of a shorter line.
    fn down(&self, by: isize) -> usize {
        let Line::Cells(here) = &self.lines[self.line_of(self.chosen)] else { return self.chosen };
        let column = self.chosen - here.start;
        let mut at = self.line_of(self.chosen);
        let mut target = self.chosen;
        for _ in 0..by.unsigned_abs() {
            let next = if by > 0 {
                (at + 1..self.lines.len()).find(|line| matches!(self.lines[*line], Line::Cells(_)))
            } else {
                (0..at).rev().find(|line| matches!(self.lines[*line], Line::Cells(_)))
            };
            let Some(next) = next else { break };
            at = next;
            if let Line::Cells(range) = &self.lines[at] {
                target = range.start + column.min(range.len() - 1);
            }
        }
        target
    }

    /// Scrolls the list so the line of the choice shows, with its title
    /// when it is the first line under one.
    fn scroll(&mut self) {
        let line = self.line_of(self.chosen);
        let first = if line > 0 && matches!(self.lines[line - 1], Line::Title(_)) {
            line - 1
        } else {
            line
        };
        if first < self.top {
            self.top = first;
        } else if line >= self.top + LINES {
            self.top = line + 1 - LINES;
        }
    }
}

/// The cell for a pick the person made before.
fn remembered_cell(text: &str) -> Cell {
    let (entry, tone) = match data().find(text) {
        Some((entry, tone)) => (Some(entry), tone),
        None => (None, Tone::Plain),
    };
    Cell { text: text.to_owned(), entry, tone }
}
