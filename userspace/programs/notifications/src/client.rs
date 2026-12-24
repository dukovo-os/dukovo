// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A program's end of a connection to notifyd.

use std::io::{self, Read as _, Write as _};
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use serde::Serialize;
use sysapi::deadline::Deadline;
use sysapi::poll::{self, PollFd};

use crate::lines::{Item, Lines};
use crate::request::{Request, Send, Told};
use crate::{PICTURE_MAX, SOCKET};

/// How long notifyd has to take a request and to answer one.
const ANSWER_TIME: Duration = Duration::from_secs(5);

/// How long a program waits before it knocks again at a full socket.
const FULL_WAIT: Duration = Duration::from_millis(20);

/// A connection to notifyd.
///
/// [`Client::ask`] writes and [`Client::read`] reads, each with a bound, so
/// a program that keeps one open reads it on a thread of its own from a
/// [`Client::another`] and writes from any.
#[derive(Debug)]
pub struct Client {
    stream: UnixStream,
    lines: Lines,
    /// What the picture that comes next is of.
    pictured: Option<Told>,
}

/// What notifyd told.
#[derive(Clone, Debug, PartialEq)]
pub struct Heard {
    /// What the line said.
    pub told: Told,
    /// The bytes of [`Told::Picture`], and none of any other.
    pub picture: Vec<u8>,
}

impl Client {
    /// Connects to notifyd.
    ///
    /// # Errors
    ///
    /// When notifyd does not run, or takes no more connections.
    pub fn connect() -> io::Result<Client> {
        Client::connect_to(Path::new(SOCKET))
    }

    /// Connects to the notifyd that answers on `socket`.
    ///
    /// # Errors
    ///
    /// As for [`Client::connect`].
    pub fn connect_to(socket: &Path) -> io::Result<Client> {
        let until = Instant::now() + ANSWER_TIME;
        loop {
            match sysapi::net::connect_now(socket) {
                Ok(stream) => return Client::new(stream),
                // As many programs wait to be taken as the socket holds.
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    if Instant::now() >= until {
                        return Err(io::ErrorKind::TimedOut.into());
                    }
                    thread::sleep(FULL_WAIT);
                }
                Err(error) => return Err(error),
            }
        }
    }

    /// The connection `stream`, which someone else opened.
    ///
    /// # Errors
    ///
    /// When the stream cannot be made non-blocking.
    pub fn new(stream: UnixStream) -> io::Result<Client> {
        stream.set_nonblocking(true)?;
        Ok(Client { stream, lines: Lines::default(), pictured: None })
    }

    /// The same connection for another thread. What was read of it and not
    /// taken stays with this one, so only one of the two reads.
    ///
    /// # Errors
    ///
    /// When the program may hold no more descriptors.
    pub fn another(&self) -> io::Result<Client> {
        Client::new(self.stream.try_clone()?)
    }

    /// Writes `request`, and `picture` after it, which a [`Send`] with one
    /// said the bytes of.
    ///
    /// # Errors
    ///
    /// When notifyd is gone, or takes nothing for five seconds.
    pub fn ask(&self, request: &Request, picture: &[u8]) -> io::Result<()> {
        let mut bytes = line_of(request)?;
        bytes.extend_from_slice(picture);
        Deadline::each(&self.stream, ANSWER_TIME)?.write_all(&bytes)
    }

    /// What notifyd tells next, waiting `wait` for it, or for as long as it
    /// takes; `None` when the time is up.
    ///
    /// # Errors
    ///
    /// `UnexpectedEof` when notifyd ended the connection, and `InvalidData`
    /// when it wrote what is no answer.
    pub fn read(&mut self, wait: Option<Duration>) -> io::Result<Option<Heard>> {
        let until = wait.map(|wait| Instant::now() + wait);
        loop {
            match self.lines.take_next()? {
                Some(Item::Line(line)) => match serde_json::from_slice(&line)? {
                    Told::Picture { bytes, .. } if bytes > PICTURE_MAX => {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidData,
                            format!("notifyd gave a picture of {bytes} bytes"),
                        ));
                    }
                    told @ Told::Picture { bytes, .. } => {
                        self.lines.expect(bytes);
                        self.pictured = Some(told);
                    }
                    told => return Ok(Some(Heard { told, picture: Vec::new() })),
                },
                Some(Item::Picture(picture)) => {
                    if let Some(told) = self.pictured.take() {
                        return Ok(Some(Heard { told, picture }));
                    }
                }
                None if self.fill(until)? => {}
                None => return Ok(None),
            }
        }
    }

    /// Reads more of the stream, waiting until `until` for it. Returns
    /// whether some came in time.
    fn fill(&mut self, until: Option<Instant>) -> io::Result<bool> {
        let mut buffer = [0; 4096];
        loop {
            match self.stream.read(&mut buffer) {
                Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
                Ok(read) => {
                    self.lines.push(&buffer[..read]);
                    return Ok(true);
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    let mut fds = [PollFd::new(self.stream.as_fd(), libc::POLLIN)];
                    if poll::poll_until(&mut fds, until)? == 0 {
                        return Ok(false);
                    }
                }
                Err(error) => return Err(error),
            }
        }
    }
}

impl AsFd for Client {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.stream.as_fd()
    }
}

/// `message` as a line.
pub(crate) fn line_of(message: &impl Serialize) -> io::Result<Vec<u8>> {
    let mut line = serde_json::to_vec(message)?;
    line.push(b'\n');
    Ok(line)
}

/// Sends one notification, with the bytes of its picture if it has one, and
/// returns its number.
///
/// # Errors
///
/// When notifyd does not run, or does not take it, in words.
pub fn send(send: Send, picture: &[u8]) -> io::Result<u64> {
    let mut client = Client::connect()?;
    client.ask(&Request::Send(Box::new(send)), picture)?;
    match client.read(Some(ANSWER_TIME))? {
        Some(Heard { told: Told::Id(id), .. }) => Ok(id),
        Some(Heard { told: Told::Error(why), .. }) => Err(io::Error::other(why)),
        Some(_) => Err(io::Error::other("notifyd gave another answer")),
        None => Err(io::ErrorKind::TimedOut.into()),
    }
}
