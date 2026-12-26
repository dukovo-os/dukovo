// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A child of authd's own, `authd --OPTION WORD`, that reads for a request
//! what authd itself does not: a plan as its asker wrote it, or a drive as a
//! stranger made it. It runs as root with the tree alone, in the resource
//! domain of the person who asks ([`elevate::start_alone`]), and the two
//! talk in lines over a connection.

use std::io::{self, Read, Write};
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::net::UnixStream;

use accounts::User;

use crate::elevate::{self, Tree};
use crate::util;

/// The program whose children the helpers are: authd itself.
pub(super) const AUTHD: &str = "/system/commands/authd";

/// The most bytes of a line that a helper says.
const SAID_MAX: usize = 64 << 10;

/// A helper, which is killed when nobody waits for it any more.
pub(super) struct Helper {
    process: Option<i32>,
    link: UnixStream,
    said: Vec<u8>,
}

impl Helper {
    /// Starts `authd --option word` for `person`, in the resource domain in
    /// slot `domain` if there is one. Its descriptors from 0 on are `given`,
    /// and the connection comes after them.
    ///
    /// # Errors
    ///
    /// Why it cannot be started, in words.
    pub(super) fn start(
        option: &str,
        word: &str,
        given: &[BorrowedFd<'_>],
        person: &User,
        domain: Option<u32>,
    ) -> Result<Helper, String> {
        let failed = |err: io::Error| util::strip_os_error(&err);
        let (link, childs) = UnixStream::pair().map_err(failed)?;
        link.set_nonblocking(true).map_err(failed)?;
        let fds: Vec<BorrowedFd<'_>> = given.iter().copied().chain([childs.as_fd()]).collect();
        let option = format!("--{option}");
        let args = [b"authd".as_slice(), option.as_bytes(), word.as_bytes()];
        let process = elevate::start_alone(AUTHD, &args, &fds, Tree::Of(person), domain)?;
        Ok(Helper { process: i32::try_from(process).ok(), link, said: Vec::new() })
    }

    /// The connection, to wait until it says something.
    pub(super) fn link(&self) -> BorrowedFd<'_> {
        self.link.as_fd()
    }

    /// Reads what it says: its line, without the end, once that came whole.
    ///
    /// # Errors
    ///
    /// Why it says nothing more, in words.
    pub(super) fn hear(&mut self) -> Result<Option<String>, String> {
        let mut buffer = [0u8; 4096];
        loop {
            if let Some(end) = self.said.iter().position(|&byte| byte == b'\n') {
                let line: Vec<u8> = self.said.drain(..=end).collect();
                let line = String::from_utf8(line).map_err(|err| err.to_string())?;
                return Ok(Some(line.trim_end_matches('\n').to_owned()));
            }
            if self.said.len() > SAID_MAX {
                return Err("authd's helper says too much".into());
            }
            match self.link.read(&mut buffer) {
                Ok(0) => return Err("authd's helper ended".into()),
                Ok(n) => self.said.extend_from_slice(&buffer[..n]),
                Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => return Ok(None),
                Err(err) => return Err(util::strip_os_error(&err)),
            }
        }
    }

    /// Tells it `line`, which ends with its newline and is short enough to
    /// go whole.
    ///
    /// # Errors
    ///
    /// Why it does not hear it, in words.
    pub(super) fn tell(&mut self, line: &[u8]) -> Result<(), String> {
        let told = self.link.write_all(line);
        told.map_err(|err| format!("authd's helper ended: {}", util::strip_os_error(&err)))
    }

    /// Lets go of it: it runs on by itself. The number of its process.
    pub(super) fn let_go(mut self) -> Option<i32> {
        self.process.take()
    }

    /// One that is played by the other end of the connection, for tests.
    #[cfg(test)]
    pub(super) fn played() -> (Helper, UnixStream) {
        let (link, theirs) = UnixStream::pair().unwrap();
        link.set_nonblocking(true).unwrap();
        (Helper { process: None, link, said: Vec::new() }, theirs)
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        if let Some(process) = self.process {
            // It may have ended by itself. No other process gets its number.
            let _ = sysapi::process::kill(process, libc::SIGKILL);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_heard_once_it_is_whole() {
        let (mut helper, mut theirs) = Helper::played();
        assert_eq!(helper.hear(), Ok(None));
        theirs.write_all(b"one\ntw").unwrap();
        assert_eq!(helper.hear(), Ok(Some("one".into())));
        assert_eq!(helper.hear(), Ok(None));
        theirs.write_all(b"o\n").unwrap();
        assert_eq!(helper.hear(), Ok(Some("two".into())));
        helper.tell(b"yes\n").unwrap();
        let mut heard = [0; 4];
        theirs.read_exact(&mut heard).unwrap();
        assert_eq!(&heard, b"yes\n");
        theirs.write_all(&[0xff, b'\n']).unwrap();
        assert!(helper.hear().is_err());
        drop(theirs);
        assert!(helper.hear().is_err());
    }

    #[test]
    fn one_that_never_ends_its_line_is_given_up() {
        let (mut helper, mut theirs) = Helper::played();
        let writes = std::thread::spawn(move || {
            // It is no longer read at some point.
            let _ = theirs.write_all(&vec![b'a'; SAID_MAX * 4]);
        });
        let why = loop {
            match helper.hear() {
                Ok(None) => std::thread::yield_now(),
                Ok(Some(line)) => panic!("{line}"),
                Err(why) => break why,
            }
        };
        assert!(why.contains("too much"), "{why}");
        drop(helper);
        writes.join().unwrap();
    }
}
