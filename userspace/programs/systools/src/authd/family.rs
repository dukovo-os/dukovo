// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The asks of managed people as notifications (ADR 1111), from the app
//! "Family": each reaches the person's managers with Allow and Not now,
//! and goes once it is answered, wherever that was, or lapses.
//!
//! A press of Allow is no answer by itself. authd takes it as `user
//! answer ID yes` of the manager who pressed, asked from the screen
//! session they pressed in: a request of its own making
//! ([`request::Request::AnswerAsk`]) with that manager as its peer, so
//! that it goes the same way and is refused where that is. The secure
//! screen asks for their password there, for this ask alone: no terminal
//! pane is unlocked by it. Where that answers nothing, as after a wrong
//! password, the notification comes again with the reason, to press once
//! more. Not now leaves the ask waiting, as a no is an answer too and takes
//! the password.
//!
//! The presses come from notifyd, which takes them from the desktops
//! alone, on a connection a thread reads while an ask waits.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::net::UnixStream;
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::time::{Duration, Instant};

use accounts::request::{self, Answer, Request};
use notifications::{Action, Client as Notifyd, Send, Told};

use super::asks::{Asks, State};
use super::managed::Managed;
use super::managing::{may_answer, waits_for, wall_now};
use super::{Authd, CLIENTS_MAX, Client, Peer};
use crate::{notifyd, util};

/// The app that the notifications name.
pub(super) const APP: &str = "Family";

/// The action that says yes.
const ALLOW: &str = "allow";

/// How long authd waits to ask notifyd again for the presses, after a
/// connection that ended or was refused.
const RETRY: Duration = Duration::from_mins(1);

/// The most presses that wait for authd's loop, which takes them at its
/// next turn: more than people press in one.
const PRESSED_MAX: usize = 64;

/// The process number of the peer that stands for a press: that of no
/// process, so that nothing is taken from one that happens to have it.
pub(super) const NO_PROCESS: u64 = 0;

/// A manager's press of Allow.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Pressed {
    /// The ask's number.
    ask: u64,
    /// Whose press it is.
    account: u32,
    /// The screen session they pressed in.
    session: u64,
}

/// The connection to notifyd that a thread reads.
#[derive(Debug)]
struct Listener {
    pressed: Receiver<Pressed>,
    /// Has a byte for each press, and ends with the thread.
    wake: UnixStream,
}

/// What authd keeps about the notifications of the asks.
#[derive(Debug, Default)]
pub(super) struct Family {
    /// The asks that waited when authd last looked.
    waiting: Vec<u64>,
    /// Whether authd looked at the asks since the last change of them.
    looked: bool,
    /// When to look again without a change.
    next: Option<Instant>,
    listener: Option<Listener>,
}

impl Family {
    /// Has authd look at the asks at its next turn: they changed, or may
    /// have.
    pub(super) fn look_again(&mut self) {
        self.looked = false;
    }

    /// What the loop waits on for a press.
    pub(super) fn wakes(&self) -> Option<BorrowedFd<'_>> {
        self.listener.as_ref().map(|listener| listener.wake.as_fd())
    }

    /// The presses that came; forgets the connection when it ended.
    fn pressed(&mut self, now: Instant) -> Vec<Pressed> {
        let Some(listener) = &mut self.listener else { return Vec::new() };
        let mut drained = [0; PRESSED_MAX];
        let ended = match listener.wake.read(&mut drained) {
            Ok(count) => count == 0,
            Err(err) => {
                !matches!(err.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted)
            }
        };
        let pressed = listener.pressed.try_iter().collect();
        if ended {
            self.listener = None;
            self.next = Some(now + RETRY);
        }
        pressed
    }
}

/// The key of the notification of the ask `id`.
fn key(id: u64) -> String {
    format!("ask/{id}")
}

/// The ask that the notification with `key` is about.
fn ask_of(key: &str) -> Option<u64> {
    key.strip_prefix("ask/")?.parse().ok()
}

/// What `answer` is, when it is a press of Allow in a session.
fn pressed_of(answer: &notifications::Answer) -> Option<Pressed> {
    (answer.action.as_deref() == Some(ALLOW)).then_some(())?;
    let ask = ask_of(answer.key.as_deref()?)?;
    Some(Pressed { ask, account: answer.account?, session: answer.session? })
}

