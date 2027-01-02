// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The messages between Terminal and the shell in it.
//!
//! The shell says when its prompt waits and when a command runs, never which
//! one or how it ended: whoever is told of it learns when something was done
//! in the terminal, and not what.

use alloc::string::String;
use alloc::vec::Vec;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::{LINE_MOST, NAME_MOST};

/// The most bytes of a message: of a line and a name in which each byte is
/// escaped by a second one, and of the words around them. No message holds a
/// control character, whose escape is longer.
pub const MESSAGE_MOST: usize = 2 * (LINE_MOST + NAME_MOST) + 96;

/// What Terminal says to the shell.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub enum ToShell {
    /// Put this at the prompt, if the prompt waits and nothing was typed.
    Lay {
        /// The number that the answer names.
        number: u32,
        /// The prompt that it is for, as [`ToTerminal::Waits`] named it. At a
        /// later one, something ran since it was asked for.
        prompt: u32,
        /// The line.
        text: String,
        /// The name of who puts it there.
        from: String,
    },
}

/// What the shell says to Terminal.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub enum ToTerminal {
    /// The prompt waits for a line: the first one, or the command before it
    /// has ended.
    Waits {
        /// The prompt's number, another one each time.
        prompt: u32,
    },
    /// A line was read and runs.
    Runs,
    /// The line of this number stands at the prompt, and Enter runs it.
    Laid {
        /// The line's number.
        number: u32,
    },
    /// The line of this number does not stand at the prompt.
    Refused {
        /// The line's number.
        number: u32,
        /// Why it does not.
        why: Why,
    },
}

/// Why the shell did not put a line at its prompt.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Why {
    /// Something runs, something was typed, or another line is there.
    Busy,
    /// The line itself is refused, or does not fit into the window.
    Line,
}

/// `message` as it is sent: its JSON and the end of the line.
#[must_use]
pub fn encode(message: &impl Serialize) -> Vec<u8> {
    // Numbers, text and names of variants are all JSON can hold.
    let mut bytes = serde_json::to_vec(message).unwrap_or_default();
    bytes.push(b'\n');
    bytes
}

/// What came is no message: the connection is of no more use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Broken;

/// Takes messages out of what a connection gives, in whatever pieces.
#[derive(Debug, Default)]
pub struct Reader {
    /// What came and was not taken yet.
    bytes: Vec<u8>,
}

impl Reader {
    /// Takes in what was read.
    pub fn push(&mut self, bytes: &[u8]) {
        self.bytes.extend_from_slice(bytes);
    }

    /// Takes the next whole message, if one came.
    ///
    /// # Errors
    ///
    /// When what came is no message, or longer than one can be.
    pub fn take<T: DeserializeOwned>(&mut self) -> Result<Option<T>, Broken> {
        let end = self.bytes.iter().position(|&byte| byte == b'\n');
        if end.unwrap_or(self.bytes.len()) > MESSAGE_MOST {
            return Err(Broken);
        }
        let Some(end) = end else { return Ok(None) };
        let message = serde_json::from_slice(&self.bytes[..end]).map_err(|_| Broken)?;
        self.bytes.drain(..=end);
        Ok(Some(message))
    }
}
