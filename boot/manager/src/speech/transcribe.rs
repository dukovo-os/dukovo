// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! From the text of a sentence to the recordings that say it (design 4.2).
//!
//! [`transcribe`] reads the words of a sentence one after the other and, at
//! each, takes the longest [`VOCABULARY`] entry that says what the text says
//! from there, ignoring case. So a whole sentence of [`crate::words`] is
//! one clip, "Dukovo Server" is one and not "Dukovo" and "Server", and a
//! sentence that holds a name is the clips of the words around it.
//!
//! What is not a word is read like this:
//!
//! - a number is a number word when it has one or two digits and no
//!   leading zero, and its digits one by one otherwise, so a version
//!   `1.2.1` is "one point two point one", `1.0.0-alpha.1` is "one point
//!   zero point zero alpha one", and a year is its four digits;
//! - a date, `Dec 20` or `2026-12-20`, is the month's name and the day;
//! - a lone `s` after a number is "seconds", as the screen's countdown
//!   writes it;
//! - a word no entry matches is spelled letter by letter, which a name the
//!   person gave a system usually is: [`unrecorded`] lists these;
//! - punctuation is not spoken, except that the end of a sentence and a
//!   parenthesis make a [`Said::Stop`], where the player pauses.
//!
//! [`spell`] names each character of the edit line instead.

use alloc::vec::Vec;

use super::vocabulary::{Clip, VOCABULARY, clip_of};

/// What a sentence is said with, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Said {
    /// A recording.
    Word(Clip),
    /// The end of a sentence or of a parenthesis, where the player pauses
    /// longer than between two words.
    Stop,
}

/// The clip of "zero"; the numbers up to ninety-nine follow it.
const ZERO: Clip = clip_of("zero");
/// The clip of "January"; the months follow it.
const JANUARY: Clip = clip_of("January");
/// The clip of the letter "A"; the letters follow it.
const LETTER_A: Clip = clip_of("A");
const POINT: Clip = clip_of("point");
const SECOND: Clip = clip_of("second");
const SECONDS: Clip = clip_of("seconds");

/// How a screen writes a month before a day.
const MONTHS: [&str; 12] =
    ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];

/// The characters of the edit line that have a name, besides letters and
/// digits.
const CHARACTERS: [(char, Clip); 8] = [
    ('=', clip_of("equals")),
    ('.', clip_of("dot")),
    ('-', clip_of("dash")),
    ('_', clip_of("underscore")),
    (',', clip_of("comma")),
    (':', clip_of("colon")),
    ('/', clip_of("slash")),
    (' ', clip_of("space")),
];

/// A piece of text, as the transcriber reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Token<'a> {
    /// Letters, and the apostrophes inside them.
    Word(&'a str),
    /// A run of digits.
    Number(&'a str),
    /// A full stop between two digits.
    Point,
    /// A hyphen between two digits.
    Dash,
    /// The end of a sentence, or a parenthesis.
    Stop,
}

impl Token<'_> {
    /// Whether two tokens say the same, ignoring the case of letters.
    fn says(self, other: Token<'_>) -> bool {
        match (self, other) {
            (Token::Word(left), Token::Word(right)) => left.eq_ignore_ascii_case(right),
            (Token::Number(left), Token::Number(right)) => left == right,
            (Token::Point, Token::Point)
            | (Token::Dash, Token::Dash)
            | (Token::Stop, Token::Stop) => true,
            _ => false,
        }
    }
}

/// The length in bytes of the word at the start of `text`, which starts
/// with a letter: letters, and an apostrophe that a letter follows.
fn word_length(text: &str) -> usize {
    let mut end = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        let inside = c == '\'' || c == '\u{2019}';
        if !(c.is_alphabetic() || inside && chars.peek().is_some_and(|&(_, c)| c.is_alphabetic())) {
            break;
        }
        end = at + c.len_utf8();
    }
    end
}

/// The tokens of `text`.
fn tokens(text: &str) -> Vec<Token<'_>> {
    let mut found: Vec<Token<'_>> = Vec::new();
    let mut at = 0;
    while let Some(c) = text[at..].chars().next() {
        let rest = &text[at..];
        if c.is_ascii_digit() {
            let length = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
            found.push(Token::Number(&rest[..length]));
            at += length;
            continue;
        }
        if c.is_alphabetic() {
            let length = word_length(rest);
            found.push(Token::Word(&rest[..length]));
            at += length;
            continue;
        }
        let before = text[..at].chars().next_back();
        let after = text[at + c.len_utf8()..].chars().next();
        let between_digits =
            before.is_some_and(|c| c.is_ascii_digit()) && after.is_some_and(|c| c.is_ascii_digit());
        let token = match c {
            '.' if between_digits => Some(Token::Point),
            '-' if between_digits => Some(Token::Dash),
            '.' | '!' | '?' if !after.is_some_and(char::is_alphanumeric) => Some(Token::Stop),
            '(' | ')' => Some(Token::Stop),
            _ => None,
        };
        if let Some(token) = token
            && (token != Token::Stop || found.last() != Some(&Token::Stop))
        {
            found.push(token);
        }
        at += c.len_utf8();
    }
    found
}

/// The tokens of an entry as the text must say them: its last stop is the
/// sentence's own, which the text's next token carries.
fn entry_tokens(entry: &str) -> Vec<Token<'_>> {
    let mut wanted = tokens(entry);
    if wanted.last() == Some(&Token::Stop) {
        wanted.pop();
    }
    wanted
}

