// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The place where the YAML parser gave up, as a finding: its words are
//! matched here and nowhere else, and those it gains later read as "cannot
//! be read as YAML".

use std::ops::Range;

use saphyr_parser::{Parser, ScanError};

use crate::finding::{Finding, Fix};
use crate::lines::Lines;
use crate::what::{FixKind, What, excerpt};

/// What is wrong at byte `at` of `text`, where the parser gave up.
pub(super) fn said(text: &str, lines: &Lines, error: &ScanError, at: usize) -> Finding {
    let at = text.floor_char_boundary(at.min(text.len()));
    let info = error.info();
    let line = lines.start_of(at);
    if let Some(finding) = tab_indent(text, at, line) {
        return finding;
    }
    let here = at..at;
    if info.contains("quoted scalar, found unexpected") {
        Finding::mistake(here, What::StringNotClosed)
    } else if info.contains("escape") || info.contains("hexadecimal") {
        let start = text[..at].rfind('\\').unwrap_or(at);
        let escape: String = text[start..].chars().take(2).collect();
        let end = start + escape.len();
        Finding::mistake(start..end, What::BadEscape { escape })
    } else if info.contains("flow sequence") {
        Finding::mistake(here, What::FlowBroken { closer: ']' })
    } else if info.contains("flow mapping") {
        Finding::mistake(here, What::FlowBroken { closer: '}' })
    } else if info.contains("mapping values are not allowed") {
        second_colon(text, line, at)
    } else if info.contains("sequence entries are not allowed") {
        Finding::mistake(here, What::Unexpected { found: "-".into() })
    } else if info.contains("tab")
        || info.contains("indent")
        || info.contains("block mapping")
        || info.contains("block collection")
        || info.contains("not allowed in this context")
    {
        Finding::mistake(here, What::BadIndent)
    } else if info.contains("simple key") {
        colon_missing(text, at)
    } else if info.contains("unknown anchor") {
        Finding::mistake(here, What::UnknownAlias)
    } else if info.contains("recursion limit") {
        Finding::mistake(here, What::TooDeep)
    } else if text[at..].starts_with(['@', '`', '%']) {
        not_quoted(text, at)
    } else {
        Finding::mistake(here, What::NotYaml)
    }
}

/// The value at byte `at` starts with a character that YAML keeps for itself.
fn not_quoted(text: &str, at: usize) -> Finding {
    let line = text[at..].split(['\n', '\r']).next().unwrap_or("").trim_end();
    let finding = Finding::mistake(at..at + line.len(), What::NotQuoted { word: excerpt(line) });
    if line.contains(['"', '\\', '#', ':', ',', ']', '}']) {
        return finding;
    }
    let fix = Fix::one(FixKind::Quote, at..at + line.len(), format!("\"{line}\""));
    finding.fixed_by(fix)
}

/// The last line with words on it that ends by byte `at`, without the space
/// around it.
fn line_before(text: &str, at: usize) -> Range<usize> {
    let end = text[..at].trim_end().len();
    let line = text[..end].rfind(['\n', '\r']).map_or(0, |found| found + 1);
    let start = end - text[line..end].trim_start().len();
    start..end
}

/// A line of words where a key belongs has no colon.
fn colon_missing(text: &str, at: usize) -> Finding {
    let key = line_before(text, at);
    let what = What::ColonMissing { key: excerpt(&text[key.clone()]) };
    Finding::mistake(key, what)
}

/// The colon at byte `at`, on the line that starts at `line`, stands where
/// none may: inside a value, or after a key that goes on from the line
/// before, since that one lacks its own colon or the space after it.
fn second_colon(text: &str, line: usize, at: usize) -> Finding {
    let on_line = text[line..at].trim_start().trim_start_matches("- ");
    let before = line_before(text, line);
    let words = &text[before.clone()];
    if on_line.contains(": ") || before.is_empty() || words.contains(": ") || words.starts_with('#')
    {
        return Finding::mistake(at..at, What::ColonInValue);
    }
    match words.split_once(':') {
        None => colon_missing(text, line),
        Some((key, value)) if !value.is_empty() && !value.contains(':') => {
            let after = before.start + key.len() + 1;
            let fix = Fix::one(FixKind::AddSpace, after..after, " ");
            Finding::mistake(before, What::SpaceMissing { word: excerpt(words) }).fixed_by(fix)
        }
        Some(_) => Finding::mistake(at..at, What::ColonInValue),
    }
}

/// A tab in the indentation of the line that starts at `line`, or of those
/// around it, if it is why the parser gave up at byte `at`: with spaces in
/// its place the parser comes further. A tab may well stand in a list in
/// brackets or in a block of text, and then it is not.
fn tab_indent(text: &str, at: usize, line: usize) -> Option<Finding> {
    let before = text[..line].trim_end_matches(['\n', '\r']);
    let previous = before.rfind(['\n', '\r']).map_or(0, |end| end + 1);
    let rest = &text[line..];
    let next = rest.find(['\n', '\r']).map(|end| {
        let blank = rest[end..].len() - rest[end..].trim_start_matches(['\n', '\r']).len();
        line + end + blank
    });
    [Some(line), next, Some(previous)].into_iter().flatten().find_map(|start| {
        let line = &text[start..];
        let indent = line.len() - line.trim_start_matches([' ', '\t']).len();
        let first = line[..indent].find('\t')?;
        let tabs = line[first..].len() - line[first..].trim_start_matches('\t').len();
        let tab = start + first..start + first + tabs;
        let spaces = " ".repeat(2 * tabs);
        let mended = format!("{}{spaces}{}", &text[..tab.start], &text[tab.end..]);
        let gained = spaces.len() - tabs;
        let stops = gives_up(&mended);
        if stops.is_some_and(|stops| stops <= at.max(tab.end) + gained) {
            return None;
        }
        let finding = Finding::mistake(tab.clone(), What::TabIndent);
        // How far the line belongs in is known only where the rest is right.
        Some(match stops {
            None => finding.fixed_by(Fix::one(FixKind::UseSpaces, tab, spaces)),
            Some(_) => finding,
        })
    })
}

/// The byte at which the parser gives up on `text`, if it does.
fn gives_up(text: &str) -> Option<usize> {
    let body = text.trim_start_matches('\u{feff}');
    let error = Parser::new_from_str(body).find_map(Result::err)?;
    let character = error.marker().index();
    let byte = body.char_indices().nth(character).map_or(body.len(), |(byte, _)| byte);
    Some(text.len() - body.len() + byte)
}
