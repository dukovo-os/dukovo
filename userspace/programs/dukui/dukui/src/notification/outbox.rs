// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a running app sends notifyd(8) (ADR 0212): a line of JSON for each
//! notification, from a thread of its own, so a notifyd that is slow or
//! not running never holds up a window.
//!
//! notifyd refuses a process that sends more than [`BURST`] in any
//! [`WINDOW`], so the thread waits for room. While it waits, a newer
//! notification of a key takes the older one's place, and past
//! [`MOST_WAITING`] the oldest is dropped.

use std::collections::VecDeque;
use std::fmt::Write as _;
use std::io;
#[cfg(any(target_os = "linux", target_os = "radix"))]
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
#[cfg(any(target_os = "linux", target_os = "radix"))]
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

#[cfg(any(target_os = "linux", target_os = "radix"))]
use sysapi::deadline::Deadline;

use super::{NotificationKey, Urgency};
use crate::log;

/// The socket notifyd answers on.
const SOCKET: &str = "/system/live/notify/socket";

/// The most characters notifyd keeps of a title and of a body.
const TITLE_MAX: usize = 120;
const BODY_MAX: usize = 1000;

/// What notifyd takes from one process: this many in this long.
const BURST: usize = 10;
const WINDOW: Duration = Duration::from_secs(10);

/// The most notifications waiting for notifyd to take them.
const MOST_WAITING: usize = 32;

/// How long notifyd has to take one notification.
#[cfg(any(target_os = "linux", target_os = "radix"))]
const ANSWER_TIME: Duration = Duration::from_secs(2);

/// One notification as notifyd takes it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Posting {
    pub(crate) key: Option<NotificationKey>,
    line: String,
}

impl Posting {
    /// The request for a notification that reads `title` and `body`.
    pub(crate) fn new(
        key: Option<NotificationKey>,
        title: &str,
        body: &str,
        urgency: Urgency,
    ) -> Posting {
        let urgency = match urgency {
            Urgency::Low => "low",
            Urgency::Normal => "normal",
            Urgency::TimeSensitive => "critical",
        };
        let line = format!(
            "{{\"ask\":\"send\",\"title\":{},\"body\":{},\"urgency\":\"{urgency}\"}}\n",
            quoted(title, TITLE_MAX),
            quoted(body, BODY_MAX),
        );
        Posting { key, line }
    }
}

