// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the parts of a text are, by the rows of [`languages`].
//!
//! This reads no language as its compiler would. It goes through the text
//! once, from left to right, and never back, so that no text takes long;
//! where it is wrong, a word has another color.
//!
//! [`languages`]: super::languages

use std::collections::HashMap;

use file_work::inside::{PARTS_MAX, Part, What};

use super::languages::{Between, Language, Way};

mod pairs;
pub mod tags;

/// The parts of `text`, which is in `language`.
pub fn of(text: &str, language: &'static Language) -> Vec<Part> {
    let mut colors = Colors { text, at: 0, parts: Vec::new() };
    match language.way {
        Way::Code | Way::Styles => colors.code(language),
        Way::Tags => colors.tags(),
        Way::Values => colors.values(language),
        Way::Pairs => colors.pairs(language),
        Way::Changes => colors.changes(),
        // It is shown as it is meant, not as it is written.
        Way::Markdown => {}
    }
    colors.parts
}

/// How far a text was read, and what was found.
struct Colors<'a> {
    text: &'a str,
    at: usize,
    parts: Vec<Part>,
}

/// The words of a language, and what each is.
struct Words {
    language: &'static Language,
    all: HashMap<&'static str, What>,
}

impl Words {
    fn of(language: &'static Language) -> Words {
        let mut all = HashMap::new();
        for (words, what) in [
            (language.functions, What::Function),
            (language.types, What::Type),
            (language.values, What::Number),
            (language.words, What::Keyword),
        ] {
            all.extend(words.split_whitespace().map(|word| (word, what)));
        }
        Words { language, all }
    }

    fn get(&self, word: &str) -> Option<What> {
        let small = self.language.any_case.then(|| word.to_ascii_lowercase());
        let found = small.and_then(|small| self.all.get(small.as_str()));
        found.or_else(|| self.all.get(word)).copied()
    }
}

/// How many bytes at the start of `text` are a name's.
fn name(text: &str, dashes: bool) -> usize {
    let is_in = |letter: char| letter.is_alphanumeric() || letter == '_' || dashes && letter == '-';
    text.find(|letter| !is_in(letter)).unwrap_or(text.len())
}

/// How many bytes at the start of `text`, which begins with a digit, are a
/// number's.
fn number(text: &str) -> usize {
    let bytes = text.as_bytes();
    let is_hex = bytes.get(1).is_some_and(|byte| matches!(byte, b'x' | b'X'));
    let mut length = 1;
    while let Some(byte) = bytes.get(length) {
        let before = bytes[length - 1];
        let is_next_digit = bytes.get(length + 1).is_some_and(u8::is_ascii_digit);
        let goes_on = match byte {
            b'.' => is_next_digit,
            b'+' | b'-' => !is_hex && matches!(before, b'e' | b'E') && is_next_digit,
            byte => byte.is_ascii_alphanumeric() || *byte == b'_',
        };
        if !goes_on {
            break;
        }
        length += 1;
    }
    length
}

impl Between {
    /// How many bytes of `text`, which begins with it, are in it.
    fn length(&self, text: &str) -> usize {
        let mut at = self.start.len();
        loop {
            let left = &text[at..];
            if left.starts_with(self.end) {
                return at + self.end.len();
            }
            let mut letters = left.chars();
            match letters.next() {
                None => return at,
                Some('\n') if !self.lines => return at,
                Some('\\') if self.escapes => {
                    at += 1 + letters.next().map_or(0, char::len_utf8);
                }
                Some(letter) => at += letter.len_utf8(),
            }
        }
    }
}