/// The notification for `managers` that `asks`, "sam asks for 30 more
/// minutes", is the ask `id`; `about` says more of it.
pub(super) fn ask_notice(id: u64, managers: Vec<u32>, asks: &str, about: &str) -> Send {
    let action = |id: &str, label: &str| Action { id: id.into(), label: label.into(), does: None };
    Send {
        title: asks.into(),
        body: format!("{about} In a terminal, user answer {id} yes, or no, answers too."),
        app: Some(APP.into()),
        to: managers,
        key: Some(key(id)),
        actions: vec![action(ALLOW, "Allow"), action("later", "Not now")],
        ..Send::default()
    }
}

/// A notification of the app to the accounts numbered `to` alone.
pub(super) fn notice(to: Vec<u32>, title: String, body: String) -> Send {
    Send { title, body, app: Some(APP.into()), to, ..Send::default() }
}

/// Runs `tell`, which asks notifyd something, in a thread of its own, so
/// that authd waits for no other service: what fails is said in the log.
fn spawn(tell: impl FnOnce() -> Result<(), util::Fail> + std::marker::Send + 'static) {
    let started = std::thread::Builder::new().name("notify".into()).spawn(move || {
        if let Err(fail) = tell() {
            eprintln!("authd: a notification was not sent or withdrawn: {}", fail.message);
        }
    });
    if let Err(err) = started {
        eprintln!("authd: a notification was not sent or withdrawn: {err}");
    }
}

/// Sends `send`. One with no reader is not sent: notifyd would show it to
/// everyone, and it tells that an account is managed.
pub(super) fn send(send: Send) {
    if !send.to.is_empty() {
        spawn(move || notifyd::send_notice(send));
    }
}

/// Follows the presses from notifyd until the connection ends.
fn follow(pressed: &SyncSender<Pressed>, mut wake: UnixStream) -> io::Result<()> {
    let mut client = Notifyd::connect()?;
    client.ask(&notifications::Request::Answers, &[])?;
    loop {
        let Some(heard) = client.read(None)? else { continue };
        if let Told::Answer(answer) = heard.told
            && let Some(press) = pressed_of(&answer)
        {
            if pressed.send(press).is_err() {
                return Ok(());
            }
            wake.write_all(&[1])?;
        }
    }
}

/// Starts the thread that [`follow`]s the presses.
fn listen() -> io::Result<Listener> {
    let (wake, woken) = UnixStream::pair()?;
    wake.set_nonblocking(true)?;
    let (sender, pressed) = mpsc::sync_channel(PRESSED_MAX);
    std::thread::Builder::new().name("asks".into()).spawn(move || {
        if let Err(err) = follow(&sender, woken) {
            eprintln!("authd: no presses come from notifyd: {}", util::strip_os_error(&err));
        }
    })?;
    Ok(Listener { pressed, wake })
}

/// What the manager is told of `line`, authd's answer to their press;
/// nothing when the ask was answered.
fn not_answered(line: &str) -> Option<String> {
    match Answer::decode(line) {
        Answer::Done(text) if text == request::NEEDS_PASSWORD => {
            Some("The screen could not ask for your password.".into())
        }
        Answer::Done(_) => None,
        Answer::Refused(why) => {
            let mut words = why.chars();
            let first = words.next().map(char::to_uppercase).into_iter().flatten();
            Some(first.chain(words).chain(['.']).collect())
        }
    }
}

/// `ask`, the notification of an ask, for a manager whose press answered
/// nothing, and `why`.
fn once_more(ask: Send, why: &str) -> Send {
    Send { body: format!("Not answered yet. {why}\n{}", ask.body), ..ask }
}

/// Tells the manager `account` that their press on the ask `id` answered
/// nothing, and `why`: they can press again while it waits.
fn tell_not_answered(id: u64, account: u32, why: String) {
    send(match waits_for(id, account) {
        Some(ask) => once_more(ask, &why),
        None => notice(vec![account], "The ask was not answered".into(), why),
    });
}