/// `text`'s first `most` characters as a JSON string.
fn quoted(text: &str, most: usize) -> String {
    let mut out = String::from("\"");
    for character in text.chars().take(most) {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            control if control < ' ' => {
                // Writing to a `String` cannot fail.
                let _ = write!(out, "\\u{:04x}", u32::from(control));
            }
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

/// The notifications that wait, and when the last ones went.
#[derive(Default)]
struct Queue {
    waiting: VecDeque<Posting>,
    sent: VecDeque<Instant>,
    closed: bool,
}

impl Queue {
    fn push(&mut self, posting: Posting) {
        if posting.key.is_some()
            && let Some(same) = self.waiting.iter_mut().find(|waiting| waiting.key == posting.key)
        {
            *same = posting;
            return;
        }
        if self.waiting.len() == MOST_WAITING {
            self.waiting.pop_front();
            log::info(format_args!(
                "more than {MOST_WAITING} notifications wait for notifyd; the oldest is dropped"
            ));
        }
        self.waiting.push_back(posting);
    }

    /// The next to send at `now`, or how long until there is room for one;
    /// `None` when none waits.
    fn next(&mut self, now: Instant) -> Option<Result<Posting, Duration>> {
        while self.sent.front().is_some_and(|&at| now.saturating_duration_since(at) >= WINDOW) {
            self.sent.pop_front();
        }
        if self.waiting.is_empty() {
            return None;
        }
        if let Some(&oldest) = self.sent.front()
            && self.sent.len() >= BURST
        {
            return Some(Err((oldest + WINDOW).saturating_duration_since(now)));
        }
        self.sent.push_back(now);
        self.waiting.pop_front().map(Ok)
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
    thread: Option<JoinHandle<()>>,
}

impl Outbox {
    /// An outbox that sends to notifyd.
    pub(crate) fn to_notifyd() -> Outbox {
        Outbox::to(PathBuf::from(SOCKET))
    }

    pub(crate) fn to(socket: PathBuf) -> Outbox {
        let shared = Shared::default();
        let of_thread = Arc::clone(&shared);
        let thread = thread::Builder::new()
            .name("notifications".into())
            .spawn(move || run(&of_thread, &socket))
            .inspect_err(|error| {
                log::bug(format_args!("no thread sends notifications: {error}"));
            })
            .ok();
        Outbox { shared, thread }
    }

    /// Sends `posting` when there is room for it.
    pub(crate) fn post(&self, posting: Posting) {
        let (queue, woken) = &*self.shared;
        lock(queue).push(posting);
        woken.notify_one();
    }
}

impl Drop for Outbox {
    /// An app that quits sends what there is room for, and no more.
    fn drop(&mut self) {
        let (queue, woken) = &*self.shared;
        lock(queue).closed = true;
        woken.notify_one();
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
            Some(Ok(posting)) => {
                drop(held);
                if let Err(error) = send(socket, &posting.line) {
                    log::info(format_args!("notifyd did not take a notification: {error}"));
                }
                held = lock(queue);
            }
            _ if held.closed => return,
            Some(Err(wait)) => {
                held = woken.wait_timeout(held, wait).unwrap_or_else(PoisonError::into_inner).0;
            }
            None => held = woken.wait(held).unwrap_or_else(PoisonError::into_inner),
        }
    }
}

/// Sends one request and reads notifyd's answer: the number it gave, or
/// why it refused.
#[cfg(any(target_os = "linux", target_os = "radix"))]
fn send(socket: &Path, line: &str) -> io::Result<()> {
    let stream = UnixStream::connect(socket)?;
    let mut notifyd = Deadline::new(&stream, ANSWER_TIME)?;
    notifyd.write_all(line.as_bytes())?;
    let mut answer = String::new();
    BufReader::new(notifyd.take(4096)).read_line(&mut answer)?;
    if answer.starts_with("{\"id\"") {
        Ok(())
    } else {
        Err(io::Error::other(format!("it answered {:?}", answer.trim_end())))
    }
}

/// Sends nothing: only Dukovo has a notifyd.
#[cfg(not(any(target_os = "linux", target_os = "radix")))]
fn send(_socket: &Path, _line: &str) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

/// The line the next connection to `listener` sends, which is answered as
/// notifyd answers, waiting no longer than 10 s for it.
#[cfg(test)]
#[expect(clippy::disallowed_methods, reason = "a test runs on Linux, whose sockets take a limit")]
pub(crate) fn line_taken(listener: &std::os::unix::net::UnixListener) -> String {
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
    let mut reader = BufReader::new(stream.try_clone().expect("the test's socket"));
    reader.read_line(&mut line).expect("a request");
    stream.write_all(b"{\"id\":1}\n").expect("the answer");
    line
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixListener;
    use std::time::{Duration, Instant};

    use super::{BURST, MOST_WAITING, Outbox, Posting, Queue, WINDOW, line_taken, quoted};
    use crate::notification::{NotificationKey, Urgency};

    fn posting(key: Option<&str>, title: &str) -> Posting {
        Posting::new(key.map(NotificationKey::from), title, "", Urgency::Normal)
    }

    #[test]
    fn text_is_cut_and_reads_back_from_its_json() {
        let text = "a \"quoted\" \\ line\nand\ta bell\u{7}, é";
        let read: String = serde_json::from_str(&quoted(text, 100)).unwrap();
        assert_eq!(read, text);
        assert_eq!(quoted("éééé", 2), "\"éé\"");
    }

    #[test]
    fn a_newer_notification_of_a_key_takes_the_waiting_one_s_place() {
        let mut queue = Queue::default();
        queue.push(posting(Some("a"), "first"));
        queue.push(posting(Some("b"), "second"));
        queue.push(posting(Some("a"), "third"));
        let titles: Vec<_> = queue.waiting.iter().map(|waiting| waiting.line.clone()).collect();
        assert_eq!(titles.len(), 2);
        assert!(titles[0].contains("third") && titles[1].contains("second"), "{titles:?}");
    }

    #[test]
    fn a_flood_waits_for_room_and_never_grows_past_its_ceiling() {
        let mut queue = Queue::default();
        for number in 0..MOST_WAITING + 5 {
            queue.push(posting(None, &number.to_string()));
        }
        assert_eq!(queue.waiting.len(), MOST_WAITING);
        let start = Instant::now();
        for _ in 0..BURST {
            assert!(matches!(queue.next(start), Some(Ok(_))));
        }
        let later = start + Duration::from_secs(4);
        assert_eq!(queue.next(later), Some(Err(WINDOW - Duration::from_secs(4))));
        assert!(matches!(queue.next(start + WINDOW), Some(Ok(_))));
    }

    #[test]
    fn a_notification_reaches_the_socket_as_one_line() {
        let folder = std::env::temp_dir().join(format!("dukui-notify-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let socket = folder.join("socket");
        let _ = std::fs::remove_file(&socket);
        let listener = UnixListener::bind(&socket).unwrap();
        let outbox = Outbox::to(socket);
        outbox.post(Posting::new(None, "Done", "All of it", Urgency::TimeSensitive));
        let line = line_taken(&listener);
        assert_eq!(
            line,
            "{\"ask\":\"send\",\"title\":\"Done\",\"body\":\"All of it\",\"urgency\":\"critical\"}\n"
        );
        drop(outbox);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
