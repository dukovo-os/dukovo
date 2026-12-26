// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The text of a document as a reader writes it: as much as was asked for,
//! without what is no letter, and what its parts are.

use std::ops::Range;

use file_work::inside::{Colored, PARTS_MAX, Part, What};

/// How many letters wide a column of a sheet is at the most. A longer cell
/// goes past its column's end.
const CELL_MOST: usize = 32;

/// The text of a document as it is gathered, line after line.
#[derive(Debug)]
pub struct Page {
    text: String,
    parts: Vec<Part>,
    lines: usize,
    lines_most: usize,
    bytes_most: usize,
    /// Whether something did not fit.
    full: bool,
}

impl Page {
    /// An empty one that takes `lines_most` lines and `bytes_most` bytes.
    pub fn new(lines_most: usize, bytes_most: usize) -> Page {
        Page {
            text: String::new(),
            parts: Vec::new(),
            lines: 0,
            lines_most,
            bytes_most,
            full: false,
        }
    }

    /// Whether nothing more fits, so that reading can stop.
    pub fn is_full(&self) -> bool {
        self.full
    }

    /// Adds `words`, which are `what`, without what is no letter.
    pub fn push(&mut self, words: &str, what: Option<What>) {
        let start = self.text.len();
        for letter in words.chars() {
            let letter = if letter == '\n' { ' ' } else { letter };
            if letter.is_control() && letter != '\t' {
                continue;
            }
            if self.lines >= self.lines_most
                || self.text.len() + letter.len_utf8() > self.bytes_most
            {
                self.full = true;
                break;
            }
            self.text.push(letter);
        }
        // The text is no longer than `u32` counts.
        let (Some(what), Ok(start), Ok(end)) =
            (what, u32::try_from(start), u32::try_from(self.text.len()))
        else {
            return;
        };
        match self.parts.last_mut() {
            Some(last) if last.end == start && last.what == what => last.end = end,
            _ if start < end => self.parts.push(Part { start, end, what }),
            _ => {}
        }
    }

    /// Adds a tab, between the cells of a row.
    pub fn tab(&mut self) {
        self.push("\t", None);
    }

    /// Ends the line, if it has anything.
    pub fn end_line(&mut self) {
        if !self.is_at_line_start() {
            self.new_line();
        }
    }

    /// Ends the line, with or without anything on it.
    pub fn new_line(&mut self) {
        if self.lines < self.lines_most.saturating_sub(1) && self.text.len() < self.bytes_most {
            self.text.push('\n');
            self.lines += 1;
        } else {
            // Whatever follows has no line.
            self.lines = self.lines_most;
        }
    }

    /// Whether the next words are the first of their line.
    pub fn is_at_line_start(&self) -> bool {
        self.text.is_empty() || self.text.ends_with('\n')
    }

    /// Adds room between two words, once.
    pub fn room(&mut self) {
        if !self.is_at_line_start() && !self.text.ends_with(' ') {
            self.push(" ", None);
        }
    }

    /// Leaves a line empty, if anything stands before it.
    pub fn blank_line(&mut self) {
        self.end_line();
        if !self.text.is_empty() && !self.text.ends_with("\n\n") {
            self.new_line();
        }
    }

    /// The text for a preview, if there is any.
    pub fn colored(self) -> Option<Colored> {
        let Page { mut text, mut parts, full, .. } = self;
        text.truncate(text.trim_end_matches('\n').len());
        parts.retain(|part| part.end as usize <= text.len());
        parts.truncate(PARTS_MAX);
        (!text.is_empty()).then_some(Colored { text, parts, code: false, more: full })
    }

    /// The text of sheets for a preview, if there is any: the cells of a
    /// column stand under each other in letters of one width, numbers at its
    /// end. A heading is the name of a sheet, whose columns are its own.
    pub fn in_columns(self) -> Option<Colored> {
        let most = self.bytes_most;
        let Colored { text, parts, more, .. } = self.colored()?;
        let mut names = parts.iter().filter(|part| part.what == What::Heading).peekable();
        let mut lined = Colored { code: true, more, ..Colored::default() };
        let mut rows: Vec<&str> = Vec::new();
        let mut at = 0;
        for line in text.split('\n') {
            if names.next_if(|name| name.start as usize == at).is_some() {
                line_up(&mut lined, &rows, most);
                rows.clear();
                let name = add_line(&mut lined, line, most);
                // The text is no longer than `u32` counts.
                if let (Ok(start), Ok(end)) = (u32::try_from(name.start), u32::try_from(name.end))
                    && start < end
                {
                    lined.parts.push(Part { start, end, what: What::Heading });
                }
            } else {
                rows.push(line);
            }
            at += line.len() + 1;
        }
        line_up(&mut lined, &rows, most);
        Some(lined)
    }

