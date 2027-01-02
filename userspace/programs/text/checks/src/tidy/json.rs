// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! JSON tidied: one item a line, indented by how deep it lies, a space after
//! each colon. Comments stay on their line or on one of their own, as they
//! were, and one empty line between items stays one.

use std::ops::Range;

use super::{DEPTH_MAX, NotTidied, Spacing};
use crate::chars::main_ending;
use crate::json::lex::{Lexer, Sort, Token};

fn tokens(text: &str) -> impl Iterator<Item = Token> + '_ {
    let start = if text.starts_with('\u{feff}') { '\u{feff}'.len_utf8() } else { 0 };
    Lexer::new(text, start..text.len())
}

fn opens(sort: Sort) -> bool {
    matches!(sort, Sort::OpenObject | Sort::OpenArray)
}

fn closes(sort: Sort) -> bool {
    matches!(sort, Sort::CloseObject | Sort::CloseArray)
}

fn is_comment(sort: Sort) -> bool {
    matches!(sort, Sort::LineComment | Sort::BlockComment)
}

pub(super) fn tidy(text: &str, indent: &str) -> Result<Vec<(Range<usize>, String)>, NotTidied> {
    let ending = main_ending(text);
    let mut spacing = Spacing::default();
    let mut depth = 0usize;
    let mut before: Option<Token> = None;
    for token in tokens(text) {
        if closes(token.sort) {
            depth = depth.saturating_sub(1);
        }
        match &before {
            None => {
                let start = if text.starts_with('\u{feff}') { 3 } else { 0 };
                spacing.set(text, start..token.range.start, String::new())?;
            }
            Some(before) => {
                let gap = before.range.end..token.range.start;
                let line_breaks = text[gap.clone()].matches(['\n', '\r']).count()
                    - text[gap.clone()].matches("\r\n").count();
                let wanted = match between(before.sort, token.sort, line_breaks > 0) {
                    Gap::Nothing => String::new(),
                    Gap::Space => " ".to_string(),
                    Gap::Line => {
                        let empty = line_breaks > 1 && !opens(before.sort) && !closes(token.sort);
                        let mut wanted = ending.repeat(1 + usize::from(empty));
                        wanted.push_str(&indent.repeat(depth));
                        wanted
                    }
                };
                spacing.set(text, gap, wanted)?;
            }
        }
        if opens(token.sort) {
            depth += 1;
            if depth > DEPTH_MAX {
                return Err(NotTidied::TooDeep);
            }
        }
        before = Some(token);
    }
    Ok(spacing.edits)
}

/// What stands between two tokens.
enum Gap {
    Nothing,
    Space,
    /// The end of a line and the indent of the next.
    Line,
}

/// The space between a token of sort `before` and one of sort `next`, which
/// were on lines of their own if `broken`.
fn between(before: Sort, next: Sort, broken: bool) -> Gap {
    if before == Sort::LineComment {
        Gap::Line
    } else if is_comment(next) {
        if broken { Gap::Line } else { Gap::Space }
    } else if matches!(next, Sort::Colon | Sort::Comma) {
        Gap::Nothing
    } else if before == Sort::BlockComment {
        if broken { Gap::Line } else { Gap::Space }
    } else if before == Sort::Colon {
        Gap::Space
    } else if opens(before) && closes(next) {
        Gap::Nothing
    } else {
        Gap::Line
    }
}

pub(super) fn one_line(text: &str) -> Result<Vec<(Range<usize>, String)>, NotTidied> {
    let mut spacing = Spacing::default();
    let mut before: Option<Token> = None;
    for token in tokens(text) {
        let spans_lines = text[token.range.clone()].contains(['\n', '\r']);
        if token.sort == Sort::LineComment || spans_lines {
            return Err(NotTidied::Comment(token.range));
        }
        let start = if text.starts_with('\u{feff}') { 3 } else { 0 };
        let (from, wanted) = match &before {
            None => (start, ""),
            Some(before) => {
                let spaced = matches!(before.sort, Sort::Colon | Sort::Comma)
                    || before.sort == Sort::BlockComment
                    || token.sort == Sort::BlockComment;
                let tight = matches!(token.sort, Sort::Colon | Sort::Comma)
                    || closes(token.sort) && before.sort != Sort::BlockComment
                    || opens(before.sort) && token.sort != Sort::BlockComment;
                (before.range.end, if spaced && !tight { " " } else { "" })
            }
        };
        spacing.set(text, from..token.range.start, wanted.to_string())?;
        before = Some(token);
    }
    Ok(spacing.edits)
}

/// Whether the bytes `selection` are one value: a string, number or word that
/// is no key, or an object or array from its opener to its closer.
pub(super) fn is_whole(text: &str, selection: &Range<usize>) -> bool {
    let mut tokens = tokens(text)
        .skip_while(|token| token.range.start < selection.start)
        .filter(|token| !is_comment(token.sort));
    let Some(first) = tokens.next().filter(|first| first.range.start == selection.start) else {
        return false;
    };
    if !opens(first.sort) {
        return !matches!(first.sort, Sort::Comma | Sort::Colon)
            && !closes(first.sort)
            && first.range.end == selection.end
            && tokens.next().is_none_or(|next| next.sort != Sort::Colon);
    }
    let mut depth = 1usize;
    let closer = tokens.find(|token| {
        depth += usize::from(opens(token.sort));
        depth -= usize::from(closes(token.sort));
        depth == 0
    });
    closer.is_some_and(|closer| closer.range.end == selection.end)
}
