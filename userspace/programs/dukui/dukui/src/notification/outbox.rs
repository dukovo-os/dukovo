// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a running app and notifyd(8) say to each other (ADR 1205), from
//! threads of their own, so a notifyd that is slow or not running never
//! holds up a window.
//!
//! One thread sends. notifyd refuses a process that sends more than
//! [`BURST`] in any [`WINDOW`], so it waits for room. While it waits, a
//! newer notification of a key takes the older one's place, a withdrawal
//! takes it out, and past [`MOST_WAITING`] the oldest is dropped. Another
//! keeps a connection open for the person's answers, from the time the app
//! has a use for them, and opens it again when notifyd was away.

use std::cell::Cell;
use std::collections::VecDeque;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime};

use dukui_platform::Waker;
use notifications::{
    Action, BODY_MAX, BURST, Kind, LABEL_MAX, PICTURE_MAX, Picture, Progress, Repeat, Request,
    SOCKET, Send, TITLE_MAX, Urgency as WireUrgency, WINDOW, When,
};
#[cfg(any(target_os = "linux", target_os = "radix"))]
use notifications::{Client, Told};

use super::{Notice, NotificationPicture, NotifyAt, Recurrence, Urgency};
use crate::image::pictures::Reader;
use crate::{Error, Text, log};

/// The most notifications waiting for notifyd to take them, and the most of
/// what it told that waits for the app.
const MOST_WAITING: usize = 32;

/// How long notifyd has to take one notification.
#[cfg(any(target_os = "linux", target_os = "radix"))]
const ANSWER_TIME: Duration = Duration::from_secs(2);

/// How long the listener waits for a line before it looks whether the app
/// is quitting.
const LISTEN_STEP: Duration = Duration::from_millis(200);

/// The longest the listener waits before it knocks again where notifyd does
/// not answer.
const LONGEST_AWAY: Duration = Duration::from_secs(5);

/// What the app hears from notifyd, or of a notification it did not take.
#[derive(Debug, PartialEq)]
pub(crate) enum Heard {
    /// The person answered one. With a press comes the token by which a window
    /// of the app's comes in front.
    Answer {
        key: Option<String>,
        action: Option<String>,
        activation: Option<String>,
        reply: Option<String>,
    },
    /// One is gone.
    Closed(Option<String>),
    /// One, or its picture, was not taken.
    Refused(Option<String>, Error),
}

/// The words of a notification, in the person's language.
pub(crate) struct Words<'a> {
    pub(crate) text: &'a dyn Fn(&Text) -> String,
    /// The line that names who asked, for a client's or a page's.
    pub(crate) asked: Option<String>,
}

/// One notification as notifyd takes it.
pub(crate) struct Posting {
    pub(crate) send: Send,
    /// Reads its picture's file.
    picture: Option<Reader>,
}

impl Posting {
    /// The request for `notice`, which notifyd keeps by `key`.
    pub(crate) fn new(
        key: Option<String>,
        notice: &Notice,
        words: &Words<'_>,
        read: impl FnOnce(&NotificationPicture) -> Reader,
    ) -> Posting {
        let text = words.text;
        let cut = |text: &str, most: usize| text.chars().take(most).collect::<String>();
        // Whoever asked may have chosen the words: the line goes before
        // them, where neither their length, which is cut at its end, nor the
        // few lines a banner shows can hide it.
        let said = notice.body.as_ref().map(text);
        let body = [words.asked.clone(), said].into_iter().flatten().collect::<Vec<_>>();
        let label = |label: &Text| cut(&text(label), LABEL_MAX);
        let send = Send {
            title: cut(&text(&notice.title), TITLE_MAX),
            body: cut(&body.join("\n"), BODY_MAX),
            urgency: Some(match notice.urgency {
                Urgency::Low => WireUrgency::Low,
                Urgency::Normal => WireUrgency::Normal,
                Urgency::TimeSensitive => WireUrgency::Critical,
            }),
            key,
            thread: notice.thread.as_ref().map(super::NotificationKey::wire),
            kind: notice.kind.clone(),
            actions: notice
                .buttons
                .iter()
                .map(|button| Action {
                    id: button.id.clone(),
                    label: label(&button.label),
                    does: None,
                })
                .collect(),
            open: notice.default_action.as_ref().map(|_| OPEN.to_owned()),
            reply: notice.reply.as_ref().map(|_| {
                let words = notice.reply_label.clone();
                label(&words.unwrap_or_else(|| Text::message("dukui-notification-reply")))
            }),
            progress: notice.progress.map(|fraction| match fraction {
                // The fraction is from 0 to 1.
                #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                Some(fraction) => Progress::Percent((fraction * 100.0).round() as u8),
                None => Progress::Unknown,
            }),
            at: when(notice.at),
            repeat: notice.repeat.as_ref().map(repeat),
            ..Send::default()
        };
        Posting { send, picture: notice.image.as_ref().map(read) }
    }

