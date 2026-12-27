// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Messages along the socket of an app and its parser: each is its length,
//! in four bytes, and then as many bytes. The memory file with a text comes
//! beside the message that names it.

use std::collections::VecDeque;
use std::io;
use std::os::fd::OwnedFd;

use crate::Malformed;

/// The most bytes of one message: an edit that puts a megabyte of text in
/// ten thousand places, and the most spans that are told at once, both fit.
/// An app sends a text again whose edit is longer.
pub const FRAME_MAX: usize = 4 << 20;

/// The most memory files that came and were not taken yet.
pub const FILES_MAX: usize = 8;

/// How much is taken in at once.
const PART: usize = 64 << 10;

/// Writes a message at the end of `out`, by what `write` puts there.
pub fn put(out: &mut Vec<u8>, write: impl FnOnce(&mut Vec<u8>)) {
    let start = out.len();
    out.extend([0; 4]);
    write(out);
    // No message is near 4 GiB.
    let length = (out.len() - start - 4) as u32;
    out[start..start + 4].copy_from_slice(&length.to_le_bytes());
}

/// What came along the socket and was not heard yet.
#[derive(Debug, Default)]
pub struct Reader {
    bytes: Vec<u8>,
    /// How many of them were heard.
    heard: usize,
    files: VecDeque<OwnedFd>,
}

impl Reader {
    /// Takes in once what `receive` puts in the buffer it is given, with the
    /// descriptors that come with it, and says whether more can come: not
    /// after it gave 0 bytes. EINTR is no end.
    ///
    /// # Errors
    ///
    /// What `receive` fails with; `ErrorKind::InvalidData` for more files
    /// than are named.
    pub fn receive(
        &mut self,
        receive: impl FnOnce(&mut [u8], &mut Vec<OwnedFd>) -> io::Result<usize>,
    ) -> io::Result<bool> {
        self.bytes.drain(..std::mem::take(&mut self.heard));
        let had = self.bytes.len();
        self.bytes.resize(had + PART, 0);
        let mut files = Vec::new();
        let received = receive(&mut self.bytes[had..], &mut files);
        self.bytes.truncate(had + *received.as_ref().unwrap_or(&0));
        self.files.extend(files);
        if self.files.len() > FILES_MAX {
            return Err(Malformed.into());
        }
        match received {
            Err(why) if why.kind() == io::ErrorKind::Interrupted => Ok(true),
            received => Ok(received? > 0),
        }
    }

    /// The next whole message; none until more was received.
    ///
    /// # Errors
    ///
    /// [`Malformed`] for one longer than [`FRAME_MAX`].
    pub fn message(&mut self) -> Result<Option<&[u8]>, Malformed> {
        let Some((length, rest)) = self.bytes[self.heard..].split_first_chunk() else {
            return Ok(None);
        };
        let length = u32::from_le_bytes(*length) as usize;
        if length > FRAME_MAX {
            return Err(Malformed);
        }
        if rest.len() < length {
            return Ok(None);
        }
        let start = self.heard + 4;
        self.heard = start + length;
        Ok(Some(&self.bytes[start..self.heard]))
    }

    /// The file beside the message that was heard last, which named one.
    ///
    /// # Errors
    ///
    /// [`Malformed`] when none came.
    pub fn file(&mut self) -> Result<OwnedFd, Malformed> {
        self.files.pop_front().ok_or(Malformed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Takes in `bytes` in parts of `size`.
    fn heard(bytes: &[u8], size: usize) -> Result<Vec<Vec<u8>>, Malformed> {
        let mut reader = Reader::default();
        let mut messages = Vec::new();
        for part in bytes.chunks(size) {
            let more = reader.receive(|buffer, _| {
                buffer[..part.len()].copy_from_slice(part);
                Ok(part.len())
            });
            assert!(more.unwrap());
            while let Some(message) = reader.message()? {
                messages.push(message.to_vec());
            }
        }
        assert!(!reader.receive(|_, _| Ok(0)).unwrap());
        Ok(messages)
    }

    #[test]
    fn messages_come_whole_however_the_socket_cuts_them() {
        let messages = [vec![], vec![7; 5], vec![1], vec![9; 3000]];
        let mut bytes = Vec::new();
        for message in &messages {
            put(&mut bytes, |out| out.extend(message));
        }
        for size in [1, 3, 4, 5, 1000, bytes.len()] {
            assert_eq!(heard(&bytes, size).unwrap(), messages, "{size}");
        }
        bytes.extend(u32::MAX.to_le_bytes());
        assert_eq!(heard(&bytes, 9), Err(Malformed));
    }

    #[test]
    fn a_signal_is_no_end_and_an_error_loses_nothing() {
        let mut reader = Reader::default();
        assert!(reader.receive(|_, _| Err(io::ErrorKind::Interrupted.into())).unwrap());
        assert!(reader.receive(|_, _| Err(io::ErrorKind::WouldBlock.into())).is_err());
        assert_eq!(reader.message(), Ok(None));
    }

    #[test]
    fn files_are_taken_in_their_order_and_not_kept_without_end() {
        let mut reader = Reader::default();
        assert_eq!(reader.file().err(), Some(Malformed));
        let mut receive = |count: usize| {
            reader.receive(|buffer, files| {
                buffer[0] = 0;
                files.extend((0..count).map(|_| io::pipe().unwrap().0.into()));
                Ok(1)
            })
        };
        assert!(receive(FILES_MAX).unwrap());
        assert!(receive(1).is_err());
    }
}
