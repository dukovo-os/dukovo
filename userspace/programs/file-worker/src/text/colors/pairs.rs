// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is made of lines or values: settings, JSON, and lists of changes.

use file_work::inside::What;

use super::{Colors, name, number};
use crate::text::languages::Language;

/// Whether `word` is a number, a date or a version.
fn is_number(word: &str) -> bool {
    let digits = word.trim_start_matches(['-', '+']);
    let is_in = |letter: char| letter.is_ascii_hexdigit() || "_xo.:+-TZ".contains(letter);
    digits.starts_with(|letter: char| letter.is_ascii_digit()) && digits.chars().all(is_in)
}

/// How many bytes of `line` are a key's: up to `=`, or to `:` with room
/// after it.
fn key(line: &str) -> Option<usize> {
    let quoted = line.chars().next().filter(|letter| matches!(letter, '"' | '\''));
    if let Some(quote) = quoted {
        let end = line[1..].find(quote)? + 2;
        let after = line[end..].trim_start();
        return after.starts_with([':', '=']).then_some(end);
    }
    for (at, letter) in line.char_indices() {
        let is_end = match letter {
            '=' => true,
            ':' => line[at + 1..].is_empty() || line[at + 1..].starts_with([' ', '\t']),
            // A key has none of these.
            '#' | ';' | '"' | '{' | '[' | '(' if at == 0 || letter == '"' => return None,
            _ => false,
        };
        if is_end {
            let key = line[..at].trim_end();
            return (!key.is_empty()).then_some(key.len());
        }
    }
    None
}

impl Colors<'_> {
    /// Values in brackets, some with names.
    pub(super) fn values(&mut self, language: &Language) {
        while let Some(letter) = self.next() {
            let start = self.at;
            if self.between(language.long_remarks, What::Comment) || self.remark(language.remarks) {
                continue;
            }
            if self.between(language.texts, What::Text) {
                if self.is_a_key()
                    && let Some(last) = self.parts.last_mut()
                    && last.start as usize == start
                {
                    last.what = What::Name;
                }
            } else if letter.is_ascii_digit() {
                self.put(number(self.rest()), What::Number);
            } else if letter.is_alphabetic() || matches!(letter, '_' | '$') {
                let length = name(&self.rest()[letter.len_utf8()..], false) + letter.len_utf8();
                let word = &self.rest()[..length];
                let is_value = language.values.split(' ').any(|value| value == word);
                self.skip(length);
                let is_key = self.is_a_key();
                self.at = start;
                match (is_key, is_value) {
                    (true, _) => self.put(length, What::Name),
                    (false, true) => self.put(length, What::Number),
                    (false, false) => self.skip(length),
                }
            } else {
                self.skip_letter();
            }
        }
    }

    /// Whether a colon is next, but for room.
    fn is_a_key(&self) -> bool {
        self.rest().trim_start_matches([' ', '\t']).starts_with(':')
    }

    /// Lines of a name and its value.
    pub(super) fn pairs(&mut self, language: &Language) {
        // How far in the name is whose text goes over the lines that follow.
        let mut over: Option<usize> = None;
        while self.at < self.text.len() {
            let line = &self.rest()[..self.line()];
            let far = line.len() - line.trim_start().len();
            let bare = line.trim();
            self.skip(far);
            if over.is_some_and(|name| bare.is_empty() || far > name) {
                self.put(bare.len(), What::Text);
            } else if far == 0
                && bare.starts_with('[')
                && let section = bare.split(" #").next().unwrap_or(bare).trim_end()
                && section.ends_with(']')
            {
                over = None;
                self.put(section.len(), What::Heading);
                let room = self.rest().len() - self.rest().trim_start_matches(' ').len();
                self.skip(room);
                let _ = self.remark(language.remarks);
            } else {
                over = self.pair(language).then_some(far);
            }
            self.skip(self.line());
            self.skip_letter();
        }
    }

    /// One name and its value, or a value alone. Whether its text is on the
    /// lines that follow.
    fn pair(&mut self, language: &Language) -> bool {
        while self.rest().starts_with("- ") {
            self.skip(1);
            let rest = self.rest();
            self.skip(rest.len() - rest.trim_start_matches(' ').len());
        }
        if let Some(length) = key(&self.rest()[..self.line()]) {
            self.put(length, What::Name);
            let line = &self.rest()[..self.line()];
            // Up to the mark, and past it.
            self.skip(line.find([':', '=']).map_or(0, |at| at + 1));
        }
        // Whether a value may begin here.
        let mut is_start = true;
        while let Some(letter) = self.next().filter(|letter| *letter != '\n') {
            if letter.is_whitespace() {
                self.skip_letter();
            } else if self.before().is_none_or(char::is_whitespace) && self.remark(language.remarks)
            {
                break;
            } else if is_start && self.between(language.texts, What::Text) {
                is_start = false;
            } else if ",[]{}".contains(letter) {
                self.skip(1);
                is_start = true;
            } else {
                let line = &self.rest()[..self.line()];
                let length = line.find([' ', '\t', ',', '[', ']', '{', '}']).unwrap_or(line.len());
                let (word, after) = line.split_at(length);
                let after = after.trim_start();
                let is_alone =
                    is_start && (after.is_empty() || after.starts_with([',', ']', '}', '#']));
                if is_alone
                    && word.starts_with(['|', '>'])
                    && !word[1..].contains(char::is_alphabetic)
                {
                    return true;
                }
                let is_value =
                    || language.values.split(' ').any(|it| it.eq_ignore_ascii_case(word));
                if is_alone && (is_number(word) || is_value()) {
                    self.put(length, What::Number);
                } else if is_start && after.starts_with('=') {
                    self.put(length, What::Name);
                } else if is_start && word.starts_with(['&', '*', '!']) && word.len() > 1 {
                    self.put(length, What::Directive);
                    continue;
                } else {
                    self.skip(length);
                }
                // What follows the mark is a value again.
                is_start = after.starts_with('=');
                if is_start {
                    self.skip(self.rest().find('=').map_or(0, |at| at + 1));
                }
            }
        }
        false
    }

    /// A list of changes, as `diff -u` writes it.
    pub(super) fn changes(&mut self) {
        let mut was_from = false;
        while self.at < self.text.len() {
            let line = &self.rest()[..self.line()];
            let after = self.rest().get(line.len() + 1..).unwrap_or_default();
            let is_from = line.starts_with("--- ") && after.starts_with("+++ ");
            let is_head = is_from
                || was_from
                || ["diff ", "index ", "new file ", "deleted file ", "similarity ", "rename "]
                    .iter()
                    .any(|start| line.starts_with(start));
            was_from = is_from;
            let what = match line.as_bytes().first() {
                _ if is_head => Some(What::Heading),
                Some(b'@') => Some(What::Directive),
                Some(b'+') => Some(What::Added),
                Some(b'-') => Some(What::Removed),
                Some(b'\\') => Some(What::Comment),
                _ => None,
            };
            match what {
                Some(what) => self.put(line.len(), what),
                None => self.skip(line.len()),
            }
            self.skip_letter();
        }
    }
}
