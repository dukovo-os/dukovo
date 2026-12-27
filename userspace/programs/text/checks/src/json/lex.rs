// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! JSON's tokens. A token that is wrong within itself is still a token, with
//! its [`Flaw`], so that the reader goes on with what was meant.

use std::ops::Range;

use crate::chars;

/// The sorts of tokens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Sort {
    OpenObject,
    CloseObject,
    OpenArray,
    CloseArray,
    Colon,
    Comma,
    /// A string, in double quotes or, mistaken, in single ones.
    String,
    /// What starts as a number does.
    Number,
    /// `true`, `false`, `null` or any other bare word.
    Word,
    /// A `//` comment, without its line break.
    LineComment,
    /// A `/* */` comment.
    BlockComment,
    /// A character that starts no token.
    Junk,
}

/// What is wrong within a token.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Flaw {
    /// The string or comment runs to the end of its line or of the text.
    NotClosed,
    /// A backslash escape that JSON does not have, at these bytes.
    Escape(Range<usize>),
    /// A control character inside a string.
    Control(usize),
    /// A run of spaces other than space, tab, line feed and carriage return,
    /// which stands before the token.
    OddSpace(Range<usize>),
    /// The quotes around the string are the curly ones of a word processor.
    CurlyQuotes,
    /// The comment starts with `#`, as in other formats.
    Hash,
}

/// One token.
#[derive(Debug)]
pub(crate) struct Token {
    pub sort: Sort,
    pub range: Range<usize>,
    pub flaws: Vec<Flaw>,
}

/// The tokens of `text` between `range.start` and `range.end`.
pub(crate) struct Lexer<'a> {
    text: &'a str,
    at: usize,
    end: usize,
}

impl<'a> Lexer<'a> {
    pub(crate) fn new(text: &'a str, range: Range<usize>) -> Lexer<'a> {
        Lexer { text, at: range.start, end: range.end }
    }

    fn rest(&self) -> &'a str {
        &self.text[self.at..self.end]
    }

    /// Passes over space, and notes the spaces JSON does not count as such.
    fn space(&mut self, flaws: &mut Vec<Flaw>) {
        while let Some(next) = self.rest().chars().next() {
            match next {
                ' ' | '\t' | '\n' | '\r' => {}
                // The first run of odd spaces says it for the rest.
                odd if chars::is_odd_space(odd) => match flaws.last_mut() {
                    Some(Flaw::OddSpace(run)) if run.end == self.at => run.end += odd.len_utf8(),
                    Some(_) => {}
                    None => flaws.push(Flaw::OddSpace(self.at..self.at + odd.len_utf8())),
                },
                _ => break,
            }
            self.at += next.len_utf8();
        }
    }

    fn string(&mut self, quote: u8, flaws: &mut Vec<Flaw>) {
        let bytes = self.text.as_bytes();
        let mut at = self.at + 1;
        while at < self.end {
            match bytes[at] {
                byte if byte == quote => {
                    self.at = at + 1;
                    return;
                }
                b'\n' | b'\r' => break,
                // What stands in single quotes is meant to be read as in
                // JavaScript, which escapes them.
                b'\\' if quote == b'\'' && bytes.get(at + 1) == Some(&quote) => at += 2,
                b'\\' => at = self.escape(at, flaws),
                byte => {
                    // The first control character says it for the rest.
                    if byte < 0x20 && !flaws.iter().any(|f| matches!(f, Flaw::Control(_))) {
                        flaws.push(Flaw::Control(at));
                    }
                    at += 1;
                }
            }
        }
        flaws.push(Flaw::NotClosed);
        self.at = at.min(self.end);
    }

    /// How long the string in curly quotes at the reader's place is, if it is
    /// one: it closes on its line.
    fn curly(&self) -> Option<usize> {
        let mut chars = self.rest().char_indices();
        let (_, first) = chars.next()?;
        let closers = curly_closers(first)?;
        chars
            .take_while(|(_, c)| !matches!(c, '\n' | '\r'))
            .find(|(_, c)| closers.contains(c))
            .map(|(at, c)| at + c.len_utf8())
    }

    /// Whether only space stands before the reader's place on its line.
    fn line_begins(&self) -> bool {
        let before = self.text[..self.at].trim_end_matches([' ', '\t', '\u{feff}']);
        before.is_empty() || before.ends_with(['\n', '\r'])
    }

    /// Checks the escape whose backslash is at `at`, and gives where the
    /// string goes on.
    fn escape(&self, at: usize, flaws: &mut Vec<Flaw>) -> usize {
        let rest = &self.text[at + 1..self.end];
        let mut chars = rest.chars();
        let long = match chars.next() {
            Some('"' | '\\' | '/' | 'b' | 'f' | 'n' | 'r' | 't') => return at + 2,
            Some('u') => {
                let hex = chars.take(4).take_while(char::is_ascii_hexdigit).count();
                if hex == 4 {
                    return at + 6;
                }
                1 + hex
            }
            Some('\n' | '\r') | None => return at + 1,
            Some(other) => other.len_utf8(),
        };
        flaws.push(Flaw::Escape(at..at + 1 + long));
        at + 1 + long
    }

    fn block_comment(&mut self, flaws: &mut Vec<Flaw>) {
        match self.rest()[2..].find("*/") {
            Some(length) => self.at += 2 + length + 2,
            None => {
                flaws.push(Flaw::NotClosed);
                self.at = self.end;
            }
        }
    }

    /// Passes over the bytes of a word or a number.
    fn word(&mut self) {
        let rest = self.rest();
        let length = rest
            .find(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '$' | '+' | '-' | '.')))
            .unwrap_or(rest.len());
        self.at += length;
    }
}

