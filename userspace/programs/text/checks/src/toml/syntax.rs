// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The parser's errors as findings: its descriptions are matched here and
//! nowhere else, and one it gains later reads as "not TOML here".

use std::ops::Range;

use toml_parser::{Expected, ParseError};

use crate::chars;
use crate::finding::{Finding, Fix, Report};
use crate::lines::Lines;
use crate::what::{FixKind, What, code_of, excerpt};

/// What the parser says of a line with no `=`.
const EQUALS: [&str; 3] =
    ["key with no value", "missing value for key", "missing assignment between key-value pairs"];

/// Reports the first error of each line.
pub(super) fn report(text: &str, lines: &Lines, errors: &[ParseError], report: &mut Report) {
    let place = |error: &ParseError| {
        error.unexpected().or_else(|| error.context()).map_or(0, |span| span.start())
    };
    let mut errors: Vec<&ParseError> = errors.iter().collect();
    // A line with no `=` also has a key that reads badly, and one with a string
    // left open a list that never closes: the sign or the quote is why.
    let is_cause = |error: &ParseError| {
        EQUALS.contains(&error.description()) || matches!(first_expected(error), Some("\"" | "'"))
    };
    errors.sort_by_cached_key(|error| {
        let at = place(error);
        (lines.of(at), !is_cause(error), at)
    });
    // Only the one that is reported is put into words, which looks along
    // its line.
    errors.dedup_by_key(|error| lines.of(place(error)));
    let mut open_string = false;
    for error in errors {
        let finding = said(text, lines, error);
        // A string that is never closed swallows the comma or bracket that
        // the parser then misses.
        let description = error.description();
        let follows = description.starts_with("missing comma")
            || description.starts_with("unclosed")
            || description.starts_with("extra comma");
        if !(open_string && follows) {
            open_string = finding.what == What::StringNotClosed;
            report.add(finding);
        }
    }
}

/// What the parser says it expected, if that is a sign.
fn first_expected(error: &ParseError) -> Option<&'static str> {
    match error.expected()?.first()? {
        Expected::Literal(sign) => Some(sign),
        _ => None,
    }
}

/// The end of the last thing before byte `at` that is not space.
fn end_before(text: &str, at: usize) -> usize {
    text[..at].trim_end().len()
}

fn said(text: &str, lines: &Lines, error: &ParseError) -> Finding {
    let span = |span: toml_parser::Span| {
        let start = text.floor_char_boundary(span.start().min(text.len()));
        start..text.ceil_char_boundary(span.end().clamp(start, text.len()))
    };
    let context = error.context().map(span);
    let at = error.unexpected().map(span).or_else(|| context.clone()).unwrap_or(0..0);
    let quote = match first_expected(error) {
        Some("\"") => Some('"'),
        Some("'") => Some('\''),
        _ => None,
    };
    let description = error.description();
    match description {
        "unquoted keys cannot be empty" => Finding::mistake(at, What::KeyMissing),
        _ if EQUALS.contains(&description) => equals_missing(text, at.start),
        "missing value" => {
            let end = end_before(text, at.start);
            let line = lines.start_of(end);
            let after = excerpt(text[line..end].trim_start());
            Finding::mistake(at.start..at.start, What::ValueMissing { after })
        }
        "unclosed table" | "unclosed array table" | "unclosed array" | "unclosed inline table" => {
            not_closed(text, lines, description, context, at)
        }
        "missing comma between array elements" | "missing comma between key-value pairs" => {
            let end = end_before(text, at.start);
            let line = lines.start_of(end);
            let after = excerpt(text[line..end].trim_start());
            let fix = Fix::one(FixKind::AddComma, end..end, ",");
            Finding::mistake(end..end, What::CommaMissing { after }).fixed_by(fix)
        }
        "extra comma in array" | "extra comma in inline table" => {
            let fix = Fix::one(FixKind::RemoveComma, at.clone(), "");
            Finding::mistake(at, What::CommaExtra).fixed_by(fix)
        }
        "missing opening quote" | "string values must be quoted" => not_quoted(text, at),
        "cannot recurse further; max recursion depth met" => Finding::mistake(at, What::TooDeep),
        "invalid comment character" => {
            let found = text[at.start..].chars().next().unwrap_or('\0');
            let what = What::ControlCharacter { code: code_of(found) };
            Finding::mistake(at.start..at.start + found.len_utf8(), what)
        }
        // A string left open: the closing quote is what was expected.
        _ if quote.is_some() => {
            let start = context.map_or(at.start, |context| context.start);
            string_not_closed(text, start, at.start, quote.unwrap_or('"'))
        }
        _ if description.contains("number")
            || description.contains("sign")
            || description.contains("leading zero")
            || description.contains("`_`")
            || description.contains("radix")
            || description.contains("float")
            || description.contains("integer") =>
        {
            let word = word_at(text, at.start);
            let number = &text[word.clone()];
            // The parser takes any word that starts with `i` or `n` for the
            // number `inf` or `nan`.
            if number.starts_with(|c: char| c.is_alphabetic()) {
                return not_quoted(text, word);
            }
            Finding::mistake(word, What::BadNumber { number: excerpt(number) })
        }
        _ if description.contains("escape") || description.contains("unicode") => {
            let start = text[..at.start].rfind('\\').unwrap_or(at.start);
            let end = text.ceil_char_boundary(at.end.max(start + 2).min(text.len()));
            let escape = excerpt(&text[start..end]);
            Finding::mistake(start..end, What::BadEscape { escape })
        }
        _ => unexpected(text, at.start),
    }
}

