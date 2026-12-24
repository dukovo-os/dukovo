// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Lines, and the pictures that follow some of them, out of what comes over
//! a socket in pieces.

use std::io;

use crate::LINE_MAX;

/// What came whole.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Item {
    /// A line, without its newline.
    Line(Vec<u8>),
    /// The bytes [`Lines::expect`] said would come.
    Picture(Vec<u8>),
}

/// What came of a stream and was not taken yet.
#[derive(Debug, Default)]
pub struct Lines {
    came: Vec<u8>,
    /// How much of `came` is known to hold no newline.
    searched: usize,
    /// The bytes of the picture that comes next.
    expected: Option<usize>,
}

impl Lines {
    /// Takes in `bytes`, the next of the stream.
    pub fn push(&mut self, bytes: &[u8]) {
        self.came.extend_from_slice(bytes);
    }

    /// Has the next `bytes` bytes be a picture, as the line just taken said.
    pub fn expect(&mut self, bytes: u32) {
        // A `usize` holds every `u32` on the systems Dukovo runs on.
        self.expected = Some(usize::try_from(bytes).unwrap_or(usize::MAX));
    }

    /// Whether the rest of a picture is still to come.
    pub fn awaits_a_picture(&self) -> bool {
        self.expected.is_some_and(|bytes| self.came.len() < bytes)
    }

    /// The next whole line or picture, if it came.
    ///
    /// # Errors
    ///
    /// When a line is longer than [`LINE_MAX`]: nothing after it can be
    /// told apart.
    pub fn take_next(&mut self) -> io::Result<Option<Item>> {
        if let Some(bytes) = self.expected {
            if self.came.len() < bytes {
                return Ok(None);
            }
            self.expected = None;
            return Ok(Some(Item::Picture(self.take(bytes))));
        }
        let found = self.came[self.searched..].iter().position(|&byte| byte == b'\n');
        let end = found.map(|at| self.searched + at);
        if end.unwrap_or(self.came.len()) > LINE_MAX {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "a line is too long"));
        }
        let Some(end) = end else {
            self.searched = self.came.len();
            return Ok(None);
        };
        let mut line = self.take(end + 1);
        line.pop();
        Ok(Some(Item::Line(line)))
    }

    /// Takes the first `bytes` bytes.
    fn take(&mut self, bytes: usize) -> Vec<u8> {
        self.searched = 0;
        let rest = self.came.split_off(bytes);
        std::mem::replace(&mut self.came, rest)
    }
}