/// The longest entry that `text` starts with, as the tokens it takes and
/// its clip; the first of those that are equally long.
fn longest(entries: &[Vec<Token<'_>>], text: &[Token<'_>]) -> Option<(usize, Clip)> {
    let mut best: Option<(usize, usize)> = None;
    for (index, wanted) in entries.iter().enumerate() {
        let fits = !wanted.is_empty()
            && wanted.len() <= text.len()
            && wanted.iter().zip(text).all(|(left, right)| left.says(*right));
        if fits && best.is_none_or(|(taken, _)| wanted.len() > taken) {
            best = Some((wanted.len(), index));
        }
    }
    // `index` is a place in the vocabulary, which fits a `u16`.
    best.map(|(taken, index)| (taken, Clip(index as u16)))
}

/// The clip of the number `value`, from zero to ninety-nine.
fn number(value: usize) -> Clip {
    // At most ninety-nine from the tokens' two digits.
    Clip(ZERO.0 + value as u16)
}

/// The clip of the letter `c`, an ASCII letter.
fn letter(c: char) -> Clip {
    Clip(LETTER_A.0 + u16::from(c.to_ascii_uppercase() as u8 - b'A'))
}

/// A number's digits as words: the number's word when it has one or two
/// digits and no leading zero, and each digit's word otherwise.
fn say_number(digits: &str, said: &mut Vec<Said>) {
    let whole = digits.len() == 1 || digits.len() == 2 && !digits.starts_with('0');
    if let (true, Ok(value)) = (whole, digits.parse::<usize>()) {
        said.push(Said::Word(number(value)));
        return;
    }
    for digit in digits.bytes() {
        said.push(Said::Word(number(usize::from(digit - b'0'))));
    }
}

/// The day a token holds: one or two digits, 1 to 31.
fn day(token: Token<'_>) -> Option<usize> {
    let Token::Number(digits) = token else { return None };
    let value = digits.parse::<usize>().ok().filter(|day| (1..=31).contains(day))?;
    (digits.len() <= 2).then_some(value)
}

/// A date at the start of `text`, `2026-12-20` or `Dec 20`: the month, the
/// day and how many tokens it takes.
fn date(text: &[Token<'_>]) -> Option<(usize, usize, usize)> {
    match text {
        [Token::Number(year), Token::Dash, Token::Number(month), Token::Dash, day_token, ..]
            if year.len() == 4 && month.len() == 2 =>
        {
            let month = month.parse::<usize>().ok().filter(|month| (1..=12).contains(month))?;
            Some((month, day(*day_token)?, 5))
        }
        [Token::Word(word), day_token, ..] => {
            let month = MONTHS.iter().position(|name| word.eq_ignore_ascii_case(name))? + 1;
            Some((month, day(*day_token)?, 2))
        }
        _ => None,
    }
}

/// What is said for the text `text`, and the words it spelled.
fn read(text: &str) -> (Vec<Said>, Vec<&str>) {
    let tokens = tokens(text);
    let entries: Vec<Vec<Token<'_>>> = VOCABULARY.iter().map(|entry| entry_tokens(entry)).collect();
    let (mut said, mut spelled) = (Vec::new(), Vec::new());
    let mut at = 0;
    while at < tokens.len() {
        let rest = &tokens[at..];
        if let Some((taken, clip)) = longest(&entries, rest) {
            said.push(Said::Word(clip));
            at += taken;
        } else if let Some((month, day, taken)) = date(rest) {
            said.push(Said::Word(Clip(JANUARY.0 + month as u16 - 1)));
            said.push(Said::Word(number(day)));
            at += taken;
        } else {
            at += one(rest, &mut said, &mut spelled);
        }
    }
    (said, spelled)
}

/// Says the token at the start of `rest`, which no entry or date starts,
/// and returns how many tokens it took.
fn one<'a>(rest: &[Token<'a>], said: &mut Vec<Said>, spelled: &mut Vec<&'a str>) -> usize {
    match rest[0] {
        Token::Number(digits) => {
            say_number(digits, said);
            // A lone `s` after a number is the countdown's unit.
            let seconds = matches!(rest.get(1), Some(Token::Word(unit)) if *unit == "s");
            if seconds {
                said.push(Said::Word(if digits == "1" { SECOND } else { SECONDS }));
            }
            1 + usize::from(seconds)
        }
        Token::Word(word) => {
            spelled.push(word);
            said.extend(
                word.chars().filter(char::is_ascii_alphabetic).map(|c| Said::Word(letter(c))),
            );
            1
        }
        Token::Point => {
            said.push(Said::Word(POINT));
            1
        }
        Token::Stop => {
            // A stop ends something said; one with nothing before it, or
            // after another, says nothing.
            if matches!(said.last(), Some(Said::Word(_))) {
                said.push(Said::Stop);
            }
            1
        }
        Token::Dash => 1,
    }
}

/// The recordings that say `text`.
#[must_use]
pub fn transcribe(text: &str) -> Vec<Said> {
    read(text).0
}

/// The words of `text` that [`transcribe`] spells because no entry says
/// them: names, mostly. A letter by itself is an entry, a key's name, and
/// is not listed.
#[must_use]
pub fn unrecorded(text: &str) -> Vec<&str> {
    read(text).1
}

/// The name of each character of `text`, for the edit line: letters, digits
/// and the characters in [`CHARACTERS`]. Any other character has no name
/// and is skipped.
#[must_use]
pub fn spell(text: &str) -> Vec<Said> {
    let mut said = Vec::new();
    for c in text.chars() {
        let clip = if c.is_ascii_alphabetic() {
            letter(c)
        } else if let Some(digit) = c.to_digit(10) {
            number(digit as usize)
        } else if let Some((_, clip)) = CHARACTERS.iter().find(|(named, _)| *named == c) {
            *clip
        } else {
            continue;
        };
        said.push(Said::Word(clip));
    }
    said
}

#[cfg(test)]
mod tests;
