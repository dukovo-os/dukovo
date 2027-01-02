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
//! The prompts connection (`prompts screen`) stays open too: authd
//! writes on it each password and answer a program of a screen session
//! asks for (ADR 1123), and tells again those still waiting when it is
//! made anew.

use std::io::{ErrorKind, Read};
use std::net::Shutdown;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::path::Path;

use accounts::request::{Answer, Prompt, Request};
use accounts::screens::ScreenEvent;
use accounts::security_keys::words::NO_ANSWER;
use screen_loan::Retry;
use sysapi::net;

use crate::by_key::KeyFor;
use crate::sessions::Number;

/// How long authd has to answer a request, in nanoseconds: a password
/// takes it a moment to check, and a wrong one longer.
const ANSWER_WITHIN: u64 = 30_000_000_000;

/// The same for a security key, which somebody has to find and touch: a
/// little longer than authd itself waits for it.
const KEY_WITHIN: u64 = 100_000_000_000;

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
    /// The eject asked on connection `client` of sessiond's socket.
    Desktop(u64),
    /// The power mode asked on such a connection, and the note of it for when
    /// it is set.
    PowerMode(u64, Option<crate::power_mode::Noted>),
    /// A password changed from the secure screen.
    Passwd(String),
    /// What was typed or chosen at prompt `id`.
    Prompted(u64),
    /// A security key's proof for this.
    Key(KeyFor),
    /// The password given to confirm the person, at confirming `id` of
    /// session `number`.
    Verify(Number, u32),
    /// More time asked at session `number`'s time-up lock.
    AskTime(Number),
    /// A terminal for session `number`, as its person (Ctrl+Alt+T).
    Terminal(Number),
    /// An app or a launcher's program for session `number`, for its window
    /// server's request of this number, with the launcher's ID if it is of
    /// one.
    App(Number, u32, Option<String>),
    /// The end of the program that this process is of, in session `number`.
    EndProgram(Number, u64),
    GoOnProgram(Number, u64),
    /// What the service that answers AI clients needs in session `number`:
    /// [`Authd::given`] has the descriptors.
    AiService(Number),
    /// A connection to notifyd for session `number`'s desktop, which
    /// [`Authd::given`] has.
    Notifications(Number),
    /// What the managers of session `number`'s person allow AI clients,
    /// for its window server's request of this number.
    AiActions(Number, u32),
    /// An ask for a manager's yes, from session `number`.
    AskManager(Number),
    /// A session of the account of this name opened with no password, for
    /// root's `session start` on the connection `client`, or by itself at
    /// the boot when there is none.
    Start {
        /// The account's name.
        name: String,
        /// The request's connection, to answer.
        client: Option<u64>,
    },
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
    /// A line of the prompts connection.
    Prompt(Prompt),
    /// The prompts connection is made: authd tells the prompts that wait
    /// again.
    PromptsConnected,
}

/// A request that waits for its answer.
#[derive(Debug)]
struct Asking {
    stream: UnixStream,
    asked: For,
    answer: Vec<u8>,
    /// The descriptors that came with the answer.
    given: Vec<OwnedFd>,
    until: u64,
}

impl For {
    /// How many descriptors come with the answer.
    fn gives(&self) -> usize {
        match self {
            // The service's folder and its connection to bundled.
            For::AiService(_) => 2,
            For::Notifications(_) => 1,
            _ => 0,
        }
    }

    /// The refusal for an answer that did not come, as `why` says. The person
    /// whose key was to be asked reads it, so theirs says what to do.
    fn failed(&self, why: String) -> Answer {
        match self {
            For::Key(_) => {
                eprintln!("sessiond: no security key was asked: {why}");
                Answer::Refused(NO_ANSWER.into())
            }
            _ => Answer::Refused(why),
        }
    }

    /// How long its answer may take.
    fn within(&self) -> u64 {
        match self {
            For::Key(_) => KEY_WITHIN,
            _ => ANSWER_WITHIN,
        }
    }
}

/// A connection that stays open for authd's lines: the sessions'
/// events, or the prompts.
#[derive(Debug)]
struct Held {
    stream: UnixStream,
    line: Vec<u8>,
    /// Whether authd's `ok` came, which starts the lines.
    answered: bool,
    /// Whether the loop was told the connection is made.
    told: bool,
}

/// A held connection, made again after it ends.
#[derive(Debug)]
struct Kept {
    held: Option<Held>,
    /// When it is made again; at once at the start.
    retry: Retry,
    first: bool,
}

