// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How an app's name and a client's words for it are compared: case and
//! accents do not count, nor the spaces around and between words.

use icu_normalizer::DecomposingNormalizer;

/// The most characters of a client's words that are looked for: no app's
/// name is longer.
const WORDS_MOST: usize = 200;

/// Whether `c` is an accent or another mark that stands on a letter.
fn is_mark(c: char) -> bool {
    matches!(c, '\u{300}'..='\u{36f}' | '\u{1ab0}'..='\u{1aff}' | '\u{1dc0}'..='\u{1dff}'
        | '\u{20d0}'..='\u{20ff}' | '\u{fe20}'..='\u{fe2f}')
}

/// `words` in the form two names of an app are compared in, and a kept no
/// is kept by.
#[must_use]
pub fn folded(words: &str) -> String {
    let parted = DecomposingNormalizer::new_nfd().normalize(words);
    let plain: String = parted.chars().filter(|&c| !is_mark(c)).collect();
    plain.to_lowercase().split_whitespace().collect::<Vec<_>>().join(" ")
}

/// What `words` are looked for as, none when no name could be them.
pub(super) fn wanted(words: &str) -> Option<String> {
    if words.chars().nth(WORDS_MOST).is_some() {
        return None;
    }
    Some(folded(words)).filter(|wanted| !wanted.is_empty())
}
