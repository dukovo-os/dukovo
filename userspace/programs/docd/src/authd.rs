// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What docd asks of authd(8), which started it: the sockets to serve, a
//! connection to bundled(8), and work as root ([`file_work::allow`]). Each
//! request is a connection of its own.

use std::fs::File;
use std::io::{self, BufReader, Read};
use std::net::Shutdown;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

use accounts::request::{Answer, Request};
use file_work::allow::{Asked, Refused, Socket, Told};
use file_work::lines;
use file_work::write::{Write, Wrote};
use sysapi::net;
use sysapi::poll::wait_readable;

use crate::jobs::Order;
use crate::records::write_order;

/// The longest line of authd's.
const LINE_MAX: usize = 64 << 10;

/// The most descriptors that come with one answer.
const GIVEN_MAX: usize = Socket::ALL.len();

/// How often it is looked whether the program that asked still waits.
const HEARD_EVERY: Duration = Duration::from_millis(500);

/// Where authd answers.
#[derive(Clone, Debug)]
pub struct Authd {
    socket: PathBuf,
}

/// A connection to authd, with what was read of it.
#[derive(Debug)]
pub struct Line {
    stream: UnixStream,
    read: Vec<u8>,
    /// The descriptors that came.
    given: Vec<OwnedFd>,
}

/// A job that runs as root, by what is read from it and written to it.
#[derive(Debug)]
pub struct AsRoot {
    /// Where its reports come from.
    pub reports: File,
    /// Where its words go.
    pub words: File,
}

impl Authd {
    /// The one that answers at `socket`.
    #[must_use]
    pub fn at(socket: &Path) -> Authd {
        Authd { socket: socket.to_owned() }
    }

    /// Connects, without a wait.
    ///
    /// # Errors
    ///
    /// When authd does not answer.
    pub fn connect(&self) -> io::Result<Line> {
        let stream = net::connect_now(&self.socket)?;
        stream.set_nonblocking(false)?;
        Ok(Line { stream, read: Vec::new(), given: Vec::new() })
    }
}

impl Line {
    /// The connection, for another thread to end it.
    ///
    /// # Errors
    ///
    /// When there are no more descriptors.
    pub fn to_end(&self) -> io::Result<UnixStream> {
        self.stream.try_clone()
    }

