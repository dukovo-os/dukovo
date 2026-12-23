// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Senders' words, made fit to stand among the system's.

use manifest::unseen::{has_use, shown_as_is};

/// `text` as notifyd keeps it: without spaces at either end, a tab as a
/// space, a newline kept if `newlines` (or a space), a carriage return
/// dropped and any other control character as `?`, and at most `max`
/// characters, the last three `...` if it was cut.
///
/// A character with no picture of its own is dropped where it has no use,
/// so that no sender's words hide or turn round the words beside them.
pub fn clean(text: &str, max: usize, newlines: bool) -> String {
    let text = text.trim();
    let mut kept = String::with_capacity(text.len().min(max * 4));
    let mut count = 0;
    for (at, character) in text.char_indices() {
        let after = &text[at + character.len_utf8()..];
        let shown = match character {
            '\r' => continue,
            '\n' if newlines => '\n',
            character if character.is_whitespace() => ' ',
            character if character.is_control() => '?',
            character if shown_as_is(character) || has_use(&text[..at], character, after) => {
                character
            }
            _ => continue,
        };
        if count == max {
            return cut(kept, max);
        }
        kept.push(shown);
        count += 1;
    }
    kept
}

/// `kept`, of `max` characters, with its last three as `...`.
fn cut(mut kept: String, max: usize) -> String {
    for _ in 0..3.min(max) {
        kept.pop();
    }
    kept.push_str("...");
    kept
}