impl Authd {
    /// Looks at the asks when they changed or one lapses: withdraws the
    /// notifications of those that wait no more, and has notifyd's
    /// presses followed while one waits. When to look again.
    pub(super) fn keep_family(&mut self, now: Instant) -> Option<Instant> {
        let due = self.family.next.is_some_and(|next| next <= now);
        if self.family.looked && !due {
            return self.family.next;
        }
        self.family.looked = true;
        self.family.next = None;
        let mut asks = match Asks::read() {
            Ok(asks) => asks,
            Err(why) => {
                eprintln!("authd: {why}");
                return None;
            }
        };
        let mut waited = std::mem::take(&mut self.family.waiting);
        waited.extend(asks.waiting().map(|ask| ask.id));
        let wall = wall_now();
        if asks.tidy(wall)
            && let Err(why) = asks.write()
        {
            eprintln!("authd: {why}");
        }
        self.family.waiting = asks.waiting().map(|ask| ask.id).collect();
        for id in settled(waited, &self.family.waiting) {
            spawn(move || notifyd::withdraw(&key(id)));
        }
        if let Some(left) = asks.next_lapse(wall) {
            self.family.next = Some(now + Duration::from_secs(left));
            if self.family.listener.is_none() {
                match listen() {
                    Ok(listener) => self.family.listener = Some(listener),
                    Err(err) => {
                        eprintln!("authd: {}", util::strip_os_error(&err));
                        self.family.next = Some(now + RETRY);
                    }
                }
            }
        }
        self.family.next
    }

    /// Takes the presses that came from notifyd.
    pub(super) fn take_pressed(&mut self, now: Instant) {
        for press in self.family.pressed(now) {
            if let Err(why) = self.press(press, now) {
                tell_not_answered(press.ask, press.account, why);
            }
        }
    }

    /// Has the press answered as its manager's own `user answer`, or says
    /// why it answers nothing. A press by one who does not manage the
    /// account is said in the log alone.
    fn press(&mut self, press: Pressed, now: Instant) -> Result<(), String> {
        let Pressed { ask: id, account, session } = press;
        let peer = Peer { process: NO_PROCESS, user: account, login: session };
        let asks = Asks::read()?;
        let ask = asks.get(id);
        let rules = ask.and_then(|ask| Managed::read().ok()?.rules(ask.account));
        // Root's own press goes no further than anyone's: the manager
        // whose account it is confirms.
        if peer.is_root() || !may_answer(rules.as_ref(), peer) {
            eprintln!("authd: passed over an answer of user {account} to ask {id}");
            return Ok(());
        }
        if ask.is_none_or(|ask| ask.state != State::Waiting) {
            return Err(format!("Ask {id} waits no more: it was answered or it lapsed."));
        }
        // Pressed twice, it is asked for once. Another manager is asked
        // too: the first may yet turn it down.
        let again = self.clients.iter().any(|client| {
            (client.peer.process, client.peer.user) == (NO_PROCESS, account)
                && client.asked.as_ref().is_some_and(
                    |asked| matches!(asked.request, Request::AnswerAsk { id: of, .. } if of == id),
                )
        });
        if again {
            return Ok(());
        }
        if self.clients.len() >= CLIENTS_MAX {
            return Err("Too much is asked of authd at once. Try again in a minute.".into());
        }
        let broken = |err: io::Error| util::strip_os_error(&err);
        let (stream, answer) = UnixStream::pair().map_err(broken)?;
        stream.set_nonblocking(true).map_err(broken)?;
        let mut client = Client::new(stream, peer, now);
        client.ended = true;
        self.clients.push(client);
        std::thread::Builder::new()
            .name("answer".into())
            .spawn(move || {
                let mut line = String::new();
                let read = BufReader::new(answer).read_line(&mut line);
                if read.is_ok()
                    && let Some(why) = not_answered(&line)
                {
                    tell_not_answered(id, account, why);
                }
            })
            .map_err(broken)?;
        let request = Request::AnswerAsk { id, yes: true, password: None, ask: true };
        self.take(self.clients.len() - 1, request, now);
        Ok(())
    }
}