/// The parser takes what stands at byte `at` for nothing it knows.
fn unexpected(text: &str, at: usize) -> Finding {
    // A character that cannot be seen is named by its code.
    let line = at + text[at..].find(['\n', '\r']).unwrap_or(text.len() - at);
    if let Some((after, found)) = chars::first_control(&text[at..line]) {
        let start = at + after;
        let what = What::ControlCharacter { code: code_of(found) };
        return Finding::mistake(start..start + found.len_utf8(), what);
    }
    // What stands before a character such as a comma after a value is right.
    let sign = text[at..].chars().next().filter(char::is_ascii_punctuation);
    let word = match sign {
        Some(sign) if !matches!(sign, '"' | '\'') => at..at + 1,
        _ => word_at(text, at),
    };
    match word_meant(&text[word.clone()]) {
        Some(with) => {
            let what = What::WrittenAs { word: excerpt(&text[word.clone()]), with: with.into() };
            let fix = Fix::one(FixKind::Replace { with: with.into() }, word.clone(), with);
            Finding::mistake(word, what).fixed_by(fix)
        }
        None => {
            let found = excerpt(&text[word.clone()]);
            Finding::mistake(word, What::Unexpected { found })
        }
    }
}

/// How TOML writes the word of another format or of a person in a hurry.
fn word_meant(word: &str) -> Option<&'static str> {
    match word {
        "True" | "TRUE" => Some("true"),
        "False" | "FALSE" => Some("false"),
        _ => None,
    }
}

/// The string that opens at byte `start` runs to the end of the line of byte
/// `at`, or of the text where three quotes open it.
fn string_not_closed(text: &str, start: usize, at: usize, quote: char) -> Finding {
    let three = quote.to_string().repeat(3);
    let long = text[start..].starts_with(&three);
    let line = text[at..].find(['\n', '\r']).map_or(text.len(), |length| at + length);
    let end = if long { text.len() } else { line };
    let finding = Finding::mistake(start..end, What::StringNotClosed);
    // Where a comment, a comma or a closer may follow the text on its line,
    // where the quote belongs is not sure.
    if !long && text[start..end].contains(['#', ',', ']', '}']) {
        return finding;
    }
    let with = if long { three } else { quote.to_string() };
    finding.fixed_by(Fix::one(FixKind::AddQuote, end..end, with))
}

/// The word around byte `at`: what stands between spaces and punctuation.
fn word_at(text: &str, at: usize) -> Range<usize> {
    let edge = |c: char| c.is_whitespace() || matches!(c, '=' | ',' | '[' | ']' | '{' | '}' | '#');
    let at = text.floor_char_boundary(at);
    let start = text[..at]
        .rfind(edge)
        .map_or(0, |found| found + text[found..].chars().next().map_or(1, char::len_utf8));
    let end = text[at..].find(edge).map_or(text.len(), |found| at + found);
    start..end.max(at)
}