    fn ask(&self, asked: &Asked, given: &[BorrowedFd<'_>]) -> io::Result<()> {
        let asked = serde_json::to_string(asked).map_err(io::Error::from)?;
        let request = Request::Files { asked, password: None };
        net::send_with_fds(&self.stream, &request.encode(), given)?;
        self.stream.shutdown(Shutdown::Write)
    }

    /// The next line; none at the end.
    fn next(&mut self) -> io::Result<Option<String>> {
        loop {
            if let Some(end) = self.read.iter().position(|byte| *byte == b'\n') {
                let line: Vec<u8> = self.read.drain(..=end).collect();
                return Ok(Some(String::from_utf8_lossy(&line[..end]).into_owned()));
            }
            if self.read.len() > LINE_MAX {
                return Err(io::Error::new(io::ErrorKind::InvalidData, "a line without an end"));
            }
            let mut bytes = [0; 4096];
            match net::receive_with_fds(&self.stream, &mut bytes, &mut self.given, GIVEN_MAX) {
                Ok(0) => return Ok(None),
                Ok(read) => self.read.extend_from_slice(&bytes[..read]),
                Err(why) if why.kind() == io::ErrorKind::Interrupted => {}
                Err(why) => return Err(why),
            }
        }
    }

    fn answer(&mut self) -> io::Result<Result<(), Refused>> {
        let line = self.next()?.ok_or(io::ErrorKind::UnexpectedEof)?;
        Ok(match Answer::decode(&line) {
            Answer::Done(_) => Ok(()),
            Answer::Refused(why) => Err(Refused::read(&why)),
        })
    }

    /// Asks for the sockets to serve, which come with which each is.
    ///
    /// # Errors
    ///
    /// Why there are none.
    pub fn serve(&mut self) -> io::Result<Vec<(Socket, UnixListener)>> {
        self.ask(&Asked::Serve, &[])?;
        self.done()?;
        let given = std::mem::take(&mut self.given);
        if given.len() != Socket::ALL.len() {
            return Err(io::Error::other(format!("authd gave {} sockets", given.len())));
        }
        Ok(Socket::ALL.into_iter().zip(given.into_iter().map(UnixListener::from)).collect())
    }

    /// Asks for a connection to bundled that speaks for the person.
    ///
    /// # Errors
    ///
    /// Why there is none.
    pub fn bundled(mut self) -> io::Result<UnixStream> {
        self.ask(&Asked::Bundled, &[])?;
        self.done()?;
        let given = self.given.pop().ok_or_else(|| io::Error::other("authd gave no connection"))?;
        Ok(UnixStream::from(given))
    }

    /// Waits for an `ok`.
    fn done(&mut self) -> io::Result<()> {
        self.answer()?.map_err(|why| io::Error::other(format!("authd: {}", why.write())))
    }

    /// What authd tells the docd that serves; none once it is gone. A line
    /// that this docd has no words for is passed over.
    pub fn told(&mut self) -> Option<Told> {
        loop {
            let line = self.next().ok().flatten()?;
            if let Ok(told) = serde_json::from_str(&line) {
                return Some(told);
            }
        }
    }

    /// Says something that authd only takes note of.
    ///
    /// # Errors
    ///
    /// When it did not.
    pub fn say(mut self, asked: &Asked) -> io::Result<()> {
        self.ask(asked, &[])?;
        self.done()
    }

    /// Has `order` done as root, once an administrator allows it to the
    /// person at the screen of the process `program`.
    ///
    /// # Errors
    ///
    /// Why it is not.
    pub fn allow(mut self, program: u32, order: &Order) -> Result<AsRoot, Refused> {
        let failed = |why: io::Error| Refused::Failed(why.to_string());
        let (plan, plan_to) = io::pipe().map_err(failed)?;
        let (reports, reports_to) = io::pipe().map_err(failed)?;
        let (words, words_to) = io::pipe().map_err(failed)?;
        let given = [plan.as_fd(), reports_to.as_fd(), words.as_fd()];
        self.ask(&Asked::Allow { program }, &given).map_err(failed)?;
        drop((plan, reports_to, words));
        // One that authd reads no further is refused, and it says why.
        let mut plan_to = plan_to;
        let _ = write_order(&mut plan_to, order);
        drop(plan_to);
        self.answer().map_err(failed)??;
        let file = |fd: OwnedFd| File::from(fd);
        Ok(AsRoot { reports: file(reports.into()), words: file(words_to.into()) })
    }

    /// Has the sealed `text` written as `write` says, once an administrator
    /// allows it at the screen of the app whose first process is `program`.
    /// The prompt goes when `is_heard` says that nobody waits any more.
    ///
    /// # Errors
    ///
    /// Why nobody allowed it. What came of one that was allowed is
    /// [`Wrote`].
    pub fn write(
        mut self,
        program: u32,
        write: Write,
        text: BorrowedFd<'_>,
        is_heard: &dyn Fn() -> bool,
    ) -> Result<Wrote, Refused> {
        let failed = |why: io::Error| Refused::Failed(why.to_string());
        let (says, says_to) = io::pipe().map_err(failed)?;
        let asked = Asked::Write { program, write: Box::new(write) };
        self.ask(&asked, &[text, says_to.as_fd()]).map_err(failed)?;
        drop(says_to);
        while !wait_readable(&self.stream, HEARD_EVERY).map_err(failed)? {
            if !is_heard() {
                // The end of the connection takes the prompt away.
                return Err(Refused::Canceled);
            }
        }
        self.answer().map_err(failed)??;
        // It is being written: whoever asked, there is no way back but by
        // another write.
        let wrote = lines::read(&mut BufReader::new(says.take(LINE_MAX as u64)));
        let wrote = wrote.map_err(|why| Refused::Failed(why.to_string()))?;
        wrote.ok_or_else(|| Refused::Failed("nothing was said of the file".into()))
    }
}