    /// Why notifyd would refuse it, if it would.
    pub(crate) fn check(&self) -> Result<(), Error> {
        self.send.check().map_err(|why| Error::new(NOT_SHOWN, why))
    }

    /// The bytes of its picture, which `send` then names; an error for one
    /// that is no picture notifyd takes, and the notification goes without.
    fn read_picture(&mut self) -> Result<Vec<u8>, Error> {
        let Some(read) = self.picture.take() else { return Ok(Vec::new()) };
        let refused = |why: &str| Error::new("The notification's picture is not shown", why);
        let bytes = read().map_err(|_| refused("its file cannot be read, or it is no file"))?;
        let length = u32::try_from(bytes.len()).unwrap_or(u32::MAX);
        if length == 0 || length > PICTURE_MAX {
            return Err(refused(&format!("a picture has 1 to {PICTURE_MAX} bytes")));
        }
        let kind = Kind::of(&bytes).ok_or_else(|| refused("it is neither PNG nor JPEG"))?;
        self.send.picture = Some(Picture { kind, bytes: length });
        Ok(bytes)
    }
}

/// What a press on the notification itself is called, which no command ID
/// is, since each holds a dot.
pub(crate) const OPEN: &str = "open";

/// What an app is told of one notifyd does not take.
const NOT_SHOWN: &str = "The notification is not shown";

fn when(at: NotifyAt) -> Option<When> {
    match at {
        NotifyAt::Now => None,
        NotifyAt::Instant(instant) => {
            let since = instant.to_system().duration_since(SystemTime::UNIX_EPOCH);
            // A time before 1970 is past: it shows at once.
            Some(When::Instant(
                since.map_or(0, |since| i64::try_from(since.as_secs()).unwrap_or(i64::MAX)),
            ))
        }
        NotifyAt::Local(date, time) => {
            let seconds = time.seconds();
            let (hour, minute) = (seconds / 3600, seconds / 60 % 60);
            Some(When::Local(format!("{date}T{hour:02}:{minute:02}")))
        }
    }
}

fn repeat(recurrence: &Recurrence) -> Repeat {
    match recurrence {
        Recurrence::Daily => Repeat::Daily,
        Recurrence::Weekly(days) => {
            Repeat::Weekly(days.iter().map(|day| day.days_from_monday() + 1).collect())
        }
        Recurrence::Monthly => Repeat::Monthly,
        Recurrence::Yearly => Repeat::Yearly,
        Recurrence::Every(span) => Repeat::Every(u32::try_from(span.as_secs()).unwrap_or(u32::MAX)),
    }
}

/// What waits, when the last ones went, and what came.
#[derive(Default)]
struct Queue {
    waiting: VecDeque<Posting>,
    /// The keys to withdraw, which do not count against the burst.
    withdrawn: VecDeque<String>,
    sent: VecDeque<Instant>,
    heard: VecDeque<Heard>,
    waker: Option<Waker>,
    closed: bool,
}

/// What the sender does next.
enum Next {
    Post(Box<Posting>),
    Withdraw(String),
    /// Nothing until there is room, in this long.
    Room(Duration),
}

impl Queue {
    fn push(&mut self, posting: Posting) {
        let key = &posting.send.key;
        if key.is_some() {
            self.withdrawn.retain(|withdrawn| Some(withdrawn) != key.as_ref());
            if let Some(same) = self.waiting.iter_mut().find(|waiting| &waiting.send.key == key) {
                *same = posting;
                return;
            }
        }
        if self.waiting.len() == MOST_WAITING {
            self.waiting.pop_front();
            log::info(format_args!(
                "more than {MOST_WAITING} notifications wait for notifyd; the oldest is dropped"
            ));
        }
        self.waiting.push_back(posting);
    }

    fn withdraw(&mut self, key: String) {
        self.waiting.retain(|waiting| waiting.send.key.as_ref() != Some(&key));
        if self.withdrawn.len() == MOST_WAITING {
            self.withdrawn.pop_front();
        }
        self.withdrawn.push_back(key);
    }

