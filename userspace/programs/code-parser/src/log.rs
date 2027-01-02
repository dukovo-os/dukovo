// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Logs. They have no grammar, but in most of them each line says when, how
//! bad, and often which computer: that is all that has a color.

use std::ops::Range;

use dukui_code_protocol::{Span, Token};

use crate::text::Text;

/// How far into a line the time and the level are looked for: what comes
/// later is what happened.
const HEAD: usize = 128;

/// How much of a line is looked at.
const LINE_MAX: usize = 16 << 10;

const LEVELS: [(Token, &[&str]); 4] = [
    (
        Token::Error,
        &["error", "err", "fatal", "critical", "crit", "panic", "alert", "emerg", "severe"],
    ),
    (Token::Warning, &["warning", "warn"]),
    (Token::Info, &["info", "notice"]),
    (Token::Debug, &["debug", "trace", "verbose"]),
];

const MONTHS: [&str; 12] =
    ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/// What is found in the lines of `range`.
pub(crate) fn spans(text: &Text, range: Range<usize>) -> Vec<Span> {
    let start = match text.line_start(range.start) {
        // Within a line that never ends: its head is far away.
        start if range.start - start > LINE_MAX => range.start,
        start => start,
    };
    let bytes = text.slice(start..range.end);
    let mut spans = Vec::new();
    let mut at = start;
    for line in bytes.split_inclusive('\n') {
        read(&line[..line.floor_char_boundary(LINE_MAX)], at, &mut spans);
        at += line.len();
    }
    spans
}

fn read(line: &str, start: usize, spans: &mut Vec<Span>) {
    let bytes = line.as_bytes();
    let is_apart = |byte: u8| {
        byte.is_ascii_whitespace()
            || matches!(
                byte,
                b'[' | b']' | b'(' | b')' | b'<' | b'>' | b'|' | b'"' | b'\'' | b',' | b';' | b'='
            )
    };
    let (mut at, mut has_level, mut had_month) = (0_usize, false, false);
    for word in bytes.split(|&byte| is_apart(byte)) {
        let (from, before) = (at, at.checked_sub(1).map(|before| bytes[before]));
        let after = bytes.get(at + word.len()).copied();
        at += word.len() + 1;
        let colon = word.last() == Some(&b':');
        let word = word.strip_suffix(b":").unwrap_or(word);
        let is_month = MONTHS.iter().any(|month| month.as_bytes() == word);
        let is_day =
            had_month && word.len() <= 2 && !word.is_empty() && word.iter().all(u8::is_ascii_digit);
        // `Jan  2` has a gap in it.
        had_month = is_month || (had_month && word.is_empty());
        let token = if from < HEAD && (is_month || is_day || is_time(word)) {
            Some(Token::Time)
        } else if is_address(word) {
            Some(Token::Address)
        } else if has_level || from >= HEAD {
            None
        } else {
            // `an error` in what happened is a word; `ERROR`, `error:` and
            // `[error]` are levels.
            let is_set_off = colon
                || !word.iter().any(u8::is_ascii_lowercase)
                || matches!(
                    (before, after),
                    (Some(b'[' | b'<' | b'(' | b'='), _) | (_, Some(b']' | b'>' | b')' | b'|'))
                );
            level(word).filter(|_| is_set_off)
        };
        has_level |=
            matches!(token, Some(Token::Error | Token::Warning | Token::Info | Token::Debug));
        if let Some(token) = token {
            spans.push(Span { range: start + from..start + from + word.len(), token });
        }
    }
}

fn level(word: &[u8]) -> Option<Token> {
    let is_in =
        |names: &[&str]| names.iter().any(|name| name.as_bytes().eq_ignore_ascii_case(word));
    LEVELS.iter().find(|(_, names)| is_in(names)).map(|(token, _)| *token)
}

/// Whether it begins as `2026-01-02` or `03:04`, or is seconds since a
/// computer started: `12.345678`.
fn is_time(word: &[u8]) -> bool {
    let is_like = |form: &[u8]| {
        word.len() >= form.len()
            && form.iter().zip(word).all(|(form, byte)| match form {
                b'0' => byte.is_ascii_digit(),
                b'-' => matches!(byte, b'-' | b'/'),
                form => form == byte,
            })
    };
    let seconds = || {
        let point = word.iter().position(|&byte| byte == b'.')?;
        let is_number = |part: &[u8]| !part.is_empty() && part.iter().all(u8::is_ascii_digit);
        Some(is_number(&word[..point]) && word.len() - point == 7 && is_number(&word[point + 1..]))
    };
    is_like(b"0000-00-00") || is_like(b"00:00") || seconds() == Some(true)
}

/// Whether it is an address of either kind, with a port or a prefix or
/// without.
fn is_address(word: &[u8]) -> bool {
    let Ok(word) = std::str::from_utf8(word) else { return false };
    let is_plain = |word: &str| {
        // `a::b` is more often a name in a program than an address.
        word.bytes().any(|byte| byte.is_ascii_digit()) && word.parse::<std::net::IpAddr>().is_ok()
    };
    let is_count = |word: &str| !word.is_empty() && word.bytes().all(|byte| byte.is_ascii_digit());
    word.len() <= 64
        && (is_plain(word)
            || word.parse::<std::net::SocketAddr>().is_ok()
            || word
                .split_once('/')
                .is_some_and(|(address, rest)| is_plain(address) && is_count(rest)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(text: &str) -> Vec<(&str, &'static str)> {
        let spans = spans(&text.into(), 0..text.len());
        spans.into_iter().map(|span| (&text[span.range], span.token.name())).collect()
    }

    #[test]
    fn a_line_says_when_how_bad_and_where() {
        assert_eq!(
            found("2026-01-02T03:04:05Z ERROR no answer of 10.0.0.1:80\n"),
            [("2026-01-02T03:04:05Z", "time"), ("ERROR", "error"), ("10.0.0.1:80", "address")]
        );
        assert_eq!(
            found("Jan  2 03:04:05 warn: fe80::1 is gone"),
            [
                ("Jan", "time"),
                ("2", "time"),
                ("03:04:05", "time"),
                ("warn", "warning"),
                ("fe80::1", "address")
            ]
        );
        assert_eq!(
            found("[   12.345678] level=debug x\n[info] y 10.0.0.0/8"),
            [
                ("12.345678", "time"),
                ("debug", "debug"),
                ("info", "info"),
                ("10.0.0.0/8", "address")
            ]
        );
    }

    #[test]
    fn a_word_in_what_happened_is_no_level() {
        assert_eq!(found("this error is none, and a::b and 1.2.3 no address"), []);
        assert_eq!(found("INFO an ERROR"), [("INFO", "info")]);
    }

    #[test]
    fn a_part_is_read_from_the_start_of_its_line() {
        let text = Text::from("INFO a\nWARN b\nINFO c\n");
        let spans = spans(&text, 9..14);
        assert_eq!(spans, [Span { range: 7..11, token: Token::Warning }]);
    }
}
