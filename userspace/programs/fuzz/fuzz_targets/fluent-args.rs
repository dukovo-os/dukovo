// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! DukUI's formatting of a translated message: a Fluent file and the
//! arguments a message is formatted with, read through `dukui::i18n` as
//! an app's bundle is. A file either gives a message's words or leaves
//! the message ID in their place; it never panics, whatever the file and
//! the arguments, and the same text formats to the same words twice.
//!
//! The input is segments divided by the byte 0x1e. The first is the
//! Fluent file of a language, which defines the message `m` and may give
//! it the attribute `a`. Each later segment is an argument of `m`: the
//! name, a `=`, a kind byte and the value. The kind `i` reads the value
//! as a whole number and `f` as a number with a fraction, each one that
//! does not read as 0, and any other kind is text. A segment with no `=`
//! has no name of its own and takes one that the placeables of the seeds
//! use.

#![forbid(unsafe_code)]
#![no_main]

use dukui::i18n::{Catalog, Translations};
use dukui::{Arg, Text};
use libfuzzer_sys::fuzz_target;

/// The names an argument has when its segment gives none.
const NAMES: [&str; 4] = ["n", "name", "count", "user"];

/// How many arguments a text takes, so that one input stays small work.
const ARGS_MOST: usize = 16;

/// What divides the segments of an input.
const DIVIDER: u8 = 0x1e;

/// The number the bytes `digits` write, or 0 if they write none.
fn read<T: std::str::FromStr + Default>(digits: &[u8]) -> T {
    std::str::from_utf8(digits).ok().and_then(|text| text.parse().ok()).unwrap_or_default()
}

/// The argument the segment `segment` says, the `at`th of its message.
fn argument(segment: &[u8], at: usize) -> (String, Arg) {
    let (name, value) = match segment.iter().position(|&byte| byte == b'=') {
        Some(equals) => {
            (String::from_utf8_lossy(&segment[..equals]).into_owned(), &segment[equals + 1..])
        }
        None => (NAMES[at % NAMES.len()].to_owned(), segment),
    };
    let arg = match value.split_first() {
        Some((b'i', rest)) => Arg::Integer(read(rest)),
        Some((b'f', rest)) => Arg::Number(read(rest)),
        Some((_, rest)) => Arg::Text(Text::data(&String::from_utf8_lossy(rest))),
        None => Arg::Text(Text::data("")),
    };
    (name, arg)
}

fuzz_target!(|data: &[u8]| {
    let mut segments = data.split(|&byte| byte == DIVIDER);
    let file = String::from_utf8_lossy(segments.next().unwrap_or_default()).into_owned();
    let mut catalog = Catalog::new();
    catalog.add("xx", file);
    let mut text = Text::message("m");
    for (at, segment) in segments.take(ARGS_MOST).enumerate() {
        let (name, arg) = argument(segment, at);
        text = text.arg(name, arg);
    }
    // The language the file is in first, English after it.
    let translations = Translations::new(&["xx", "en-US"], &catalog);
    let said = translations.format(&text);
    assert_eq!(translations.format(&text), said);
    let attribute = translations.attribute(&text, "a");
    assert_eq!(translations.attribute(&text, "a"), attribute);
    // With no file for the language, the message ID stands for it.
    assert_eq!(Translations::english().format(&text), "m");
});