impl Kept {
    fn new() -> Kept {
        Kept { held: None, retry: Retry::none(), first: true }
    }

    /// When it is to be made again, if it is not made.
    fn due(&self) -> Option<u64> {
        match (&self.held, self.first) {
            (Some(_), _) => None,
            (None, true) => Some(0),
            (None, false) => self.retry.due(),
        }
    }
}

/// sessiond's end of authd.
#[derive(Debug)]
pub struct Authd {
    socket: &'static Path,
    asking: Vec<Asking>,
    /// The descriptors authd gave, by what they were asked for.
    given: Vec<(For, Vec<OwnedFd>)>,
    events: Kept,
    prompts: Kept,
}

impl Authd {
    /// authd at its socket, to connect to.
    pub fn new() -> Authd {
        Authd::at(Path::new(accounts::SOCKET))
    }

    fn at(socket: &'static Path) -> Authd {
        Authd {
            socket,
            asking: Vec::new(),
            given: Vec::new(),
            events: Kept::new(),
            prompts: Kept::new(),
        }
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
                let until = now.saturating_add(asked.within());
                self.asking.push(Asking {
                    stream,
                    asked,
                    answer: Vec::new(),
                    given: Vec::new(),
                    until,
                });
            }
            Err(why) => {
                eprintln!("sessiond: {why}");
                // Answered by the next hearing, so that the loop sees
                // every answer in one place.
                let Ok((ours, _)) = UnixStream::pair() else { return };
                let answer = asked.failed(why).encode().into_bytes();
                let given = Vec::new();
                self.asking.push(Asking { stream: ours, asked, answer, given, until: now });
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

    /// A security key is asked for `what` alone, or for nothing: authd hears
    /// that nobody waits for another, and lets go of it.
    pub fn asks_key_for(&mut self, what: Option<&KeyFor>) {
        self.asking.retain(|asking| match &asking.asked {
            For::Key(other) => Some(other) == what,
            _ => true,
        });
    }

    /// The connections to wait on: the requests', the events' and the
    /// prompts'.
    pub fn waited_on(&self) -> Vec<BorrowedFd<'_>> {
        let held = [&self.events, &self.prompts].into_iter().filter_map(|kept| kept.held.as_ref());
        let held = held.map(|held| held.stream.as_fd());
        self.asking.iter().map(|asking| asking.stream.as_fd()).chain(held).collect()
    }

    /// When [`Authd::heard`] has something to do of itself: an answer
    /// that is late, or a held connection to make again.
    pub fn due(&self) -> Option<u64> {
        let late = self.asking.iter().map(|asking| asking.until).min();
        [late, self.events.due(), self.prompts.due()].into_iter().flatten().min()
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
                    if asking.asked.gives() > 0 && matches!(answer, Answer::Done(_)) {
                        self.given.push((asking.asked.clone(), asking.given));
                    }
                    heard.push(Heard::Answer(asking.asked, answer));
                }
                None => at += 1,
            }
        }
        // A kind of event or prompt this sessiond does not know is
        // passed over.
        for line in self.hear_held(Kind::Events, now) {
            match line {
                Line::Connected => heard.push(Heard::Connected),
                Line::Said(line) => heard.extend(ScreenEvent::decode(&line).map(Heard::Event)),
            }
        }
        for line in self.hear_held(Kind::Prompts, now) {
            match line {
                Line::Connected => heard.push(Heard::PromptsConnected),
                Line::Said(line) => heard.extend(Prompt::decode(&line).map(Heard::Prompt)),
            }
        }
        heard
    }

    /// The descriptors that came with authd's answer to `asked`, when all
    /// of them came. They are given once.
    pub fn given(&mut self, asked: &For) -> Option<Vec<OwnedFd>> {
        let at = self.given.iter().position(|(of, _)| of == asked)?;
        Some(self.given.remove(at).1).filter(|given| given.len() == asked.gives())
    }

    /// What came on the held connection of `kind` by `now`, which is made
    /// if it is not, or made again soon if it ended.
    fn hear_held(&mut self, kind: Kind, now: u64) -> Vec<Line> {
        let (request, words) = match kind {
            Kind::Events => (Request::ScreenEvents, "events"),
            Kind::Prompts => (Request::Prompts { screen: true }, "prompts"),
        };
        let kept = self.kept(kind);
        if kept.held.is_none() && (kept.first || kept.retry.is_due(now)) {
            let written = self.write(&request, &[]);
            let kept = self.kept(kind);
            kept.first = false;
            match written {
                Ok(stream) => {
                    kept.held =
                        Some(Held { stream, line: Vec::new(), answered: false, told: false });
                }
                Err(why) => {
                    eprintln!("sessiond: authd's {words}: {why}; asked again soon");
                    kept.retry.failed(now);
                }
            }
        }
        let kept = self.kept(kind);
        let Some(held) = &mut kept.held else { return Vec::new() };
        match read_held(held) {
            Ok(said) => {
                let mut lines = Vec::new();
                if held.answered && !held.told {
                    held.told = true;
                    lines.push(Line::Connected);
                }
                lines.extend(said.into_iter().map(Line::Said));
                lines
            }
            Err(why) => {
                eprintln!("sessiond: authd's {words} ended: {why}; connecting again");
                kept.held = None;
                kept.retry = Retry::away(now);
                Vec::new()
            }
        }
    }

    fn kept(&mut self, kind: Kind) -> &mut Kept {
        match kind {
            Kind::Events => &mut self.events,
            Kind::Prompts => &mut self.prompts,
        }
    }
}

