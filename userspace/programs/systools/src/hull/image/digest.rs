// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! SHA-256 digests as the image specification writes them
//! (`sha256:` and 64 lowercase hex digits), and a reader that hashes what
//! passes through it.

use std::fmt::Write as _;
use std::io::{self, Read};

use ring::digest::{Context, SHA256};

/// The prefix of every digest hull accepts: sha256 is the one algorithm
/// every image has, and the only one hull reads.
pub(crate) const PREFIX: &str = "sha256:";

/// The hex digits of the digest `text`, if it is a well-formed sha256 one.
/// The digits name a file in `blobs/sha256`, so nothing else may pass.
pub(crate) fn hex_of(text: &str) -> Option<&str> {
    let hex = text.strip_prefix(PREFIX)?;
    let well_formed =
        hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    well_formed.then_some(hex)
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::with_capacity(bytes.len() * 2), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}

/// The digest of `bytes`, as `sha256:HEX`.
pub(crate) fn of(bytes: &[u8]) -> String {
    format!("{PREFIX}{}", hex(ring::digest::digest(&SHA256, bytes).as_ref()))
}

/// A reader that hashes the bytes it hands on and counts them.
pub(crate) struct Hashing<R> {
    input: R,
    context: Context,
    count: u64,
}

impl<R: Read> Hashing<R> {
    pub(crate) fn new(input: R) -> Hashing<R> {
        Hashing { input, context: Context::new(&SHA256), count: 0 }
    }

    /// Reads to the end, then gives the digest of everything read and the
    /// number of bytes.
    pub(crate) fn finish(mut self) -> io::Result<(String, u64)> {
        io::copy(&mut self, &mut io::sink())?;
        let digest = format!("{PREFIX}{}", hex(self.context.finish().as_ref()));
        Ok((digest, self.count))
    }
}

impl<R: Read> Read for Hashing<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let count = self.input.read(buf)?;
        self.context.update(&buf[..count]);
        self.count += count as u64;
        Ok(count)
    }
}
