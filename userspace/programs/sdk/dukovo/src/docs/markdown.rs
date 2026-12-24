// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Markdown of the developer pages, read into the parts a terminal
//! shows. The site's maker writes and checks it, so this reads what stands
//! in those pages: headings, paragraphs, code between fences, lists, terms
//! with what they mean, tables, notes and pictures, and in the text bold,
//! emphasis, code and links. What it does not know stays as the text it is,
//! and nothing is lost.

mod inline;

pub use self::inline::Span;

use self::inline::{pictures, spans};
use crate::say::printable_code;

/// How deep parts lie in each other: a list in a note in a list. What is
/// deeper is text.
const DEPTH_MOST: usize = 8;

/// A part of a page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Block {
    /// A heading and its level, from 1.
    Heading(usize, Vec<Span>),
    /// Text.
    Paragraph(Vec<Span>),
    /// Code as it is in its file, whose name is the title.
    Code {
        /// What the page calls it, such as `src/main.rs`.
        title: Option<String>,
        /// Its lines.
        lines: Vec<String>,
    },
    /// A list, whose items have a number when it is an ordered one.
    List {
        /// The number of its first item.
        first: Option<u64>,
        /// What is in each item.
        items: Vec<Vec<Block>>,
    },
    /// Terms, each with what it means.
    Terms(Vec<(Vec<Span>, Vec<Block>)>),
    /// A table: its head and its rows.
    Table {
        /// The names of the columns.
        head: Vec<Vec<Span>>,
        /// The cells of each row, as many as the head has.
        rows: Vec<Vec<Vec<Span>>>,
    },
    /// Words set apart.
    Note(Vec<Block>),
    /// A picture: what it shows, and what stands below it.
    Picture {
        /// The description of the picture.
        shows: String,
        /// Its caption.
        caption: Option<String>,
    },
    /// A line across.
    Rule,
}

/// The parts of the page `text`. Control characters, which could steer a
/// terminal, become spaces.
#[must_use]
pub fn read(text: &str) -> Vec<Block> {
    let clean = |line: &str| printable_code(line.strip_suffix('\r').unwrap_or(line));
    let lines: Vec<String> = text.split('\n').map(clean).collect();
    blocks(&lines, 0)
}

/// Lines of a page, read from the top.
struct Lines<'a> {
    lines: &'a [String],
    at: usize,
}

impl<'a> Lines<'a> {
    fn peek(&self) -> Option<&'a str> {
        self.lines.get(self.at).map(String::as_str)
    }

    fn after(&self) -> Option<&'a str> {
        self.lines.get(self.at + 1).map(String::as_str)
    }
}

fn blocks(lines: &[String], depth: usize) -> Vec<Block> {
    let mut lines = Lines { lines, at: 0 };
    let mut blocks = Vec::new();
    while let Some(line) = lines.peek() {
        if line.trim().is_empty() {
            lines.at += 1;
        } else if line.trim_start().starts_with("<!--") {
            comment(&mut lines);
        } else if let Some(fence) = Fence::of(line) {
            blocks.push(code(&mut lines, &fence));
        } else if let Some((level, words)) = heading(line) {
            blocks.push(Block::Heading(level, spans(words)));
            lines.at += 1;
        } else if is_rule(line) {
            blocks.push(Block::Rule);
            lines.at += 1;
        } else if depth < DEPTH_MOST && line.trim_start().starts_with('>') {
            blocks.push(note(&mut lines, depth));
        } else if depth < DEPTH_MOST
            && let Some(marker) = Marker::of(line)
        {
            blocks.push(list(&mut lines, marker, depth));
        } else if is_table(line, lines.after()) {
            blocks.push(table(&mut lines));
        } else {
            text(&mut lines, &mut blocks, depth);
        }
    }
    blocks
}

/// Goes past a comment, or to the end when nothing ends it.
fn comment(lines: &mut Lines) {
    while let Some(line) = lines.peek() {
        lines.at += 1;
        if line.contains("-->") {
            break;
        }
    }
}

/// The line that opens code.
struct Fence<'a> {
    letter: char,
    length: usize,
    /// The spaces before it, which its code's lines have as well.
    indent: usize,
    /// What follows it: the language and the title.
    about: &'a str,
}

