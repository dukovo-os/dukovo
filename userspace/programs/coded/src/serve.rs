// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The apps that are connected, and the parser of each.
//!
//! One thread waits for all of them, without a time to wake up at: an app
//! that goes closes its connection, and that is when its parser ends. Only
//! with nobody connected there is a time, after which coded ends itself.
//! Spark starts it again at the next connection.

use std::io::{self, ErrorKind};
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::net::{UnixListener, UnixStream};
use std::time::{Duration, Instant};

use dukui_code_protocol::service::{ASK, BUSY, STARTED};
use sysapi::fd::set_nonblocking;
use sysapi::net::{peer_user, receive_now, send_once_with_fds};
use sysapi::poll::{PollFd, poll};

use crate::parser::Parser;
use crate::starts::Starts;

/// How long it stays with nobody connected: long enough for the next app
/// that is opened after another was closed.
pub const REST: Duration = Duration::from_mins(1);

/// How many apps are connected at a time, of everybody and of one person.
/// Who comes after them is not heard, and has no colors.
const APPS_MAX: usize = 256;
const APPS_OF_A_PERSON: usize = 64;

/// How many connections one program has at a time. An app needs one, and one
/// that takes many would leave none to the person's other apps.
const OF_A_PROCESS: usize = 4;

/// How long nobody is taken in after the system had no descriptor or no
/// memory for one more.
const FULL: Duration = Duration::from_secs(1);

/// How many parsers run at a time, of everybody and of one person. Each is a
/// few megabytes with small texts.
const PARSERS_MAX: usize = 128;
const PARSERS_OF_A_PERSON: usize = 32;

/// How a parser is started, with its end of the socket.
pub type Start = Box<dyn Fn(OwnedFd) -> io::Result<Parser>>;

/// The service.
pub struct Service {
    listener: UnixListener,
    start: Start,
    rest: Duration,
    /// What can be read once the service is to end.
    told_to_end: Option<OwnedFd>,
    apps: Vec<App>,
    starts: Starts,
    /// Whether the system had no room for the last one that connected.
    is_full: bool,
}

/// An app that is connected.
struct App {
    stream: UnixStream,
    person: u32,
    process: u64,
    parser: Option<Parser>,
    /// What it said last and was not answered.
    says: Says,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Says {
    Nothing,
    Asks,
    Leaves,
}

impl Service {
    /// The service that hears apps at `listener` and ends once nobody was
    /// connected for `rest`.
    ///
    /// # Errors
    ///
    /// What the listener fails with.
    pub fn new(listener: UnixListener, rest: Duration, start: Start) -> io::Result<Service> {
        // Whoever gives up between poll(2) and accept(2) holds up nobody.
        set_nonblocking(&listener, true)?;
        Ok(Service {
            listener,
            start,
            rest,
            told_to_end: None,
            apps: Vec::new(),
            starts: Starts::default(),
            is_full: false,
        })
    }

    /// Has it end, and the parsers with it, as soon as `end` can be read.
    #[must_use]
    pub fn until(self, end: OwnedFd) -> Service {
        Service { told_to_end: Some(end), ..self }
    }

    /// Serves until nobody is connected for a while, or it is told to end.
    ///
    /// # Errors
    ///
    /// What poll(2) or the listener fails with.
    pub fn serve(mut self) -> io::Result<()> {
        loop {
            let listener = if self.is_full { 0 } else { libc::POLLIN };
            let listener = PollFd::new(self.listener.as_fd(), listener);
            let end = self.told_to_end.as_ref().map(AsFd::as_fd);
            let first = [listener, PollFd::optional(end, libc::POLLIN)];
            let apps = self.apps.iter().map(|app| PollFd::new(app.stream.as_fd(), libc::POLLIN));
            let mut waits: Vec<PollFd<'_>> = first.into_iter().chain(apps).collect();
            let time =
                if self.is_full { Some(FULL) } else { self.apps.is_empty().then_some(self.rest) };
            match poll(&mut waits, time) {
                Ok(0) if self.is_full => {
                    self.is_full = false;
                    continue;
                }
                Ok(0) => return Ok(()),
                Err(why) if why.kind() == ErrorKind::Interrupted => continue,
                ready => ready?,
            };
            let ready: Vec<bool> = waits.iter().map(|wait| wait.revents() != 0).collect();
            drop(waits);
            if ready[1] {
                return Ok(());
            }
            for (app, _) in self.apps.iter_mut().zip(&ready[2..]).filter(|(_, ready)| **ready) {
                app.says = heard(&app.stream);
            }
            // Those that go make room before anybody is given something.
            self.apps.retain(|app| app.says != Says::Leaves);
            for index in 0..self.apps.len() {
                if self.apps[index].says == Says::Asks {
                    self.answer(index);
                }
            }
            self.apps.retain(|app| app.says != Says::Leaves);
            if ready[0] {
                self.accept()?;
            }
        }
    }