/// A connection authd holds open.
#[derive(Clone, Copy)]
enum Kind {
    Events,
    Prompts,
}

/// What came on a held connection.
enum Line {
    /// authd's `ok`: the connection is made.
    Connected,
    /// A line after it.
    Said(String),
}

/// The answer to `asking`, once it came whole or is late at `now`.
fn read_answer(asking: &mut Asking, now: u64) -> Option<Answer> {
    let mut bytes = [0u8; 4096];
    loop {
        if asking.answer.contains(&b'\n') {
            break;
        }
        let keep = asking.asked.gives();
        match net::receive_with_fds(&asking.stream, &mut bytes, &mut asking.given, keep) {
            Ok(0) => break,
            Ok(read) if asking.answer.len() + read > LINE_MAX => {
                return Some(asking.asked.failed("authd answered with too long a line".into()));
            }
            Ok(read) => asking.answer.extend_from_slice(&bytes[..read]),
            Err(err) if err.kind() == ErrorKind::Interrupted => {}
            Err(err) if err.kind() == ErrorKind::WouldBlock => {
                if asking.until <= now {
                    return Some(asking.asked.failed("authd did not answer in time".into()));
                }
                return None;
            }
            Err(err) => return Some(asking.asked.failed(format!("authd: {err}"))),
        }
    }
    let line = asking.answer.split(|&b| b == b'\n').next().unwrap_or_default();
    match str::from_utf8(line) {
        Ok(line) if !line.is_empty() => Some(Answer::decode(line)),
        _ => Some(asking.asked.failed("authd ended without an answer".into())),
    }
}