    /// What to send at `now`; `None` when nothing waits.
    fn next(&mut self, now: Instant) -> Option<Next> {
        if let Some(key) = self.withdrawn.pop_front() {
            return Some(Next::Withdraw(key));
        }
        while self.sent.front().is_some_and(|&at| now.saturating_duration_since(at) >= WINDOW) {
            self.sent.pop_front();
        }
        if self.waiting.is_empty() {
            return None;
        }
        if let Some(&oldest) = self.sent.front()
            && self.sent.len() >= BURST
        {
            return Some(Next::Room((oldest + WINDOW).saturating_duration_since(now)));
        }
        self.sent.push_back(now);
        self.waiting.pop_front().map(|posting| Next::Post(Box::new(posting)))
    }

    fn hear(&mut self, heard: Heard) {
        if self.heard.len() == MOST_WAITING {
            self.heard.pop_front();
        }
        self.heard.push_back(heard);
        if let Some(waker) = &self.waker {
            waker.wake();
        }
    }
}

type Shared = Arc<(Mutex<Queue>, Condvar)>;

fn lock(queue: &Mutex<Queue>) -> MutexGuard<'_, Queue> {
    // A queue is whole between any two calls, so a panic while it was held
    // leaves nothing half done.
    queue.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The app's way to notifyd.
pub(crate) struct Outbox {
    shared: Shared,
    socket: PathBuf,
    thread: Option<JoinHandle<()>>,
    listening: Cell<bool>,
}

impl Outbox {
    /// An outbox that sends to notifyd. An app in a sandbox has the apps'
    /// socket at the same path.
    pub(crate) fn to_notifyd() -> Outbox {
        Outbox::to(PathBuf::from(SOCKET))
    }

    pub(crate) fn to(socket: PathBuf) -> Outbox {
        let shared = Shared::default();
        let of_thread = Arc::clone(&shared);
        let to = socket.clone();
        let thread = thread::Builder::new()
            .name("notifications".into())
            .spawn(move || run(&of_thread, &to))
            .inspect_err(|error| {
                log::bug(format_args!("no thread sends notifications: {error}"));
            })
            .ok();
        Outbox { shared, socket, thread, listening: Cell::new(false) }
    }

    /// Has `waker` wake the app's loop when something is heard.
    pub(crate) fn wakes(&self, waker: Waker) {
        lock(&self.shared.0).waker = Some(waker);
    }

    /// Keeps a connection open for answers from now on.
    pub(crate) fn listen(&self) {
        if self.listening.replace(true) {
            return;
        }
        let shared = Arc::clone(&self.shared);
        let socket = self.socket.clone();
        // It is not joined: it ends by itself once the outbox is gone.
        if let Err(error) = thread::Builder::new()
            .name("notification answers".into())
            .spawn(move || listen(&shared, &socket))
        {
            log::bug(format_args!("no thread hears notifications' answers: {error}"));
        }
    }

    // Both threads wait on the one condition, so a wake is for all: the
    // listener must not take the sender's.

    /// Sends `posting` when there is room for it.
    pub(crate) fn post(&self, posting: Posting) {
        let (queue, woken) = &*self.shared;
        lock(queue).push(posting);
        woken.notify_all();
    }

    /// Takes back the notification of `key`.
    pub(crate) fn withdraw(&self, key: String) {
        let (queue, woken) = &*self.shared;
        lock(queue).withdraw(key);
        woken.notify_all();
    }

    /// What was heard since this was last asked.
    pub(crate) fn heard(&self) -> Vec<Heard> {
        lock(&self.shared.0).heard.drain(..).collect()
    }
}

impl Drop for Outbox {
    /// An app that quits sends what there is room for, and no more.
    fn drop(&mut self) {
        let (queue, woken) = &*self.shared;
        lock(queue).closed = true;
        woken.notify_all();
        if let Some(thread) = self.thread.take() {
            // The thread panics only on a defect, which its message told.
            let _ = thread.join();
        }
    }
}

fn run(shared: &Shared, socket: &Path) {
    let (queue, woken) = &**shared;
    let mut held = lock(queue);
    loop {
        match held.next(Instant::now()) {
            Some(Next::Post(mut posting)) => {
                drop(held);
                let key = posting.send.key.clone();
                let picture = posting.read_picture();
                let sent = posting.check().and_then(|()| {
                    let request = Request::Send(Box::new(std::mem::take(&mut posting.send)));
                    ask(socket, &request, picture.as_deref().unwrap_or_default())
                        .map_err(|error| Error::new(NOT_SHOWN, error))
                });
                held = lock(queue);
                for error in [picture.err(), sent.err()].into_iter().flatten() {
                    log::info(format_args!("{error}: {}", error.cause()));
                    held.hear(Heard::Refused(key.clone(), error));
                }
            }
            Some(Next::Withdraw(key)) => {
                drop(held);
                if let Err(error) = ask(socket, &Request::Withdraw { key }, &[]) {
                    log::info(format_args!("notifyd did not withdraw a notification: {error}"));
                }
                held = lock(queue);
            }
            _ if held.closed => return,
            Some(Next::Room(wait)) => {
                held = woken.wait_timeout(held, wait).unwrap_or_else(PoisonError::into_inner).0;
            }
            None => held = woken.wait(held).unwrap_or_else(PoisonError::into_inner),
        }
    }
}

