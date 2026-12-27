// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The bytes a terminal in raw mode sends, as keys. The game reads them
//! itself, so that the end of the input, which is a terminal that closed, is
//! seen at once.

use super::app::Key;
use crate::rules::Direction;

const ESCAPE: u8 = 0x1b;
/// Ctrl+C and Ctrl+Z, which raw mode hands over as bytes.
const INTERRUPT: u8 = 0x03;
const SUSPEND: u8 = 0x1a;

/// What the person did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Input {
    Key(Key),
    Quit,
    Suspend,
}

/// Takes the keys that `bytes` hold whole off their front. With `rest_due`,
/// a sequence that is only begun stays for the bytes to come; else what
/// stands there is all there is, and a lone escape is the Escape key.
pub(super) fn keys(bytes: &mut Vec<u8>, rest_due: bool) -> Vec<Input> {
    let mut keys = Vec::new();
    let mut at = 0;
    while let Some(&byte) = bytes.get(at) {
        let (input, length) = match byte {
            ESCAPE => match sequence(&bytes[at..]) {
                Some(read) => read,
                None if rest_due => break,
                None => (Some(Input::Key(Key::Escape)), bytes.len() - at),
            },
            INTERRUPT => (Some(Input::Quit), 1),
            SUSPEND => (Some(Input::Suspend), 1),
            b'\r' | b'\n' => (Some(Input::Key(Key::Enter)), 1),
            b' '..=b'~' => (Some(Input::Key(Key::Letter(char::from(byte)))), 1),
            // No key of the game is another byte.
            _ => (None, 1),
        };
        keys.extend(input);
        at += length;
    }
    bytes.drain(..at);
    keys
}

/// The key of the sequence that begins `bytes` with an escape, and its
/// length, or none while it is not whole. Arrows come as `ESC [ A` or
/// `ESC O A`, the number pad's Enter as `ESC O M`.
fn sequence(bytes: &[u8]) -> Option<(Option<Input>, usize)> {
    match bytes.get(1)? {
        b'[' | b'O' => {
            let end = 2 + bytes.get(2..)?.iter().position(|byte| (b'@'..=b'~').contains(byte))?;
            let key = match bytes[end] {
                b'A' => Some(Key::Arrow(Direction::Up)),
                b'B' => Some(Key::Arrow(Direction::Down)),
                b'C' => Some(Key::Arrow(Direction::Right)),
                b'D' => Some(Key::Arrow(Direction::Left)),
                b'M' => Some(Key::Enter),
                _ => None,
            };
            Some((key.map(Input::Key), end + 1))
        }
        // Escape and then a key of its own.
        _ => Some((Some(Input::Key(Key::Escape)), 1)),
    }
}