fn equals_missing(text: &str, at: usize) -> Finding {
    let line = text[..at].rfind(['\n', '\r']).map_or(0, |found| found + 1);
    let rest = text[line..].split(['\n', '\r', '#']).next().unwrap_or("").trim_end();
    let start = line + rest.len() - rest.trim_start().len();
    let words = rest.trim_start();
    if words.starts_with("//") {
        let sign = start..start + 2;
        let what = What::CommentSign { sign: "#".into(), found: "//".into() };
        let fix = Fix::one(FixKind::Replace { with: "#".into() }, sign.clone(), "#");
        return Finding::mistake(sign, what).fixed_by(fix);
    }
    // A sign after several words makes them one key, which needs quotes.
    if let Some((key, _)) = words.split_once('=')
        && !key.contains(['"', '\'', '\\', '{', '['])
    {
        let key = key.trim_end();
        let range = start..start + key.len();
        let what = What::NotQuoted { word: excerpt(key) };
        let fix = Fix::one(FixKind::Quote, range.clone(), format!("\"{key}\""));
        return Finding::mistake(range, what).fixed_by(fix);
    }
    let key_end = words.find([' ', '\t']).unwrap_or(words.len());
    // A colon where the sign belongs is what YAML and JSON would write.
    let name = words[..key_end].strip_suffix(':').unwrap_or(&words[..key_end]);
    let range = start..start + key_end;
    let finding = Finding::mistake(range.clone(), What::EqualsMissing { key: excerpt(name) });
    if key_end < words.len() {
        let colon = start + name.len()..range.end;
        finding.fixed_by(Fix::one(FixKind::AddEquals, colon, " ="))
    } else {
        finding
    }
}

fn not_closed(
    text: &str,
    lines: &Lines,
    description: &str,
    context: Option<Range<usize>>,
    at: Range<usize>,
) -> Finding {
    let opener = context.map_or(at.start, |context| context.start);
    let closer = if description.ends_with("inline table") { '}' } else { ']' };
    let end = end_before(text, at.start);
    let with = if description == "unclosed array table" && !text[..end].ends_with(']') {
        "]]"
    } else if closer == ']' {
        "]"
    } else {
        "}"
    };
    let what = What::NotClosed { closer, line: lines.of(opener) };
    let fix = Fix::one(FixKind::Close { closer }, end..end, with);
    Finding::mistake(end..end, what).also(opener..opener + 1).fixed_by(fix)
}

/// The parser takes words with spaces between them as one value that wants
/// quotes. In an array, two values there want a comma instead.
fn not_quoted(text: &str, at: Range<usize>) -> Finding {
    let word = text[at.clone()].trim_end();
    let range = at.start..at.start + word.len();
    let line = text[..at.start].rfind(['\n', '\r']).map_or(0, |found| found + 1);
    let before = &text[line..at.start];
    if word.is_empty() {
        let after = excerpt(before.trim());
        return Finding::mistake(range, What::ValueMissing { after });
    }
    let in_array = before.matches('[').count() > before.matches(']').count();
    if let Some((first, _)) = word.split_once([' ', '\t'])
        && in_array
        && is_value(first)
    {
        let end = at.start + first.len();
        let after = excerpt(first);
        let fix = Fix::one(FixKind::AddComma, end..end, ",");
        return Finding::mistake(at.start..end, What::CommaMissing { after }).fixed_by(fix);
    }
    if let Some(inner) = word.strip_prefix(['“', '”', '„'])
        && let Some(inner) = inner.strip_suffix(['“', '”'])
        && !inner.contains(['"', '\\'])
    {
        let fix = Fix::one(FixKind::DoubleQuotes, range.clone(), format!("\"{inner}\""));
        return Finding::mistake(range, What::CurlyQuotes).fixed_by(fix);
    }
    if text[range.end..].trim_start_matches([' ', '\t']).starts_with('=')
        && let Some((_, key)) = word.rsplit_once([' ', '\t'])
    {
        // A second key on the line of the first.
        let found = excerpt(key);
        return Finding::mistake(range.end - key.len()..range.end, What::Unexpected { found });
    }
    let finding = Finding::mistake(range.clone(), What::NotQuoted { word: excerpt(word) });
    // Quotes would make text of what stands for no value in other formats.
    if matches!(word.to_ascii_lowercase().as_str(), "null" | "nil" | "none") {
        return finding;
    }
    if word.contains(['"', '\'', '[', ']', '{', '}', ',']) {
        finding
    } else {
        let quoted = format!("\"{}\"", word.replace('\\', "\\\\"));
        finding.fixed_by(Fix::one(FixKind::Quote, range, quoted))
    }
}

fn is_value(word: &str) -> bool {
    matches!(word, "true" | "false") || word.starts_with(['"', '\'']) || word.parse::<f64>().is_ok()
}
