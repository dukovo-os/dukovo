// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! TOML tidied: one space around `=`, one empty line before a table and the
//! comments that head it, an array that would pass column [`WIDTH`] written
//! one item a line. Lines are never joined, since TOML tells its statements
//! apart by them.

use std::ops::Range;

use toml_parser::Source;
use toml_parser::lexer::{Token, TokenKind};

use super::{DEPTH_MAX, NotTidied, Spacing};
use crate::chars::main_ending;

/// The columns a line may take before its array is written one item a line.
const WIDTH: usize = 100;

/// A token that is not space, and the space before it.
struct Item {
    kind: TokenKind,
    range: Range<usize>,
    gap: Range<usize>,
    /// The bracket of a `[header]`.
    header: bool,
}

/// An array or inline table that is open.
#[derive(Clone, Copy)]
struct Open {
    is_array: bool,
    /// The array is being written one item a line.
    exploded: bool,
}

fn items(text: &str) -> Vec<Item> {
    let start = if text.starts_with('\u{feff}') { '\u{feff}'.len_utf8() } else { 0 };
    let mut items = Vec::new();
    let mut end = start;
    let mut depth = 0usize;
    let mut line_begins = true;
    let mut header = false;
    for token in Source::new(text).lex().collect::<Vec<Token>>() {
        let range = token.span().start()..token.span().end();
        match token.kind() {
            TokenKind::Whitespace => continue,
            TokenKind::Newline => {
                line_begins = depth == 0;
                header &= !line_begins;
                continue;
            }
            TokenKind::Eof => continue,
            _ if range.end <= start => continue,
            TokenKind::LeftSquareBracket if line_begins => header = true,
            TokenKind::LeftSquareBracket | TokenKind::LeftCurlyBracket if !header => depth += 1,
            TokenKind::RightSquareBracket | TokenKind::RightCurlyBracket if !header => {
                depth = depth.saturating_sub(1);
            }
            _ => {}
        }
        // The second bracket of `[[` is a header's too.
        line_begins &= token.kind() == TokenKind::LeftSquareBracket;
        items.push(Item {
            kind: token.kind(),
            range: range.clone(),
            gap: end..range.start,
            header,
        });
        end = range.end;
    }
    items
}

fn opens(item: &Item) -> bool {
    !item.header && matches!(item.kind, TokenKind::LeftSquareBracket | TokenKind::LeftCurlyBracket)
}

fn closes(item: &Item) -> bool {
    !item.header
        && matches!(item.kind, TokenKind::RightSquareBracket | TokenKind::RightCurlyBracket)
}

/// The space between two tokens of one line.
fn spaced<'t>(before: &Item, next: &Item, text: &'t str) -> &'t str {
    use TokenKind as T;
    match (before.kind, next.kind) {
        (_, T::Comment | T::Equals) | (T::Equals, _) => " ",
        (_, T::Comma | T::Dot) | (T::Dot, _) => "",
        _ if before.header && next.header => "",
        (T::Comma, _) => " ",
        (T::LeftSquareBracket, _) | (_, T::RightSquareBracket) => "",
        (T::LeftCurlyBracket, T::RightCurlyBracket) => "",
        (T::LeftCurlyBracket, _) | (_, T::RightCurlyBracket) => " ",
        // Inside a value, such as between a date and its time.
        _ => &text[next.gap.clone()],
    }
}

/// For each item, the columns that a line would take from its start through
/// the end of the array it opens; 0 for every other item.
fn widths(items: &[Item], text: &str) -> Vec<usize> {
    let mut before = vec![0usize];
    for (at, item) in items.iter().enumerate() {
        let gap = if at == 0 { 0 } else { spaced(&items[at - 1], item, text).len() };
        let width = before[at] + gap + text[item.range.clone()].chars().count();
        before.push(width);
    }
    let mut widths = vec![0; items.len()];
    let mut open = Vec::new();
    for (at, item) in items.iter().enumerate() {
        if opens(item) {
            open.push(at);
        } else if closes(item)
            && let Some(opener) = open.pop()
        {
            let comma = items.get(at + 1).is_some_and(|next| next.kind == TokenKind::Comma);
            let from = before[opener] + if opener == 0 { 0 } else { items[opener].gap.len() };
            widths[opener] = (before[at + 1] + usize::from(comma)).saturating_sub(from);
        }
    }
    widths
}

/// Whether the array that item `at` opens is written on one line.
fn on_one_line(items: &[Item], at: usize, text: &str) -> bool {
    let mut depth = 0usize;
    for item in &items[at..] {
        if text[item.gap.clone()].contains('\n') && depth > 0 {
            return false;
        }
        if opens(item) {
            depth += 1;
        } else if closes(item) {
            depth -= 1;
            if depth == 0 {
                break;
            }
        }
    }
    true
}

/// For each item, whether it and those after it are comments on lines of
/// their own with no empty line, and then a header: the empty line before the
/// table goes above them.
fn heading_tables(items: &[Item], text: &str) -> Vec<bool> {
    let mut heading = vec![false; items.len()];
    // From the back, so that a long block of comments is gone through once.
    for at in (0..items.len()).rev() {
        heading[at] = if items[at].kind == TokenKind::Comment {
            let next = items.get(at + 1);
            next.is_some_and(|next| text[next.gap.clone()].matches('\n').count() == 1)
                && heading[at + 1]
        } else {
            items[at].header
        };
    }
    heading
}

