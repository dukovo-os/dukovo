// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! sessiond's requests to authd(8), and the connection authd tells the
//! screen sessions' ends on (section 7.3 of the design).
//!
//! Each request is a connection of its own, as authd takes them: the
//! request and its descriptors, the write end shut, and one answer
//! line. Nothing waits: a request is written as it is made, and its
//! answer read when the loop sees it come. A password is in the bytes
//! of a request only until they are written, and those bytes are wiped
//! then.
//!
//! The events connection stays open. When it hangs up, authd started
//! again: it is made anew, and the sessions sessiond knows are named to
//! authd (`screen-sessions`), which keeps those the kernel still has.

use std::io::{ErrorKind, Read};
use std::net::Shutdown;
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::net::UnixStream;
use std::path::Path;

use accounts::request::{Answer, Request};
use accounts::screens::ScreenEvent;
use screen_loan::Retry;
use sysapi::net;

use crate::sessions::Number;

/// How long authd has to answer a request, in nanoseconds: a password
/// takes it a moment to check, and a wrong one longer.
const ANSWER_WITHIN: u64 = 30_000_000_000;

/// The longest answer or event line, with its newline.
const LINE_MAX: usize = 64 * 1024;

/// How many requests may wait for their answers at once; more are
/// refused at once, as a person typing faster than authd answers gains
/// nothing by it.
const ASKING_MOST: usize = 16;

/// What a request was for, so that its answer is understood.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum For {
    /// The tiles of the sign-in.
    Tiles,
    /// A sign-in of the account of this name, by its tile or typed.
    SignIn(String),
    /// A new password at the sign-in of this account.
    NewPassword(String),
    /// Session `number`'s window server is up.
    Ready(Number),
    /// An unlock of session `number`'s lock of this generation.
    Unlock(Number, u64),
    /// The end of session `number`.
    End(Number),
    /// Which of these sessions authd keeps.
    Sessions(Vec<Number>),
    /// A check of an administrator's password, for the power button.
    Check(String),
    /// A password changed from the secure screen.
    Passwd(String),
}

/// What authd said.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Heard {
    /// The answer to a request.
    Answer(For, Answer),
    /// An event of a screen session.
    Event(ScreenEvent),
    /// The events connection is made: authd may have started again.
    Connected,
}

/// A request that waits for its answer.
#[derive(Debug)]
struct Asking {
    stream: UnixStream,
    asked: For,
    answer: Vec<u8>,
    until: u64,
}

/// The connection authd tells the sessions' ends on.
#[derive(Debug)]
struct Events {
    stream: UnixStream,
    line: Vec<u8>,
    /// Whether authd's `ok` came, which starts the events.
    answered: bool,
    /// Whether the loop was told the connection is made.
    told: bool,
}

/// sessiond's end of authd.
#[derive(Debug)]
pub struct Authd {
    socket: &'static Path,
    asking: Vec<Asking>,
    events: Option<Events>,
    /// When the events connection is made again; at once at the start.
    retry: Retry,
    first: bool,
}

impl Authd {
    /// authd at its socket, to connect to.
    pub fn new() -> Authd {
        Authd::at(Path::new(accounts::SOCKET))
    }

    fn at(socket: &'static Path) -> Authd {
        Authd { socket, asking: Vec::new(), events: None, retry: Retry::none(), first: true }
    }

