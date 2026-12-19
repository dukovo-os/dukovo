// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A command's shortcut as an app writes it (`Ctrl+Shift+Z`, `Ctrl++`,
//! `Ctrl+K Ctrl+C`), read by `parse` and `parse_sequence` of DukUI's
//! `interface/shortcut.rs`, which the derive reads when an app is compiled
//! and the window host reads when a key is pressed. Any text is either
//! read or refused with a message; it never panics. A sequence has one
//! chord or two, a text with no whitespace reads as the one chord it is,
//! and each chord read, written out again as the modifiers and the key
//! it holds, reads as itself.

#![forbid(unsafe_code)]
#![no_main]

use libfuzzer_sys::fuzz_target;

#[path = "../../dukui/interface/shortcut.rs"]
#[allow(dead_code, reason = "the target reads shortcuts, and the file also holds their tests")]
mod shortcut;

use shortcut::{Key, Named, Shortcut, parse_sequence};

/// `chord` as the modifiers and the key it holds, in the words of a
/// shortcut. The `+` key with no modifier is `++`, since a lone `+` has
/// no key beside it.
fn written(chord: &Shortcut) -> String {
    let held = chord.modifiers;
    let mut words = String::new();
    for (on, name) in
        [(held.control, "Ctrl"), (held.alt, "Alt"), (held.shift, "Shift"), (held.logo, "Super")]
    {
        if on {
            words.push_str(name);
            words.push('+');
        }
    }
    match chord.key {
        Key::Named(Named::F(number)) => words.push_str(&format!("F{number}")),
        Key::Named(named) => words.push_str(&format!("{named:?}")),
        Key::Character('+') if words.is_empty() => words.push_str("++"),
        Key::Character(character) => words.push(character),
    }
    words
}

fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);
    let single = Shortcut::parse(&text);
    let sequence = parse_sequence(&text);
    match &sequence {
        Ok(chords) => {
            assert!((1..=2).contains(&chords.len()), "{} chords", chords.len());
            for chord in chords {
                assert_eq!(Shortcut::parse(&written(chord)).as_ref(), Ok(chord));
            }
        }
        Err(why) => assert!(!why.is_empty()),
    }
    if let Err(why) = &single {
        assert!(!why.is_empty());
    }
    if !text.is_empty() && !text.chars().any(char::is_whitespace) {
        assert_eq!(sequence, single.map(|chord| vec![chord]));
    }
});