/// Whether item `at` follows a comment that heads the same table, so that the
/// empty line stands higher up.
fn below_its_comment(items: &[Item], at: usize, text: &str) -> bool {
    at > 0
        && items[at - 1].kind == TokenKind::Comment
        && text[items[at].gap.clone()].matches('\n').count() == 1
        && (at == 1 || text[items[at - 1].gap.clone()].contains('\n'))
}

pub(super) fn tidy(text: &str, indent: &str) -> Result<Vec<(Range<usize>, String)>, NotTidied> {
    let items = items(text);
    let widths = widths(&items, text);
    let heading = heading_tables(&items, text);
    let ending = main_ending(text);
    let mut spacing = Spacing::default();
    let mut open: Vec<Open> = Vec::new();
    let mut column = 0;
    for (at, item) in items.iter().enumerate() {
        let closing = closes(item);
        let closed = if closing { open.pop() } else { None };
        let wanted = match at.checked_sub(1).map(|before| &items[before]) {
            None => String::new(),
            Some(before) => {
                let breaks = text[item.gap.clone()].matches('\n').count();
                let explode = match (closed, open.last()) {
                    // Before the closer of an exploded array.
                    (Some(closed), _) => closed.exploded && !opens(before),
                    (None, Some(inner)) => {
                        inner.exploded
                            && (opens(before) || before.kind == TokenKind::Comma)
                            && item.kind != TokenKind::Comment
                    }
                    (None, None) => false,
                };
                if breaks > 0 || explode {
                    let mut lines = breaks.max(1);
                    let table = open.is_empty()
                        && (item.header && !before.header
                            || item.kind == TokenKind::Comment && heading[at]);
                    if table && !below_its_comment(&items, at, text) {
                        lines = 2;
                    }
                    let mut wanted = ending.repeat(lines);
                    wanted.push_str(&indent.repeat(open.len()));
                    wanted
                } else {
                    spaced(before, item, text).to_string()
                }
            }
        };
        column = match wanted.rfind('\n') {
            Some(end) => wanted.len() - end - 1,
            None => column + wanted.len(),
        };
        if opens(item) {
            let is_array = item.kind == TokenKind::LeftSquareBracket;
            let exploded = is_array
                && open.iter().all(|open| open.is_array)
                && column + widths[at] > WIDTH
                && items.get(at + 1).is_some_and(|next| !closes(next))
                && on_one_line(&items, at, text);
            open.push(Open { is_array, exploded });
            if open.len() > DEPTH_MAX {
                return Err(NotTidied::TooDeep);
            }
        }
        spacing.set(text, item.gap.clone(), wanted)?;
        let written = &text[item.range.clone()];
        column = match written.rfind('\n') {
            Some(end) => written.len() - end - 1,
            None => column + written.chars().count(),
        };
    }
    trim_end(text, items.last().map_or(0, |item| item.range.end), &mut spacing)?;
    Ok(spacing.edits)
}

/// Takes the spaces off the lines after the last token, and keeps the lines.
fn trim_end(text: &str, from: usize, spacing: &mut Spacing) -> Result<(), NotTidied> {
    let rest = &text[from..];
    let wanted: String = rest.chars().filter(|&c| c == '\n' || c == '\r').collect();
    if rest.chars().all(char::is_whitespace) {
        spacing.set(text, from..text.len(), wanted)?;
    }
    Ok(())
}

/// Whether the bytes `selection` are one value or whole lines: from the start
/// of a setting, header or comment to the end of one.
pub(super) fn is_whole(text: &str, selection: &Range<usize>) -> bool {
    use TokenKind as T;
    let items = items(text);
    // How many arrays and inline tables each item lies in; a bracket lies
    // where its value does.
    let mut depth = 0usize;
    let mut levels = Vec::with_capacity(items.len());
    for item in &items {
        depth -= usize::from(closes(item));
        levels.push(depth);
        depth += usize::from(opens(item));
    }
    let Ok(first) = items.binary_search_by_key(&selection.start, |item| item.range.start) else {
        return false;
    };
    let Ok(last) = items.binary_search_by_key(&selection.end, |item| item.range.end) else {
        return false;
    };
    let line_begins = |at: usize| {
        at == items.len()
            || (levels[at] == 0
                && !closes(&items[at])
                && (at == 0 || text[items[at].gap.clone()].contains('\n')))
    };
    if line_begins(first) && line_begins(last + 1) {
        return true;
    }
    if opens(&items[first]) {
        let closer = (first + 1..items.len()).find(|&at| levels[at] == levels[first]);
        return closer == Some(last);
    }
    let before = first.checked_sub(1).map(|before| items[before].kind);
    let after = items.get(last + 1).map(|next| next.kind);
    first == last
        && matches!(before, Some(T::Equals | T::Comma | T::LeftSquareBracket))
        && !matches!(items[first].kind, T::Comma | T::Comment | T::RightSquareBracket)
        && !matches!(after, Some(T::Equals | T::Dot))
}