    /// Asks `request` with `fds`, for `asked`, at `now`. A request that
    /// cannot be written is answered at once, by [`Authd::heard`], with
    /// why.
    pub fn ask(&mut self, request: Request, fds: &[BorrowedFd<'_>], asked: For, now: u64) {
        let written = if self.asking.len() >= ASKING_MOST {
            Err("authd has too many requests of sessiond's to answer".to_owned())
        } else {
            self.write(&request, fds)
        };
        drop(request);
        match written {
            Ok(stream) => {
                let until = now.saturating_add(ANSWER_WITHIN);
                self.asking.push(Asking { stream, asked, answer: Vec::new(), until });
            }
            Err(why) => {
                eprintln!("sessiond: {why}");
                // Answered by the next hearing, so that the loop sees
                // every answer in one place.
                let Ok((ours, _)) = UnixStream::pair() else { return };
                let answer = Answer::Refused(why).encode().into_bytes();
                self.asking.push(Asking { stream: ours, asked, answer, until: now });
            }
        }
    }

    /// Writes `request` on a connection of its own, and wipes its bytes.
    fn write(&self, request: &Request, fds: &[BorrowedFd<'_>]) -> Result<UnixStream, String> {
        let unreachable = |err: std::io::Error| format!("cannot ask authd: {err}");
        let stream = net::connect_now(self.socket).map_err(unreachable)?;
        let mut bytes = request.encode();
        let sent = net::send_with_fds(&stream, &bytes, fds);
        bytes.fill(0);
        std::hint::black_box(&bytes);
        sent.map_err(unreachable)?;
        stream.shutdown(Shutdown::Write).map_err(unreachable)?;
        Ok(stream)
    }

    /// The connections to wait on: the requests' and the events'.
    pub fn waited_on(&self) -> Vec<BorrowedFd<'_>> {
        let events = self.events.as_ref().map(|events| events.stream.as_fd());
        self.asking.iter().map(|asking| asking.stream.as_fd()).chain(events).collect()
    }

    /// When [`Authd::heard`] has something to do of itself: an answer
    /// that is late, or the events connection to make again.
    pub fn due(&self) -> Option<u64> {
        let late = self.asking.iter().map(|asking| asking.until).min();
        let again = match (&self.events, self.first) {
            (Some(_), _) => None,
            (None, true) => Some(0),
            (None, false) => self.retry.due(),
        };
        late.into_iter().chain(again).min()
    }

    /// What authd said by `now`: the answers that came, a refusal for
    /// each that is late, and the events.
    pub fn heard(&mut self, now: u64) -> Vec<Heard> {
        let mut heard = Vec::new();
        let mut at = 0;
        while at < self.asking.len() {
            match read_answer(&mut self.asking[at], now) {
                Some(answer) => {
                    let asking = self.asking.swap_remove(at);
                    heard.push(Heard::Answer(asking.asked, answer));
                }
                None => at += 1,
            }
        }
        if self.events.is_none() && (self.first || self.retry.is_due(now)) {
            self.first = false;
            match self.connect_events() {
                Ok(events) => self.events = Some(events),
                Err(why) => {
                    eprintln!("sessiond: authd's events: {why}; asked again soon");
                    self.retry.failed(now);
                }
            }
        }
        if let Some(events) = &mut self.events {
            match read_events(events) {
                Ok(said) => {
                    if events.answered && !events.told {
                        events.told = true;
                        heard.push(Heard::Connected);
                    }
                    heard.extend(said.into_iter().map(Heard::Event));
                }
                Err(why) => {
                    eprintln!("sessiond: authd's events ended: {why}; connecting again");
                    self.events = None;
                    self.retry = Retry::away(now);
                }
            }
        }
        heard
    }

    fn connect_events(&self) -> Result<Events, String> {
        let stream = self.write(&Request::ScreenEvents, &[])?;
        Ok(Events { stream, line: Vec::new(), answered: false, told: false })
    }
}

/// The answer to `asking`, once it came whole or is late at `now`.
fn read_answer(asking: &mut Asking, now: u64) -> Option<Answer> {
    let mut bytes = [0u8; 4096];
    loop {
        if asking.answer.contains(&b'\n') {
            break;
        }
        match (&asking.stream).read(&mut bytes) {
            Ok(0) => break,
            Ok(read) if asking.answer.len() + read > LINE_MAX => {
                return Some(Answer::Refused("authd answered with too long a line".into()));
            }
            Ok(read) => asking.answer.extend_from_slice(&bytes[..read]),
            Err(err) if err.kind() == ErrorKind::Interrupted => {}
            Err(err) if err.kind() == ErrorKind::WouldBlock => {
                if asking.until <= now {
                    return Some(Answer::Refused("authd did not answer in time".into()));
                }
                return None;
            }
            Err(err) => return Some(Answer::Refused(format!("authd: {err}"))),
        }
    }
    let line = asking.answer.split(|&b| b == b'\n').next().unwrap_or_default();
    match str::from_utf8(line) {
        Ok(line) if !line.is_empty() => Some(Answer::decode(line)),
        _ => Some(Answer::Refused("authd ended without an answer".into())),
    }
}

/// The events that came whole on `events`. The first line is authd's
/// answer to the request, which [`Events::answered`] marks.
fn read_events(events: &mut Events) -> Result<Vec<ScreenEvent>, String> {
    let mut said = Vec::new();
    let mut bytes = [0u8; 4096];
    loop {
        match (&events.stream).read(&mut bytes) {
            Ok(0) => return Err("authd hung up".into()),
            Ok(read) => events.line.extend_from_slice(&bytes[..read]),
            Err(err) if err.kind() == ErrorKind::Interrupted => continue,
            Err(err) if err.kind() == ErrorKind::WouldBlock => break,
            Err(err) => return Err(err.to_string()),
        }
        if events.line.len() > LINE_MAX && !events.line.contains(&b'\n') {
            return Err("a line too long".into());
        }
    }
    while let Some(end) = events.line.iter().position(|&b| b == b'\n') {
        let line: Vec<u8> = events.line.drain(..=end).collect();
        let line = String::from_utf8_lossy(&line[..end]).into_owned();
        if !events.answered {
            match Answer::decode(&line) {
                Answer::Done(_) => events.answered = true,
                Answer::Refused(why) => return Err(why),
            }
            continue;
        }
        // A kind of event this sessiond does not know is passed over.
        if let Some(event) = ScreenEvent::decode(&line) {
            said.push(event);
        }
    }
    Ok(said)
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::os::unix::net::UnixListener;

    use super::*;

    fn authd_at(name: &str) -> (Authd, UnixListener) {
        let folder =
            std::env::temp_dir().join(format!("sessiond-authd-{}-{name}", std::process::id()));
        let _ = std::fs::create_dir_all(&folder);
        let socket = folder.join("socket");
        let _ = std::fs::remove_file(&socket);
        let listener = UnixListener::bind(&socket).unwrap();
        let socket: &'static Path = Box::leak(socket.into_boxed_path());
        (Authd::at(socket), listener)
    }

    #[test]
    fn a_request_is_written_whole_and_its_answer_read_when_it_comes() {
        let (mut authd, listener) = authd_at("answer");
        let request = Request::ScreenUnlock { number: 40, password: b"secret".to_vec() };
        authd.ask(request, &[], For::Unlock(40, 3), 0);
        let (mut asked, _) = listener.accept().unwrap();
        let mut bytes = Vec::new();
        asked.read_to_end(&mut bytes).unwrap();
        assert_eq!(bytes, b"screen-unlock\x0040\x00secret\x00");
        assert_eq!(authd.heard(1), []);
        asked.write_all(b"o").unwrap();
        assert_eq!(authd.heard(2), []);
        asked.write_all(b"k\n").unwrap();
        let heard = authd.heard(3);
        assert_eq!(heard, [Heard::Answer(For::Unlock(40, 3), Answer::Done(String::new()))]);
        assert!(authd.waited_on().len() <= 1);
    }

    #[test]
    fn an_answer_that_does_not_come_in_time_is_a_refusal() {
        let (mut authd, listener) = authd_at("late");
        // The events connection is not made here.
        authd.first = false;
        authd.ask(Request::Tiles, &[], For::Tiles, 0);
        let _asked = listener.accept().unwrap();
        assert_eq!(authd.due(), Some(ANSWER_WITHIN));
        assert_eq!(authd.heard(ANSWER_WITHIN - 1), []);
        let heard = authd.heard(ANSWER_WITHIN);
        assert!(matches!(&heard[..], [Heard::Answer(For::Tiles, Answer::Refused(_))]), "{heard:?}");
    }

    #[test]
    fn a_request_authd_does_not_take_is_refused_on_the_next_hearing() {
        let mut authd = Authd::at(Path::new("/nonexistent/authd/socket"));
        authd.ask(Request::Tiles, &[], For::Tiles, 0);
        let heard = authd.heard(0);
        assert!(matches!(&heard[..], [Heard::Answer(For::Tiles, Answer::Refused(_))]), "{heard:?}");
    }

    #[test]
    fn the_events_connection_is_made_and_made_again_after_authd_ends() {
        let (mut authd, listener) = authd_at("events");
        assert_eq!(authd.due(), Some(0));
        assert_eq!(authd.heard(0), []);
        let (mut events, _) = listener.accept().unwrap();
        let mut bytes = Vec::new();
        events.read_to_end(&mut bytes).unwrap();
        assert_eq!(bytes, b"screen-events\x00");
        events.write_all(b"ok\nended 40 signed-out\nended 41 keep").unwrap();
        let heard = authd.heard(1);
        assert_eq!(heard[0], Heard::Connected);
        assert_eq!(
            heard[1],
            Heard::Event(ScreenEvent::Ended {
                number: 40,
                how: accounts::screens::Ended::SignedOut
            })
        );
        assert_eq!(heard.len(), 2);
        events.write_all(b"er\nfrozen 41\n").unwrap();
        let heard = authd.heard(2);
        assert_eq!(
            heard,
            [Heard::Event(ScreenEvent::Ended {
                number: 41,
                how: accounts::screens::Ended::Keeper
            })]
        );
        drop(events);
        assert_eq!(authd.heard(3), []);
        assert!(authd.due().is_some_and(|due| due > 3));
    }
}