    /// The text alone, and whether there was more.
    pub fn words(self) -> (String, bool) {
        (self.text, self.full)
    }
}

/// Adds `line` to `text`, which holds `most` bytes at the most, and says where
/// it stands: nowhere if it did not fit.
fn add_line(text: &mut Colored, line: &str, most: usize) -> Range<usize> {
    if text.text.len() + 1 + line.len() > most {
        text.more = true;
        return 0..0;
    }
    if !text.text.is_empty() {
        text.text.push('\n');
    }
    let start = text.text.len();
    text.text.push_str(line);
    start..text.text.len()
}

/// Adds `rows` to `text`, with room in the place of the tabs between cells.
fn line_up(text: &mut Colored, rows: &[&str], most: usize) {
    let mut widths: Vec<usize> = Vec::new();
    for row in rows {
        for (column, cell) in row.split('\t').enumerate() {
            let width = cell.chars().count().min(CELL_MOST);
            match widths.get_mut(column) {
                Some(widest) => *widest = width.max(*widest),
                None => widths.push(width),
            }
        }
    }
    for row in rows {
        let mut line = String::new();
        for (column, (cell, &width)) in row.split('\t').zip(&widths).enumerate() {
            if column > 0 {
                line.push_str("  ");
            }
            let room = width.saturating_sub(cell.chars().count());
            let (before, after) = if is_number(cell) { (room, 0) } else { (0, room) };
            line.extend(std::iter::repeat_n(' ', before));
            line.push_str(cell);
            line.extend(std::iter::repeat_n(' ', after));
        }
        add_line(text, line.trim_end_matches(' '), most);
    }
}

/// Whether `cell` is a number, an amount of money or a day.
fn is_number(cell: &str) -> bool {
    const BESIDE: &str = " .,:-+%()'\u{a0}\u{202f}$\u{20ac}\u{a3}\u{a5}";
    cell.contains(|letter: char| letter.is_ascii_digit())
        && cell.chars().all(|letter| letter.is_ascii_digit() || BESIDE.contains(letter))
}

#[cfg(test)]
mod tests {
    use file_work::inside::{LINES_MAX, TEXT_MAX};

    use super::*;

    fn in_columns(lines: &[(&str, Option<What>)], most: usize) -> Colored {
        let mut page = Page::new(LINES_MAX, most);
        for (line, what) in lines {
            page.push(line, *what);
            page.end_line();
        }
        page.in_columns().unwrap()
    }

    #[test]
    fn a_sheet_s_columns_stand_under_each_other_with_their_numbers_at_the_end() {
        let name = Some(What::Heading);
        let sheets = [
            ("2026", name),
            ("Month\tFor\tPaid", None),
            ("October\tFood\t480.10", None),
            ("September\tProperty tax\t\u{20ac}1,204.00", Some(What::Strong)),
            ("\u{fc}ber\t\t-3", None),
            ("Notes", name),
            ("a\tb", None),
        ];
        let shown = in_columns(&sheets, TEXT_MAX);
        assert_eq!(
            shown.text,
            "2026\n\
             Month      For           Paid\n\
             October    Food             480.10\n\
             September  Property tax  \u{20ac}1,204.00\n\
             \u{fc}ber                            -3\n\
             Notes\n\
             a  b"
        );
        let names: Vec<&str> =
            shown.parts.iter().map(|it| &shown.text[it.start as usize..it.end as usize]).collect();
        assert_eq!(names, ["2026", "Notes"]);
        assert!(shown.code && !shown.more);
    }

    #[test]
    fn a_long_cell_makes_no_wide_column_and_wide_sheets_stay_within_what_is_asked() {
        let long = "x".repeat(CELL_MOST + 10);
        let shown = in_columns(&[(&format!("{long}\tb"), None), ("a\tb", None)], TEXT_MAX);
        assert_eq!(shown.text, format!("{long}  b\na{}b", " ".repeat(CELL_MOST + 1)));
        let row = "123456789\t".repeat(9) + "1";
        let empty = "\t".repeat(9) + "1";
        let rows = [(row.as_str(), None), (empty.as_str(), None), (empty.as_str(), None)];
        let shown = in_columns(&rows, 230);
        assert_eq!((shown.text.lines().count(), shown.more), (2, true));
    }
}