impl<'a> Colors<'a> {
    fn rest(&self) -> &'a str {
        &self.text[self.at..]
    }

    /// The letter ahead.
    fn next(&self) -> Option<char> {
        self.rest().chars().next()
    }

    /// The letter behind.
    fn before(&self) -> Option<char> {
        self.text[..self.at].chars().next_back()
    }

    fn is_in_name(&self) -> bool {
        self.before().is_some_and(|letter| letter.is_alphanumeric() || letter == '_')
    }

    /// Goes on by `length` bytes, which have no color.
    fn skip(&mut self, length: usize) {
        self.at += length;
    }

    /// Goes on to the letter after the next.
    fn skip_letter(&mut self) {
        self.at += self.next().map_or(0, char::len_utf8);
    }

    /// Goes on by `length` bytes, which are `what`.
    fn put(&mut self, length: usize, what: What) {
        let place = (u32::try_from(self.at), u32::try_from(self.at + length));
        self.at += length;
        let (Ok(start), Ok(end)) = place else { return };
        let has_room = self.parts.len() < PARTS_MAX;
        match self.parts.last_mut() {
            Some(last) if last.end == start && last.what == what => last.end = end,
            _ if start < end && has_room => {
                self.parts.push(Part { start, end, what });
            }
            _ => {}
        }
    }

    /// How many bytes the rest of the line has.
    fn line(&self) -> usize {
        let rest = self.rest();
        rest.find('\n').unwrap_or(rest.len())
    }

    /// Whether nothing but room is before this on its line.
    fn is_first(&self) -> bool {
        let before = self.text[..self.at].trim_end_matches([' ', '\t']);
        before.is_empty() || before.ends_with('\n')
    }

    fn code(&mut self, language: &'static Language) {
        let words = Words::of(language);
        while let Some(letter) = self.next() {
            if letter.is_whitespace()
                || self.between(language.long_remarks, What::Comment)
                || self.remark(language.remarks)
                || self.between(language.texts, What::Text)
                || self.one_letter(language)
                || self.directive(language, letter)
                || self.sigil(language, letter)
            {
                // What is no room was gone past.
                if letter.is_whitespace() {
                    self.skip_letter();
                }
            } else if letter.is_ascii_digit() {
                self.put(number(self.rest()), What::Number);
            } else if letter.is_alphabetic() || letter == '_' {
                self.word(&words);
            } else if letter == '#' && language.way == Way::Styles {
                // A color, or what a style is for.
                let length = name(&self.rest()[1..], true);
                let is_color = self.rest()[1..=length].bytes().all(|byte| byte.is_ascii_hexdigit());
                let is_color = is_color && matches!(length, 3 | 4 | 6 | 8);
                if is_color { self.put(1 + length, What::Number) } else { self.skip(1 + length) }
            } else {
                self.skip_letter();
            }
        }
    }

    /// Takes a text or a long remark, if one begins here.
    fn between(&mut self, all: &[Between], what: What) -> bool {
        let rest = self.rest();
        let begins = |one: &&Between| {
            rest.starts_with(one.start) && (!one.start.starts_with('=') || self.is_first())
        };
        let Some(one) = all.iter().find(begins) else { return false };
        self.put(one.length(rest), what);
        true
    }

    /// Takes a remark that ends with its line, if one begins here.
    fn remark(&mut self, marks: &[&str]) -> bool {
        let rest = self.rest();
        let Some(mark) = marks.iter().find(|mark| rest.starts_with(**mark)) else { return false };
        let before = self.before();
        let is_one = match mark.as_bytes()[0] {
            // Within a word these mean something else: `$#`, `C#`.
            b'#' | b'r' | b'R' => {
                before.is_none_or(|it| it.is_whitespace() || ";(){}[],@".contains(it))
            }
            // An address: `https://`.
            b'/' => before != Some(':'),
            _ => true,
        };
        if is_one {
            self.put(self.line(), What::Comment);
        }
        is_one
    }

    /// Takes a letter between single marks, `'a'`, in a language where such
    /// a mark alone is part of a name: `&'a str`.
    fn one_letter(&mut self, language: &Language) -> bool {
        let Some(rest) = self.rest().strip_prefix('\'') else { return false };
        if self.is_in_name() {
            return false;
        }
        let mut letters = rest.chars();
        let length = match letters.next() {
            // As long as `'\u{10ffff}'`.
            Some('\\') if language.way == Way::Code => {
                let end = rest.char_indices().skip(2).take(10).find(|(_, letter)| *letter == '\'');
                end.map(|(at, _)| at)
            }
            Some('\n') | None => None,
            Some(letter) => letters.next().filter(|&next| next == '\'').map(|_| letter.len_utf8()),
        };
        if let Some(length) = length {
            self.put(length + 2, What::Text);
        }
        length.is_some()
    }

    /// Takes what is said to the tool, if it begins here.
    fn directive(&mut self, language: &Language, letter: char) -> bool {
        if !language.directives.contains(letter) {
            return false;
        }
        let rest = &self.rest()[1..];
        let length = match letter {
            '#' if rest.starts_with(['[', '!']) => in_brackets(rest),
            '#' if self.is_first() => {
                let room = rest.len() - rest.trim_start_matches(' ').len();
                room + name(&rest[room..], false)
            }
            '.' if self.is_first() => name(rest, false),
            '#' | '.' => 0,
            // A mark that is written so is none: `\%`.
            '\\' => match name(rest, false) {
                0 => rest.chars().next().filter(|it| *it != '\n').map_or(0, char::len_utf8),
                length => length,
            },
            _ => name(rest, language.way == Way::Styles),
        };
        if length > 0 {
            self.put(1 + length, What::Directive);
        }
        length > 0
    }

    /// Takes the name of a value with the mark before it, `$HOME`, if it
    /// begins here.
    fn sigil(&mut self, language: &Language, letter: char) -> bool {
        if !language.sigils.contains(letter) {
            return false;
        }
        let rest = &self.rest()[1..];
        // Twice the mark: `@@count`, `$$`, `%%i`.
        let doubled = usize::from(rest.starts_with(letter));
        let length = if rest.starts_with('{') {
            let line = rest.split('\n').next().unwrap_or_default();
            line.find('}').map_or(0, |end| end + 1)
        } else if letter == '$' && rest.starts_with(['?', '!', '#', '*', '@', '-']) {
            1
        } else {
            doubled + name(&rest[doubled..], false)
        };
        if length == 0 || length == doubled && letter != '$' {
            return false;
        }
        // `%PATH%`, in batch files.
        let is_closed = letter == '%' && language.commands && rest[length..].starts_with('%');
        self.put(1 + length + usize::from(is_closed), What::Name);
        true
    }

    /// Whether a command may begin here: first on its line, or after what
    /// goes before one.
    fn begins_a_command(&self) -> bool {
        let before = self.text[..self.at].trim_end_matches([' ', '\t']);
        let is_led = self
            .parts
            .last()
            .is_some_and(|last| last.what == What::Keyword && last.end as usize == before.len());
        is_led || before.is_empty() || before.ends_with(['\n', '|', ';', '&', '(', '{', '`', '@'])
    }

    fn word(&mut self, words: &Words) {
        let language = words.language;
        let rest = self.rest();
        let length = name(rest, language.way == Way::Styles);
        let (word, after) = rest.split_at(length);
        let known = words.get(word).filter(|what| match what {
            // `x.match` is no word of the language's.
            What::Keyword | What::Type => self.before() != Some('.'),
            What::Function => !language.commands || self.begins_a_command(),
            _ => true,
        });
        let is_called = || {
            let bracket = after.starts_with('(');
            // A macro of Rust's.
            language.calls
                && (bracket || ["!(", "![", "! {", "!{"].iter().any(|it| after.starts_with(it)))
        };
        let what = if known.is_some() {
            known
        } else if language.way == Way::Styles
            && after.starts_with(':')
            && !after[1..].starts_with(':')
        {
            // `a:hover {` has none: it is what a style is for.
            let end = after.find([';', '{', '}']).and_then(|at| after[at..].chars().next());
            (end != Some('{')).then_some(What::Name)
        } else if is_called() {
            Some(What::Function)
        } else if language.capitals && word.starts_with(char::is_uppercase) {
            // One in capitals only is a value.
            let is_type = word.len() == 1 || word.contains(char::is_lowercase);
            Some(if is_type { What::Type } else { What::Name })
        } else {
            None
        };
        match what {
            Some(what) => self.put(length, what),
            None => self.skip(length),
        }
    }
}

/// How many bytes of `text` there are to the bracket that closes its first
/// one, or none where it is not closed.
fn in_brackets(text: &str) -> usize {
    let mut open = 0usize;
    for (at, letter) in text.char_indices() {
        match letter {
            '[' => open += 1,
            ']' => {
                open = open.saturating_sub(1);
                if open == 0 {
                    return at + 1;
                }
            }
            '!' if at == 0 => {}
            _ if open == 0 => return 0,
            _ => {}
        }
    }
    0
}