impl Fence<'_> {
    fn of(line: &str) -> Option<Fence<'_>> {
        let open = line.trim_start();
        let letter = open.chars().next().filter(|c| matches!(c, '`' | '~'))?;
        let about = open.trim_start_matches(letter);
        let length = open.len() - about.len();
        // Code within a line is written with the same letter.
        let opens = length >= 3 && !(letter == '`' && about.contains('`'));
        opens.then(|| Fence {
            letter,
            length,
            indent: line.len() - open.len(),
            about: about.trim(),
        })
    }

    fn is_closed_by(&self, line: &str) -> bool {
        let line = line.trim();
        line.len() >= self.length && line.chars().all(|c| c == self.letter)
    }

    /// What `title="…"` says.
    fn title(&self) -> Option<String> {
        let (title, _) = self.about.split_once("title=\"")?.1.split_once('"')?;
        Some(title.to_string())
    }
}

fn code(lines: &mut Lines, fence: &Fence) -> Block {
    lines.at += 1;
    let mut inside = Vec::new();
    while let Some(line) = lines.peek() {
        lines.at += 1;
        if fence.is_closed_by(line) {
            break;
        }
        inside.push(without_indent(line, fence.indent).to_string());
    }
    Block::Code { title: fence.title(), lines: inside }
}

/// `line` without as many of its first spaces as `most`.
fn without_indent(line: &str, most: usize) -> &str {
    &line[indent(line).min(most)..]
}

/// How many spaces `line` begins with.
fn indent(line: &str) -> usize {
    line.len() - line.trim_start_matches(' ').len()
}

fn heading(line: &str) -> Option<(usize, &str)> {
    let words = line.trim_start_matches('#');
    let level = line.len() - words.len();
    let is_heading = (1..=6).contains(&level) && (words.is_empty() || words.starts_with(' '));
    // The site's own name for a heading, `{#name}`, is for its links.
    let words = words.split_once(" {#").map_or(words, |(words, _)| words);
    is_heading.then(|| (level, words.trim().trim_end_matches('#').trim_end()))
}

fn is_rule(line: &str) -> bool {
    let line = line.trim();
    line.len() >= 3
        && ["-", "*", "_"]
            .iter()
            .any(|letter| line.replace([' ', '\t'], "").replace(letter, "").is_empty())
}

/// The lines of a note, each without its `>`.
fn note(lines: &mut Lines, depth: usize) -> Block {
    let mut inside = Vec::new();
    while let Some(line) = lines.peek().and_then(|line| line.trim_start().strip_prefix('>')) {
        inside.push(line.strip_prefix(' ').unwrap_or(line).to_string());
        lines.at += 1;
    }
    Block::Note(blocks(&inside, depth + 1))
}

/// What an item of a list begins with.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Marker {
    /// `-`, `*` or `+`, or what follows a number.
    letter: char,
    number: Option<u64>,
    /// The column that its text starts in.
    text: usize,
}

impl Marker {
    fn of(line: &str) -> Option<Marker> {
        let begin = line.trim_start();
        let digits = begin.len() - begin.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        let number = match digits {
            0 => None,
            1..=9 => Some(begin[..digits].parse().ok()?),
            // It counts no items.
            _ => return None,
        };
        let letter = begin[digits..].chars().next()?;
        let marks = if number.is_some() { ".)" } else { "-*+" };
        let rest = marks.contains(letter).then(|| &begin[digits + 1..])?;
        let space = indent(rest);
        if space == 0 && !rest.is_empty() {
            return None;
        }
        // More than four spaces belong to code in the item.
        let space = if (1..=4).contains(&space) { space } else { 1 };
        Some(Marker { letter, number, text: line.len() - begin.len() + digits + 1 + space })
    }

    fn is_of_the_list_of(self, other: Marker) -> bool {
        self.letter == other.letter && self.number.is_some() == other.number.is_some()
    }
}

fn list(lines: &mut Lines, first: Marker, depth: usize) -> Block {
    let mut items = Vec::new();
    while let Some(line) = lines.peek()
        && let Some(marker) = Marker::of(line).filter(|marker| marker.is_of_the_list_of(first))
        && !is_rule(line)
    {
        lines.at += 1;
        let begin = line.get(marker.text..).unwrap_or_default();
        items.push(blocks(&hanging(lines, begin, marker.text), depth + 1));
    }
    Block::List { first: first.number, items }
}

