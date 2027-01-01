// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The numbers that a message is made of, least byte first.

use std::fmt;
use std::ops::Range;

/// Bytes that are no message of this protocol. Whoever sent them speaks
/// another one, or means harm: there is nothing more to hear from it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Malformed;

impl fmt::Display for Malformed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("these bytes are no message of the code service's")
    }
}

impl std::error::Error for Malformed {}

impl From<Malformed> for std::io::Error {
    fn from(why: Malformed) -> std::io::Error {
        std::io::Error::new(std::io::ErrorKind::InvalidData, why)
    }
}

/// What is left to read of a message.
pub(crate) struct Fields<'a>(pub(crate) &'a [u8]);

impl<'a> Fields<'a> {
    pub(crate) fn bytes(&mut self, count: usize) -> Result<&'a [u8], Malformed> {
        let (taken, rest) = self.0.split_at_checked(count).ok_or(Malformed)?;
        self.0 = rest;
        Ok(taken)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], Malformed> {
        let (taken, rest) = self.0.split_first_chunk().ok_or(Malformed)?;
        self.0 = rest;
        Ok(*taken)
    }

    pub(crate) fn byte(&mut self) -> Result<u8, Malformed> {
        self.array().map(|[byte]| byte)
    }

    pub(crate) fn word(&mut self) -> Result<u32, Malformed> {
        self.array().map(u32::from_le_bytes)
    }

    pub(crate) fn long(&mut self) -> Result<u64, Malformed> {
        self.array().map(u64::from_le_bytes)
    }

    /// A range of bytes of the text that does not end before it starts.
    pub(crate) fn range(&mut self) -> Result<Range<usize>, Malformed> {
        let (start, end) = (self.word()? as usize, self.word()? as usize);
        if start <= end { Ok(start..end) } else { Err(Malformed) }
    }

    /// `most` things at the most, which take `size` bytes each: as many as
    /// the message says, and it must hold that many bytes.
    pub(crate) fn count(&mut self, size: usize, most: usize) -> Result<usize, Malformed> {
        let count = self.word()? as usize;
        let fits = count <= most && count * size <= self.0.len();
        if fits { Ok(count) } else { Err(Malformed) }
    }

    /// Nothing may be left.
    pub(crate) fn end(self) -> Result<(), Malformed> {
        if self.0.is_empty() { Ok(()) } else { Err(Malformed) }
    }
}

/// An offset as it is written. A text is shorter than 4 GiB
/// ([`TEXT_MAX`](crate::TEXT_MAX)).
pub(crate) fn put_offset(out: &mut Vec<u8>, offset: usize) {
    out.extend(u32::try_from(offset).unwrap_or(u32::MAX).to_le_bytes());
}

pub(crate) fn put_range(out: &mut Vec<u8>, range: &Range<usize>) {
    put_offset(out, range.start);
    put_offset(out, range.end);
}
