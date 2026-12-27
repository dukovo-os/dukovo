// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! HTML and XML, with the scripts and styles in them.

use file_work::inside::What;

use super::Colors;
use crate::text::languages::{self, Language};

/// The longest name of a letter, `&CounterClockwiseContourIntegral;`.
const LETTER_LONGEST: usize = 33;

/// How many bytes at the start of `text` are the name of a tag or of one
/// of its attributes.
pub fn tag_name(text: &str) -> usize {
    let is_in = |letter: char| letter.is_alphanumeric() || "-_:.@".contains(letter);
    text.find(|letter| !is_in(letter)).unwrap_or(text.len())
}

/// How many bytes at the start of `text`, which begins with `&`, name a
/// letter; 0 where they do not.
pub fn letter(text: &str) -> usize {
    let is_in = |byte: &u8| byte.is_ascii_alphanumeric() || *byte == b'#';
    let length = text.bytes().skip(1).take(LETTER_LONGEST).take_while(is_in).count();
    if length > 0 && text[1 + length..].starts_with(';') { length + 2 } else { 0 }
}

/// Where in `text` the tag that ends the element `name` begins, or its end.
pub fn end_of(name: &str, text: &str) -> usize {
    let mut at = 0;
    while let Some(found) = text[at..].find("</") {
        at += found;
        let its = text.as_bytes().get(at + 2..at + 2 + name.len());
        if its.is_some_and(|its| its.eq_ignore_ascii_case(name.as_bytes())) {
            return at;
        }
        at += 2;
    }
    text.len()
}

impl Colors<'_> {
    pub(super) fn tags(&mut self) {
        while let Some(next) = self.next() {
            let rest = self.rest();
            let through = |end: &str| rest.find(end).map_or(rest.len(), |at| at + end.len());
            if rest.starts_with("<!--") {
                self.put(through("-->"), What::Comment);
            } else if rest.starts_with("<![CDATA[") {
                self.put("<![CDATA[".len(), What::Directive);
                let rest = self.rest();
                self.skip(rest.find("]]>").unwrap_or(rest.len()));
                self.put("]]>".len().min(self.rest().len()), What::Directive);
            } else if rest.starts_with("<!") || rest.starts_with("<?") {
                self.put(through(">"), What::Directive);
            } else if next == '<' {
                self.tag();
            } else if next == '&' && letter(rest) > 0 {
                self.put(letter(rest), What::Number);
            } else {
                self.skip_letter();
                let rest = self.rest();
                self.skip(rest.find(['<', '&']).unwrap_or(rest.len()));
            }
        }
    }

    /// One tag, and what is in a script or a style.
    fn tag(&mut self) {
        let is_end = self.rest().starts_with("</");
        self.skip(if is_end { 2 } else { 1 });
        let rest = self.rest();
        let its = &rest[..tag_name(rest)];
        self.put(its.len(), What::Keyword);
        if its.is_empty() {
            return;
        }
        while let Some(next) = self.next() {
            match next {
                // One that is not closed.
                '<' => return,
                '>' => break,
                '"' | '\'' => {
                    let rest = self.rest();
                    let end = rest[1..].find(next).map_or(rest.len(), |at| at + 2);
                    self.put(end, What::Text);
                }
                _ => {
                    let length = tag_name(self.rest());
                    let is_value = self.before() == Some('=');
                    let what = if is_value { What::Text } else { What::Name };
                    self.put(length, what);
                    if length == 0 {
                        self.skip_letter();
                    }
                }
            }
        }
        let is_empty = self.before() == Some('/');
        self.skip_letter();
        if is_end || is_empty {
            return;
        }
        let inner = ["script", "style"].into_iter().find(|name| its.eq_ignore_ascii_case(name));
        let language =
            inner.and_then(|name| languages::with(if name == "style" { "css" } else { "js" }));
        if let (Some(name), Some(language)) = (inner, language) {
            let end = end_of(name, self.rest());
            self.within(end, language);
        }
    }

    /// The next `length` bytes are in another language.
    fn within(&mut self, length: usize, language: &'static Language) {
        let whole = self.text;
        self.text = &whole[..self.at + length];
        self.code(language);
        self.text = whole;
    }
}