/// The lines of a part that begins with `begin` and whose other lines have
/// `column` spaces before them. A line of its text may lack them.
fn hanging(lines: &mut Lines, begin: &str, column: usize) -> Vec<String> {
    let mut inside = vec![begin.to_string()];
    loop {
        let rest = &lines.lines[lines.at..];
        let empty = rest.iter().take_while(|line| line.trim().is_empty()).count();
        // What stands below an empty line belongs to this part only when it
        // stands below its text.
        let Some(line) = rest.get(empty) else { break };
        let is_text = empty == 0 && inside.last().is_some_and(|last| !last.trim().is_empty());
        let next = rest.get(empty + 1).map(String::as_str);
        if indent(line) < column && (!is_text || begins_a_part(line, next)) {
            break;
        }
        inside.extend(std::iter::repeat_n(String::new(), empty));
        inside.push(without_indent(line, column).to_string());
        lines.at += empty + 1;
    }
    inside
}

/// Whether `line` ends the text before it.
fn begins_a_part(line: &str, after: Option<&str>) -> bool {
    line.trim().is_empty()
        || Fence::of(line).is_some()
        || heading(line).is_some()
        || line.trim_start().starts_with('>')
        || Marker::of(line).is_some()
        || is_meaning(line)
        || is_rule(line)
        || is_table(line, after)
}

/// Whether `line` begins what the term before it means.
fn is_meaning(line: &str) -> bool {
    line.starts_with(": ")
}

/// Reads a paragraph, or a term with what it means, or pictures, which
/// stand alone in theirs.
fn text(lines: &mut Lines, blocks: &mut Vec<Block>, depth: usize) {
    let mut words = Vec::new();
    while let Some(line) = lines.peek() {
        if !words.is_empty() && begins_a_part(line, lines.after()) {
            break;
        }
        words.push(line.trim_start());
        lines.at += 1;
    }
    let words = words.join("\n");
    if depth < DEPTH_MOST && lines.peek().is_some_and(is_meaning) {
        let mut meaning = Vec::new();
        while let Some(begin) = lines.peek().and_then(|line| line.strip_prefix(": ")) {
            lines.at += 1;
            let begin = begin.trim_start().to_string();
            meaning.extend(self::blocks(&hanging(lines, &begin, 2), depth + 1));
        }
        match blocks.last_mut() {
            Some(Block::Terms(terms)) => terms.push((spans(&words), meaning)),
            _ => blocks.push(Block::Terms(vec![(spans(&words), meaning)])),
        }
    } else if let Some(pictures) = pictures(&words) {
        blocks
            .extend(pictures.into_iter().map(|(shows, caption)| Block::Picture { shows, caption }));
    } else {
        blocks.push(Block::Paragraph(spans(&words)));
    }
}

/// Whether a table begins with `line`: the line below it is of hyphens, in
/// as many columns.
fn is_table(line: &str, below: Option<&str>) -> bool {
    let Some(below) = below.filter(|below| line.contains('|') && below.contains('-')) else {
        return false;
    };
    let below = cells(below);
    let is_line = |cell: &String| {
        let cell = cell.strip_prefix(':').unwrap_or(cell);
        let cell = cell.strip_suffix(':').unwrap_or(cell);
        !cell.is_empty() && cell.chars().all(|c| c == '-')
    };
    below.len() == cells(line).len() && below.iter().all(is_line)
}

fn table(lines: &mut Lines) -> Block {
    let read = |line: &str| cells(line).iter().map(|cell| spans(cell)).collect::<Vec<_>>();
    let head = lines.peek().map_or_default(read);
    lines.at += 2;
    let mut rows = Vec::new();
    while let Some(line) = lines.peek().filter(|line| line.contains('|')) {
        let mut row = read(line);
        row.resize(head.len(), Vec::new());
        rows.push(row);
        lines.at += 1;
    }
    Block::Table { head, rows }
}

/// The cells of a line of a table. `\|` is a letter of its cell.
fn cells(line: &str) -> Vec<String> {
    let line = line.trim();
    let line = line.strip_prefix('|').unwrap_or(line);
    let line = line.strip_suffix('|').filter(|cut| !cut.ends_with('\\')).unwrap_or(line);
    let mut cells = vec![String::new()];
    let mut letters = line.chars().peekable();
    while let Some(letter) = letters.next() {
        let letter = match letter {
            '\\' if letters.next_if_eq(&'|').is_some() => '|',
            '|' => {
                cells.push(String::new());
                continue;
            }
            letter => letter,
        };
        if let Some(cell) = cells.last_mut() {
            cell.push(letter);
        }
    }
    cells.iter().map(|cell| cell.trim().to_string()).collect()
}

#[cfg(test)]
mod tests;
