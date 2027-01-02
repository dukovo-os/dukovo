// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How a text stands inside another one: as JSON, as a string of JSON with its
//! backslashes, and in base64, each as strangers write it.

use base64::Engine;
use base64::alphabet;
use base64::engine::general_purpose::STANDARD;
use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};
use serde_json::Value;

/// The fewest letters that are looked at as base64.
const PACKED: usize = 16;

/// Base64 as strangers write it.
const LENIENT: GeneralPurpose = GeneralPurpose::new(
    &alphabet::STANDARD,
    GeneralPurposeConfig::new()
        .with_decode_allow_trailing_bits(true)
        .with_decode_padding_mode(DecodePaddingMode::Indifferent),
);

/// The JSON that `text` is: one value, or one in each line. None if it is
/// none, or a number or a word, which is as good as text.
pub(super) fn values_in(text: &str) -> Option<Vec<Value>> {
    if !text.trim_start().starts_with(['{', '[']) {
        return None;
    }
    let lines = || text.lines().filter(|line| !line.trim().is_empty());
    serde_json::from_str(text)
        .map(|value| vec![value])
        .or_else(|_| lines().map(serde_json::from_str).collect())
        .ok()
}

/// What `word` is in base64, which may begin at each of four places.
pub(super) fn unpacked(word: &str) -> impl Iterator<Item = Vec<u8>> {
    let letter = |letter| match letter {
        '-' => '+',
        '_' => '/',
        other => other,
    };
    let word: String = word.chars().map(letter).filter(|_| word.len() >= PACKED).collect();
    (0..4).filter_map(move |start| {
        let part = word.get(start..)?;
        // One letter more is less than a byte.
        let part = &part[..part.len() - usize::from(part.len() % 4 == 1)];
        LENIENT.decode(part).ok().filter(|bytes| !bytes.is_empty())
    })
}

/// `text` without the backslashes of JSON's strings.
pub(super) fn unescaped(text: &str) -> String {
    let mut inner = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, behind)) = rest.split_once('\\') {
        inner.push_str(before);
        let number = behind.strip_prefix('u').and_then(|number| number.get(..4));
        match number.and_then(|number| u32::from_str_radix(number, 16).ok()) {
            Some(number) => {
                inner.push(char::from_u32(number).unwrap_or('\u{fffd}'));
                rest = &behind[5..];
            }
            None => {
                // What stands behind it, also another one, is as it is.
                let end = behind.chars().next().map_or(0, char::len_utf8);
                inner.push_str(&behind[..end]);
                rest = &behind[end..];
            }
        }
    }
    inner + rest
}

/// The text that `text` as a whole is in base64, in lines or not.
pub(super) fn packed_text(text: &str) -> Option<String> {
    let packed: String = text.split_ascii_whitespace().collect();
    let bytes = STANDARD.decode(&packed).ok().filter(|_| packed.len() >= PACKED)?;
    String::from_utf8(bytes).ok().filter(|text| is_readable(text))
}

pub(super) fn is_readable(text: &str) -> bool {
    let is_shown =
        |c: char| c != '\u{fffd}' && (!c.is_control() || matches!(c, '\n' | '\r' | '\t'));
    !text.is_empty() && text.chars().all(is_shown)
}