/// Sends one request and reads notifyd's answer, an error if it refused.
#[cfg(any(target_os = "linux", target_os = "radix"))]
fn ask(socket: &Path, request: &Request, picture: &[u8]) -> io::Result<()> {
    let mut notifyd = Client::connect_to(socket)?;
    notifyd.ask(request, picture)?;
    match notifyd.read(Some(ANSWER_TIME))?.map(|heard| heard.told) {
        Some(Told::Id(_) | Told::Done) => Ok(()),
        Some(Told::Error(why)) => Err(io::Error::other(why)),
        Some(other) => Err(io::Error::other(format!("it answered {other:?}"))),
        None => Err(io::ErrorKind::TimedOut.into()),
    }
}

/// Hears the answers, over one connection after another, until the outbox
/// is gone.
fn listen(shared: &Shared, socket: &Path) {
    let (queue, woken) = &**shared;
    let mut wait = LISTEN_STEP;
    while !lock(queue).closed {
        let ended = hear(shared, socket, &mut wait);
        log::debug(format_args!("no connection for notifications' answers: {ended:?}"));
        let held = lock(queue);
        if held.closed {
            return;
        }
        // Woken early by the end, or by a posting, which is a good time to
        // knock again.
        drop(woken.wait_timeout(held, wait).unwrap_or_else(PoisonError::into_inner));
        wait = (wait * 2).min(LONGEST_AWAY);
    }
}

/// Hears the answers over one connection, until it ends or the outbox is
/// gone. An answer sets `wait`, the time before the next, back.
#[cfg(any(target_os = "linux", target_os = "radix"))]
fn hear(shared: &Shared, socket: &Path, wait: &mut Duration) -> io::Result<()> {
    let mut notifyd = Client::connect_to(socket)?;
    notifyd.ask(&Request::Answers, &[])?;
    let queue = &shared.0;
    while !lock(queue).closed {
        let Some(heard) = notifyd.read(Some(LISTEN_STEP))? else { continue };
        let heard = match heard.told {
            Told::Answer(answer) => Heard::Answer {
                key: answer.key,
                action: answer.action,
                activation: answer.activation,
                reply: answer.reply,
            },
            Told::Closed { key, .. } => Heard::Closed(key),
            Told::Error(why) => return Err(io::Error::other(why)),
            _ => continue,
        };
        *wait = LISTEN_STEP;
        lock(queue).hear(heard);
    }
    Ok(())
}

/// Sends nothing: only Dukovo has a notifyd.
#[cfg(not(any(target_os = "linux", target_os = "radix")))]
fn ask(_socket: &Path, _request: &Request, _picture: &[u8]) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

/// Hears nothing, as nothing is sent.
#[cfg(not(any(target_os = "linux", target_os = "radix")))]
fn hear(_shared: &Shared, _socket: &Path, _wait: &mut Duration) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

/// The line the next connection to `listener` sends, which is answered as
/// notifyd answers, waiting no longer than 10 s for it.
#[cfg(test)]
#[expect(clippy::disallowed_methods, reason = "a test runs on Linux, whose sockets take a limit")]
pub(crate) fn line_taken(listener: &std::os::unix::net::UnixListener) -> String {
    use std::io::{BufRead as _, Write as _};

    listener.set_nonblocking(true).expect("the test's socket");
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut stream = loop {
        match listener.accept() {
            Ok((stream, _)) => break stream,
            Err(error) => assert!(Instant::now() < deadline, "nothing connected: {error}"),
        }
        thread::sleep(Duration::from_millis(5));
    };
    stream.set_nonblocking(false).expect("the test's socket");
    stream.set_read_timeout(Some(Duration::from_secs(10))).expect("the test's socket");
    let mut line = String::new();
    let mut reader = std::io::BufReader::new(stream.try_clone().expect("the test's socket"));
    reader.read_line(&mut line).expect("a request");
    stream.write_all(b"{\"id\":1}\n").expect("the answer");
    line
}

#[cfg(test)]
#[path = "outbox_tests.rs"]
mod tests;