    /// Takes in one app, if there is room for it.
    fn accept(&mut self) -> io::Result<()> {
        let stream = match self.listener.accept() {
            Ok((stream, _)) => stream,
            // It is gone again.
            Err(why) if gives_up(&why) => return Ok(()),
            // The parsers of the others go on.
            Err(why) if is_full(&why) => {
                eprintln!("coded: an app could not be taken in: {why}");
                self.is_full = true;
                return Ok(());
            }
            Err(why) => return Err(why),
        };
        let (Ok(person), Ok(process)) = (peer_user(&stream), process_of(&stream)) else {
            return Ok(());
        };
        let of_person = self.apps.iter().filter(|app| app.person == person).count();
        let of_process = self.apps.iter().filter(|app| app.process == process).count();
        let has_room =
            self.apps.len() < APPS_MAX && of_person < APPS_OF_A_PERSON && of_process < OF_A_PROCESS;
        // An app that does not read its answers holds up nobody.
        if has_room && set_nonblocking(&stream, true).is_ok() {
            self.apps.push(App { stream, person, process, parser: None, says: Says::Nothing });
        }
        Ok(())
    }

    /// Gives the app a new parser in place of the one it had.
    fn answer(&mut self, index: usize) {
        self.apps[index].parser = None;
        let parser = self.parser_for(index).unwrap_or_else(|why| {
            eprintln!("coded: a parser could not be started: {why}");
            None
        });
        let app = &mut self.apps[index];
        let sent = match &parser {
            Some((_, end)) => send_once_with_fds(&app.stream, &[STARTED], &[end.as_fd()]),
            None => send_once_with_fds(&app.stream, &[BUSY], &[]),
        };
        app.says = if sent.is_ok() { Says::Nothing } else { Says::Leaves };
        app.parser = parser.map(|(parser, _)| parser);
    }

    /// A parser and the app's end of its socket; none when there are enough.
    fn parser_for(&mut self, index: usize) -> io::Result<Option<(Parser, UnixStream)>> {
        let App { person, process, .. } = self.apps[index];
        let (mut of_all, mut of_person) = (0, 0);
        for app in &mut self.apps {
            // One that ended by itself stays with its app until that asks,
            // and is not counted.
            if app.parser.as_mut().is_some_and(Parser::runs) {
                of_all += 1;
                of_person += usize::from(app.person == person);
            }
        }
        let has_room = of_all < PARSERS_MAX && of_person < PARSERS_OF_A_PERSON;
        if !has_room || !self.starts.may_start(person, process, Instant::now()) {
            return Ok(None);
        }
        let (here, there) = UnixStream::pair()?;
        Ok(Some(((self.start)(there.into())?, here)))
    }
}

/// What an app says whose connection has something.
fn heard(stream: &UnixStream) -> Says {
    let mut bytes = [0; 16];
    match receive_now(stream, &mut bytes) {
        // Two that were asked for at once are one.
        Ok(count) if count > 0 && bytes[..count].iter().all(|byte| *byte == ASK) => Says::Asks,
        Err(why) if matches!(why.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => {
            Says::Nothing
        }
        _ => Says::Leaves,
    }
}

/// Whether accept(2) failed for a reason that passes.
fn gives_up(why: &io::Error) -> bool {
    matches!(
        why.kind(),
        ErrorKind::WouldBlock | ErrorKind::Interrupted | ErrorKind::ConnectionAborted
    )
}

/// Whether accept(2) failed because the system had no room, which it may
/// have again.
fn is_full(why: &io::Error) -> bool {
    matches!(why.raw_os_error(), Some(libc::EMFILE | libc::ENFILE | libc::ENOBUFS | libc::ENOMEM))
}

/// The number of the process at the other end, which no other has.
#[cfg(target_os = "radix")]
fn process_of(stream: &UnixStream) -> io::Result<u64> {
    sysapi::lineage::peer(stream)
}

/// On another system only this process's own tests connect.
#[cfg(not(target_os = "radix"))]
fn process_of(_stream: &UnixStream) -> io::Result<u64> {
    Ok(u64::from(std::process::id()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_connection_that_cannot_be_taken_now_does_not_end_the_service() {
        for number in [libc::EMFILE, libc::ENFILE, libc::ENOBUFS, libc::ENOMEM] {
            assert!(is_full(&io::Error::from_raw_os_error(number)));
        }
        assert!(gives_up(&io::Error::from_raw_os_error(libc::ECONNABORTED)));
        assert!(!is_full(&io::Error::from_raw_os_error(libc::EBADF)));
    }
}
