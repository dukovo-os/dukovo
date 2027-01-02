// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The JSON of what is asked and answered, written and read with no crate, as
//! this one has none for it: what is read is one object with no list and no
//! object in it.

use std::fmt::Write as _;

/// Writes `items` as a list, each by `each`.
pub(super) fn list<T>(
    line: &mut String,
    items: impl IntoIterator<Item = T>,
    each: impl Fn(&mut String, T),
) {
    line.push('[');
    for (index, item) in items.into_iter().enumerate() {
        if index > 0 {
            line.push(',');
        }
        each(line, item);
    }
    line.push(']');
}

/// Writes `text` as a string of JSON.
pub(super) fn quote(line: &mut String, text: &str) {
    line.push('"');
    for character in text.chars() {
        match character {
            '"' => line.push_str("\\\""),
            '\\' => line.push_str("\\\\"),
            '\n' => line.push_str("\\n"),
            control if control < ' ' => {
                let _ = write!(line, "\\u{:04x}", u32::from(control));
            }
            plain => line.push(plain),
        }
    }
    line.push('"');
}

/// A value in an answer.
pub(super) enum Value {
    Text(String),
    Number(i32),
    Truth(bool),
}

/// The members of the object in `line`, whose values are texts, whole numbers
/// and truths; none for anything else.
pub(super) fn members(line: &str) -> Option<Vec<(String, Value)>> {
    let mut left = line.trim().strip_prefix('{')?.trim_start();
    let mut found = Vec::new();
    while !left.starts_with('}') {
        if !found.is_empty() {
            left = left.strip_prefix(',')?.trim_start();
        }
        let (name, after) = text(left)?;
        left = after.trim_start().strip_prefix(':')?.trim_start();
        let (value, after) = value(left)?;
        found.push((name, value));
        left = after.trim_start();
    }
    (left == "}").then_some(found)
}

/// The value that `left` starts with, and what follows it.
fn value(left: &str) -> Option<(Value, &str)> {
    if left.starts_with('"') {
        return text(left).map(|(text, after)| (Value::Text(text), after));
    }
    let end = left.find([',', '}', ' '])?;
    let (word, after) = left.split_at(end);
    let value = match word {
        "true" => Value::Truth(true),
        "false" => Value::Truth(false),
        number => Value::Number(number.parse().ok()?),
    };
    Some((value, after))
}

/// The string that `left` starts with, and what follows it.
fn text(left: &str) -> Option<(String, &str)> {
    let mut text = String::new();
    let mut characters = left.strip_prefix('"')?.chars();
    loop {
        match characters.next()? {
            '"' => return Some((text, characters.as_str())),
            '\\' => text.push(match characters.next()? {
                'n' => '\n',
                'r' => '\r',
                't' => '\t',
                'b' => '\u{8}',
                'f' => '\u{c}',
                'u' => {
                    let digits = characters.as_str().get(..4)?;
                    characters = characters.as_str()[4..].chars();
                    // Half of a pair is no character of its own.
                    char::from_u32(u32::from_str_radix(digits, 16).ok()?)?
                }
                plain @ ('"' | '\\' | '/') => plain,
                _ => return None,
            }),
            plain => text.push(plain),
        }
    }
}