/// The lines that came whole on `events`, a held connection. The first
/// line is authd's answer to the request, which [`Held::answered`]
/// marks.
fn read_held(events: &mut Held) -> Result<Vec<String>, String> {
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
        said.push(line);
    }
    Ok(said)
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::os::unix::net::UnixListener;

    use super::*;
    use crate::testing::soon;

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
    fn what_was_asked_for_comes_with_the_answer_whole_and_is_given_once() {
        let (mut authd, listener) = authd_at("given");
        for number in [40, 41, 42] {
            authd.ask(Request::ScreenAiService { number }, &[], For::AiService(number), 0);
        }
        authd.ask(Request::ScreenNotifications { number: 40 }, &[], For::Notifications(40), 0);
        let mut asked = [0; 4].map(|_| listener.accept().unwrap().0);
        let (one, _other) = UnixStream::pair().unwrap();
        net::send_with_fds(&asked[0], b"ok \n", &[one.as_fd(), one.as_fd()]).unwrap();
        net::send_with_fds(&asked[1], b"ok \n", &[one.as_fd()]).unwrap();
        asked[2].write_all(b"no the session is not running\n").unwrap();
        net::send_with_fds(&asked[3], b"ok \n", &[one.as_fd()]).unwrap();
        assert_eq!(authd.heard(1).len(), 4);
        // Each has its own, though both are for one session.
        assert_eq!(authd.given(&For::Notifications(40)).unwrap().len(), 1);
        assert_eq!(authd.given(&For::AiService(40)).unwrap().len(), 2);
        assert!(authd.given(&For::Notifications(40)).is_none());
        for number in [40, 41, 42] {
            assert!(authd.given(&For::AiService(number)).is_none(), "{number}");
        }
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
        // Only the held connections are left to wait on.
        assert!(authd.asking.is_empty());
        assert!(authd.waited_on().len() <= 2);
    }

    #[test]
    fn an_answer_that_does_not_come_in_time_is_a_refusal() {
        let (mut authd, listener) = authd_at("late");
        // The events connection is not made here.
        authd.events.first = false;
        authd.prompts.first = false;
        authd.ask(Request::Tiles, &[], For::Tiles, 0);
        let _asked = listener.accept().unwrap();
        assert_eq!(authd.due(), Some(ANSWER_WITHIN));
        assert_eq!(authd.heard(ANSWER_WITHIN - 1), []);
        let heard = authd.heard(ANSWER_WITHIN);
        assert!(matches!(&heard[..], [Heard::Answer(For::Tiles, Answer::Refused(_))]), "{heard:?}");
    }

    #[test]
    fn a_person_reads_no_word_of_authds_when_their_key_is_not_asked() {
        let mut authd = Authd::at(Path::new("/nonexistent/authd/socket"));
        (authd.events.first, authd.prompts.first) = (false, false);
        let unlock = For::Key(KeyFor::Unlock(40));
        authd.ask(Request::Tiles, &[], unlock.clone(), 0);
        let refused = Answer::Refused(NO_ANSWER.into());
        assert_eq!(authd.heard(0), [Heard::Answer(unlock, refused)]);
    }

    #[test]
    fn a_key_nobody_waits_for_is_let_go_of() {
        let (mut authd, listener) = authd_at("key");
        (authd.events.first, authd.prompts.first) = (false, false);
        let (ana, lock) = (KeyFor::SignIn("ana".into()), KeyFor::Unlock(40));
        authd.ask(Request::Tiles, &[], For::Key(ana.clone()), 0);
        assert_eq!(authd.due(), Some(KEY_WITHIN), "somebody looks for their key");
        let (mut asked, _) = listener.accept().unwrap();
        authd.asks_key_for(Some(&ana));
        assert_eq!(authd.waited_on().len(), 1);
        authd.asks_key_for(Some(&lock));
        assert!(authd.waited_on().is_empty());
        let mut request = Vec::new();
        asked.read_to_end(&mut request).unwrap();
        assert!(asked.write_all(b"ok x\n").is_err());
    }

    #[test]
    fn a_request_authd_does_not_take_is_refused_on_the_next_hearing() {
        let mut authd = Authd::at(Path::new("/nonexistent/authd/socket"));
        authd.ask(Request::Tiles, &[], For::Tiles, 0);
        let heard = authd.heard(0);
        assert!(matches!(&heard[..], [Heard::Answer(For::Tiles, Answer::Refused(_))]), "{heard:?}");
    }

    #[test]
    fn the_prompts_connection_brings_the_prompts_and_is_made_again() {
        let (mut authd, listener) = authd_at("prompts");
        assert_eq!(authd.heard(0), []);
        let (_events, _) = listener.accept().unwrap();
        let (mut prompts, _) = listener.accept().unwrap();
        let mut bytes = Vec::new();
        prompts.read_to_end(&mut bytes).unwrap();
        assert_eq!(bytes, b"prompts\x00screen\x00");
        prompts.write_all(b"ok\nscreen-ask 7 40 ana elevate terminal - ls\nsome").unwrap();
        let ask = Prompt::ScreenAsk {
            id: 7,
            session: 40,
            name: "ana".into(),
            asker: "elevate".into(),
            app: "terminal".into(),
            bundle: String::new(),
            shown: "ls".into(),
        };
        assert_eq!(authd.heard(1), [Heard::PromptsConnected, Heard::Prompt(ask)]);
        // A line it does not know is passed over.
        prompts.write_all(b"thing\ndone 7\n").unwrap();
        assert_eq!(authd.heard(2), [Heard::Prompt(Prompt::Done { id: 7 })]);
        drop(prompts);
        assert!(soon(|| {
            assert_eq!(authd.heard(3), []);
            authd.prompts.held.is_none()
        }));
        let again = authd.due().unwrap();
        assert!(again > 3);
        assert_eq!(authd.heard(again), []);
        let (mut prompts, _) = listener.accept().unwrap();
        prompts.write_all(b"ok\n").unwrap();
        assert_eq!(authd.heard(again + 1), [Heard::PromptsConnected]);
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
        assert!(soon(|| {
            assert_eq!(authd.heard(3), []);
            authd.events.held.is_none()
        }));
        assert!(authd.due().is_some_and(|due| due > 3));
    }
}