/// The asks of `waited` that are not among `waiting`, each once.
fn settled(mut waited: Vec<u64>, waiting: &[u64]) -> Vec<u64> {
    waited.sort_unstable();
    waited.dedup();
    waited.retain(|id| !waiting.contains(id));
    waited
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(key: &str, action: &str) -> notifications::Answer {
        notifications::Answer {
            id: 9,
            key: Some(key.into()),
            action: Some(action.into()),
            account: Some(1000),
            session: Some(41),
            ..notifications::Answer::default()
        }
    }

    #[test]
    fn an_ask_reaches_the_managers_alone_with_allow_and_not_now() {
        let send = ask_notice(3, vec![1000], "sam asks for 30 more minutes", "Today.");
        assert_eq!((send.app.as_deref(), send.key.as_deref()), (Some("Family"), Some("ask/3")));
        assert_eq!(send.to, [1000]);
        let labels: Vec<_> = send.actions.iter().map(|a| a.label.as_str()).collect();
        assert_eq!(labels, ["Allow", "Not now"]);
        // A press on the notification itself answers nothing.
        assert_eq!(send.open, None);
        assert!(send.actions.iter().all(|action| action.does.is_none()));
    }

    #[test]
    fn a_press_that_answers_nothing_can_be_pressed_again() {
        let first = ask_notice(3, vec![1000, 1001], "sam asks for 30 more minutes", "Today.");
        let ask = ask_notice(3, vec![1000], "sam asks for 30 more minutes", "Today.");
        let again = once_more(ask, "The password is wrong.");
        assert_eq!((&again.key, &again.actions), (&first.key, &first.actions));
        assert_eq!((again.title, again.to), (first.title, vec![1000]));
        let lines: Vec<_> = again.body.lines().collect();
        assert_eq!(lines, ["Not answered yet. The password is wrong.", &*first.body]);
    }

    #[test]
    fn only_allow_on_an_ask_in_a_session_is_a_press() {
        let press = Pressed { ask: 3, account: 1000, session: 41 };
        assert_eq!(pressed_of(&answer("ask/3", "allow")), Some(press));
        assert_eq!(pressed_of(&answer("ask/3", "later")), None);
        assert_eq!(pressed_of(&answer("ask/", "allow")), None);
        assert_eq!(pressed_of(&answer("asks/3", "allow")), None);
        let nowhere = notifications::Answer { session: None, ..answer("ask/3", "allow") };
        assert_eq!(pressed_of(&nowhere), None);
        let no_one = notifications::Answer { account: None, ..answer("ask/3", "allow") };
        assert_eq!(pressed_of(&no_one), None);
    }

    #[test]
    fn an_ask_that_waits_no_more_is_withdrawn_once() {
        assert_eq!(settled(vec![1, 2, 3, 2, 1], &[3]), [1, 2]);
        assert_eq!(settled(vec![1, 2], &[1, 2, 3]), [0; 0]);
    }

    #[test]
    fn a_manager_is_told_when_their_press_answered_nothing() {
        assert_eq!(not_answered("ok said yes to ask 3\n"), None);
        let why = not_answered("no the session it was asked in ended\n").unwrap();
        assert_eq!(why, "The session it was asked in ended.");
        let needs = Answer::Done(request::NEEDS_PASSWORD.into()).encode();
        assert!(not_answered(&needs).is_some());
        // The connection ended with no answer.
        assert!(not_answered("").is_some());
    }

    #[test]
    fn a_thread_that_ends_is_seen_and_what_it_sent_before_is_taken() {
        let (wake, mut woken) = UnixStream::pair().unwrap();
        wake.set_nonblocking(true).unwrap();
        let (sender, pressed) = mpsc::sync_channel(PRESSED_MAX);
        let mut family = Family { listener: Some(Listener { pressed, wake }), ..Family::default() };
        let now = Instant::now();
        assert!(family.pressed(now).is_empty() && family.listener.is_some());
        let press = Pressed { ask: 3, account: 1000, session: 41 };
        sender.send(press).unwrap();
        woken.write_all(&[1]).unwrap();
        assert_eq!(family.pressed(now), [press]);
        drop((sender, woken));
        assert!(family.pressed(now).is_empty() && family.listener.is_none());
        assert_eq!(family.next, Some(now + RETRY));
    }
}