impl Iterator for Lexer<'_> {
    type Item = Token;

    fn next(&mut self) -> Option<Token> {
        let mut flaws = Vec::new();
        self.space(&mut flaws);
        let start = self.at;
        let Some(first) = self.rest().chars().next() else {
            // Odd spaces at the very end still need a token to hold them.
            let Some(Flaw::OddSpace(run)) = flaws.first() else {
                return None;
            };
            let at = run.start;
            return Some(Token { sort: Sort::LineComment, range: at..at, flaws });
        };
        if let Some(length) = self.curly() {
            flaws.push(Flaw::CurlyQuotes);
            self.at += length;
            return Some(Token { sort: Sort::String, range: start..self.at, flaws });
        }
        let sort = match first {
            '{' | '}' | '[' | ']' | ':' | ',' => {
                self.at += 1;
                match first {
                    '{' => Sort::OpenObject,
                    '}' => Sort::CloseObject,
                    '[' => Sort::OpenArray,
                    ']' => Sort::CloseArray,
                    ':' => Sort::Colon,
                    _ => Sort::Comma,
                }
            }
            '"' | '\'' => {
                self.string(first as u8, &mut flaws);
                Sort::String
            }
            '#' if self.line_begins() => {
                flaws.push(Flaw::Hash);
                let rest = self.rest();
                self.at += rest.find(['\n', '\r']).unwrap_or(rest.len());
                Sort::LineComment
            }
            '/' if self.rest().starts_with("//") => {
                let rest = self.rest();
                self.at += rest.find(['\n', '\r']).unwrap_or(rest.len());
                Sort::LineComment
            }
            '/' if self.rest().starts_with("/*") => {
                self.block_comment(&mut flaws);
                Sort::BlockComment
            }
            '-' | '+' | '.' | '0'..='9' => {
                self.word();
                Sort::Number
            }
            letter if letter.is_alphabetic() || matches!(letter, '_' | '$') => {
                self.word();
                Sort::Word
            }
            other => {
                self.at += other.len_utf8();
                Sort::Junk
            }
        };
        Some(Token { sort, range: start..self.at, flaws })
    }
}

/// The quotes that close what the curly quote `opener` opens. German and
/// others open with the one that English closes with.
fn curly_closers(opener: char) -> Option<&'static [char]> {
    match opener {
        '“' | '”' | '„' => Some(&['“', '”']),
        '‘' | '’' | '‚' => Some(&['‘', '’']),
        _ => None,
    }
}

/// Whether `number` is a number as RFC 8259 writes one.
pub(crate) fn is_number(number: &str) -> bool {
    let digits = |text: &str| text.bytes().take_while(u8::is_ascii_digit).count();
    let mut rest = number.strip_prefix('-').unwrap_or(number);
    let whole = digits(rest);
    if whole == 0 || (whole > 1 && rest.starts_with('0')) {
        return false;
    }
    rest = &rest[whole..];
    if let Some(fraction) = rest.strip_prefix('.') {
        let count = digits(fraction);
        if count == 0 {
            return false;
        }
        rest = &fraction[count..];
    }
    if let Some(exponent) = rest.strip_prefix(['e', 'E']) {
        let exponent = exponent.strip_prefix(['+', '-']).unwrap_or(exponent);
        let count = digits(exponent);
        if count == 0 {
            return false;
        }
        rest = &exponent[count..];
    }
    rest.is_empty()
}

/// The text that the string token `quoted` stands for. What is wrong in it
/// stays as it is written.
pub(crate) fn decode(quoted: &str) -> String {
    let quote = quoted.chars().next().unwrap_or('"');
    let inner = &quoted[quote.len_utf8()..];
    let inner = match curly_closers(quote) {
        Some(closers) => inner.strip_suffix(closers),
        None => inner.strip_suffix(quote),
    }
    .unwrap_or(inner);
    if !inner.contains('\\') {
        return inner.to_string();
    }
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(next) = chars.next() {
        if next != '\\' {
            out.push(next);
            continue;
        }
        match chars.next() {
            Some('b') => out.push('\u{8}'),
            Some('f') => out.push('\u{c}'),
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('t') => out.push('\t'),
            Some('u') => match unicode(&mut chars) {
                Ok(character) => out.push(character),
                Err(half) => out.push_str(&half),
            },
            Some(other) => out.push(other),
            None => out.push('\\'),
        }
    }
    out
}

/// The character of a `\u` escape, its backslash and `u` read: one escape,
/// or the two of a surrogate pair. Half a pair, which RFC 8259 lets a string
/// hold and Rust's cannot, stays the escape that it is written as, so that
/// two keys which differ in it are two.
fn unicode(chars: &mut std::str::Chars<'_>) -> Result<char, String> {
    let hex = |chars: &mut std::str::Chars<'_>| {
        let digits = chars.as_str().get(..4)?;
        let code = u32::from_str_radix(digits, 16).ok()?;
        chars.nth(3);
        Some(code)
    };
    let Some(first) = hex(chars) else {
        return Ok(char::REPLACEMENT_CHARACTER);
    };
    let code = if (0xd800..0xdc00).contains(&first) && chars.as_str().starts_with("\\u") {
        let mut after = chars.clone();
        after.nth(1);
        match hex(&mut after) {
            Some(second @ 0xdc00..=0xdfff) => {
                *chars = after;
                0x10000 + ((first - 0xd800) << 10) + (second - 0xdc00)
            }
            _ => first,
        }
    } else {
        first
    };
    char::from_u32(code).ok_or_else(|| format!("\\u{code:04x}"))
}
