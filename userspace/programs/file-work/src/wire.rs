// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Lines along a local socket with descriptors beside them: an open file
//! that docd(8) hands to a program, or a picture in memory.
//!
//! Each line that has descriptors says itself how many, so that neither
//! side goes by what the socket happened to bring: a [`Reader`] ends a
//! connection on which more or fewer came. Whatever nobody took is closed.
//!
//! A reader hears every line it has before it takes in more:
//!
//! ```ignore
//! loop {
//!     while let Some(line) = reader.line()? {
//!         let answered: Answered = serde_json::from_slice(line)?;
//!         let beside = reader.beside(answered.answer.beside())?;
//!         …
//!     }
//!     if !reader.receive(&stream)? {
//!         break;
//!     }
//! }
//! ```

use std::io;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::net::UnixStream;

use sysapi::net::{FDS_MAX, receive_with_fds, send_with_fds};

use crate::lines::LINE_MAX;

/// The most descriptors beside one line.
pub const BESIDE_MAX: usize = 64;

/// How much is taken in at once.
const PART: usize = 16 << 10;

/// Sends `line`, with its end, and `beside` with it, on a socket that waits
/// until there is room.
///
/// # Errors
///
/// What sendmsg(2) and write(2) fail with; `ErrorKind::InvalidInput` for
/// more than [`BESIDE_MAX`] descriptors.
pub fn send(to: &UnixStream, line: &[u8], beside: &[BorrowedFd<'_>]) -> io::Result<()> {
    if beside.len() > BESIDE_MAX || line.len() < beside.len().div_ceil(FDS_MAX) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    // One message carries a few of them, and each has a byte of the line.
    let (first, last) = beside.split_at(beside.len().saturating_sub(1) / FDS_MAX * FDS_MAX);
    let (start, rest) = line.split_at(first.len() / FDS_MAX);
    for (byte, group) in start.chunks(1).zip(first.chunks(FDS_MAX)) {
        send_with_fds(to, byte, group)?;
    }
    send_with_fds(to, rest, last)
}

/// What came along a socket and was not heard yet.
#[derive(Debug, Default)]
pub struct Reader {
    bytes: Vec<u8>,
    /// How many of them were heard.
    heard: usize,
    /// How many are known to hold no end of a line that was not heard.
    searched: usize,
    beside: Vec<OwnedFd>,
}

impl Reader {
    /// Takes in what `from` has, waiting for it if the socket waits, and
    /// says whether more can come. No whole line may be left to be heard:
    /// so whoever sends faster than it is heard waits.
    ///
    /// # Errors
    ///
    /// What recvmsg(2) fails with, but EINTR; `ErrorKind::InvalidData` for
    /// a line of over [`LINE_MAX`] or with more descriptors than one can
    /// have.
    pub fn receive(&mut self, from: impl AsFd) -> io::Result<bool> {
        self.bytes.drain(..self.heard);
        self.searched -= self.heard;
        self.heard = 0;
        // The first descriptors of the next line may come with the end of
        // this one.
        let most = BESIDE_MAX + FDS_MAX;
        if self.bytes.len() >= LINE_MAX || self.beside.len() >= most {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let mut part = [0; PART];
        loop {
            match receive_with_fds(from.as_fd(), &mut part, &mut self.beside, most) {
                Ok(count) => {
                    self.bytes.extend_from_slice(&part[..count]);
                    return Ok(count > 0);
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }
    }

    /// The next whole line, without its end. None until more was received.
    ///
    /// # Errors
    ///
    /// `ErrorKind::InvalidData` when descriptors came that no line had
    /// named.
    pub fn line(&mut self) -> io::Result<Option<&[u8]>> {
        let start = self.heard;
        let new = &self.bytes[self.searched..];
        if let Some(end) = new.iter().position(|&byte| byte == b'\n') {
            let end = self.searched + end;
            self.heard = end + 1;
            self.searched = self.heard;
            return Ok(Some(&self.bytes[start..end]));
        }
        self.searched = self.bytes.len();
        if start == self.bytes.len() && !self.beside.is_empty() {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(None)
    }

    /// The `count` descriptors beside the line that was heard last.
    ///
    /// # Errors
    ///
    /// `ErrorKind::InvalidData` when fewer came.
    pub fn beside(&mut self, count: usize) -> io::Result<Vec<OwnedFd>> {
        if count > self.beside.len() {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(self.beside.drain(..count).collect())
    }
}

#[cfg(test)]
mod tests {
    use std::io::{self, ErrorKind, PipeReader, Read, Write};
    use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
    use std::os::unix::net::UnixStream;
    use std::thread;

    use super::{BESIDE_MAX, PART, Reader, send};
    use crate::lines::LINE_MAX;

    /// A line that names how many descriptors it has.
    fn line(beside: usize, length: usize) -> Vec<u8> {
        let mut line = beside.to_string().into_bytes();
        line.resize(length.max(line.len()), b' ');
        line.push(b'\n');
        line
    }

    /// Pipes that each hold their number.
    fn pipes(count: usize) -> Vec<PipeReader> {
        let numbered = |number: usize| {
            let (from, mut to) = io::pipe().unwrap();
            write!(to, "{number}").unwrap();
            from
        };
        (0..count).map(numbered).collect()
    }

    fn borrowed(pipes: &[PipeReader]) -> Vec<BorrowedFd<'_>> {
        pipes.iter().map(AsFd::as_fd).collect()
    }

    fn number(pipe: OwnedFd) -> usize {
        io::read_to_string(PipeReader::from(pipe)).unwrap().parse().unwrap()
    }

    /// Hears the next line, and the pipes it names.
    fn hear(reader: &mut Reader, from: &UnixStream) -> io::Result<Option<(usize, Vec<OwnedFd>)>> {
        loop {
            if let Some(line) = reader.line()? {
                let length = line.len();
                let count = std::str::from_utf8(line).unwrap().trim().parse().unwrap();
                return Ok(Some((length, reader.beside(count)?)));
            }
            if !reader.receive(from)? {
                return Ok(None);
            }
        }
    }

    #[test]
    fn each_line_has_its_own_descriptors_in_their_order() {
        let (here, there) = UnixStream::pair().unwrap();
        let lines =
            [(0, 1), (1, 1), (BESIDE_MAX, 100), (17, LINE_MAX - 1), (0, PART), (16, PART - 1)];
        let writer = thread::spawn(move || {
            for (count, length) in lines {
                send(&there, &line(count, length), &borrowed(&pipes(count))).unwrap();
            }
        });
        let mut reader = Reader::default();
        for (count, length) in lines {
            let (heard, beside) = hear(&mut reader, &here).unwrap().unwrap();
            assert_eq!(heard, length);
            let numbers: Vec<_> = beside.into_iter().map(number).collect();
            assert_eq!(numbers, (0..count).collect::<Vec<_>>());
        }
        assert!(hear(&mut reader, &here).unwrap().is_none());
        writer.join().unwrap();
    }

    #[test]
    fn a_line_with_more_or_fewer_than_it_names_ends_the_connection() {
        for (named, sent) in [(0, 1), (1, 2), (2, 1), (1, 0)] {
            let (here, there) = UnixStream::pair().unwrap();
            send(&there, &line(named, 1), &borrowed(&pipes(sent))).unwrap();
            drop(there);
            let mut reader = Reader::default();
            let first = hear(&mut reader, &here);
            let refused = if sent > named { hear(&mut reader, &here) } else { first };
            assert_eq!(refused.unwrap_err().kind(), ErrorKind::InvalidData, "{named} {sent}");
        }
    }

    #[test]
    fn no_line_holds_more_than_one_may() {
        let (here, there) = UnixStream::pair().unwrap();
        let too_many = pipes(BESIDE_MAX + 1);
        let refused = send(&there, &line(0, 100), &borrowed(&too_many)).unwrap_err();
        assert_eq!(refused.kind(), ErrorKind::InvalidInput);
        // One who does not go by that: descriptors for a line without an end.
        let writer =
            thread::spawn(move || while send(&there, b"x", &borrowed(&too_many[..1])).is_ok() {});
        let mut reader = Reader::default();
        assert_eq!(hear(&mut reader, &here).unwrap_err().kind(), ErrorKind::InvalidData);
        drop(here);
        writer.join().unwrap();
        // And bytes for one.
        let (here, mut there) = UnixStream::pair().unwrap();
        let writer = thread::spawn(move || {
            let _ = there.write_all(&vec![b'x'; 2 * LINE_MAX]);
        });
        assert_eq!(hear(&mut reader, &here).unwrap_err().kind(), ErrorKind::InvalidData);
        drop(here);
        writer.join().unwrap();
    }

    #[test]
    fn what_nobody_took_is_closed_with_the_reader() {
        let (here, there) = UnixStream::pair().unwrap();
        let (mut from, to) = io::pipe().unwrap();
        send(&there, b"cut", &[to.as_fd()]).unwrap();
        drop((to, there));
        let mut reader = Reader::default();
        assert!(reader.receive(&here).unwrap());
        assert!(reader.line().unwrap().is_none(), "the line has no end yet");
        assert!(!reader.receive(&here).unwrap());
        drop(reader);
        assert_eq!(from.read(&mut [0]).unwrap(), 0, "its other end is closed");
    }
}
