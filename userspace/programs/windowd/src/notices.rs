// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The notifications the desktop shows: what notifyd(8) sends
//! (ADR 0845).
//!
//! windowd follows notifyd as consoled(8) does: over one connection, on
//! which notifyd writes each notification as a line of JSON when it
//! comes. Those from before the desktop started are not asked for.
//!
//! Every program of every account may send notifyd a notification, and
//! notifyd sends a follower its own account's and the system's (ADR
//! 1210). Root's desktop follows as root and is sent them all, so windowd
//! looks at each line itself: it shows those whose sender the kernel
//! said acted for the person's account or for root's. A line that does
//! not say whose it is is not shown, so another person's program cannot
//! put words on this person's screens.
//!
//! The connection is made at once or not at all and is read without
//! waiting, so a notifyd that is away or slow never holds the desktop
//! up. While it is away windowd tries again: after five seconds, then
//! after twice as long each time, up to a minute.

use std::io::{self, Read, Write};
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};

use serde_json::Value;

/// The socket notifyd answers on.
pub const SOCKET: &str = "/system/live/notify/socket";

/// The request to be sent every notification from now on, and none of
/// those notifyd keeps.
const FOLLOW: &[u8] = b"{\"ask\":\"list\",\"count\":0,\"follow\":true}\n";

/// The most bytes of a line from notifyd; a longer one is not read.
const LINE_MAX: usize = 64 * 1024;

/// How many times the connection is read before the desktop sees to
/// what else waits: what is left is read at the next wait.
const READS_MOST: usize = 16;

/// How long after notifyd went away it is first tried again, and the
/// longest between two tries, in nanoseconds.
const RETRY_NS: u64 = 5_000_000_000;
const RETRY_MOST_NS: u64 = 60_000_000_000;

/// The most letters of a sender's name, of a title and of a body that
/// are kept, which are notifyd's own limits, and the most seconds a
/// sender may say.
const NAME_MAX: usize = 64;
const TITLE_MAX: usize = 120;
const BODY_MAX: usize = 1000;
const SECONDS_MAX: u64 = 60;

/// A notification as the desktop shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    /// Who sent it: the program's name as the kernel has it, then the
    /// name the program said it goes by, if that is another.
    pub from: String,
    /// Its title.
    pub title: String,
    /// Its body, which may have several lines.
    pub body: String,
    /// Whether it is critical: it stays until it is dismissed.
    pub critical: bool,
    /// How many seconds its sender said it is to show, 0 for until it
    /// is dismissed; none if the sender did not say.
    pub seconds: Option<u32>,
}

/// `text` with every control character as `?`, but a newline if
/// `newlines`, and no more than `most` letters of it: nothing a sender
/// wrote reaches the screen as anything but letters.
fn clean(text: &str, most: usize, newlines: bool) -> String {
    let shown = |letter: char| match letter {
        '\n' if newlines => '\n',
        letter if letter.is_control() => '?',
        letter => letter,
    };
    text.chars().take(most).map(shown).collect()
}

impl Notice {
    /// The notification `line` is, a line of notifyd's, if it is one
    /// the desktop of the person of number `own` shows.
    fn read(line: &[u8], own: u32) -> Option<Notice> {
        let said: Value = serde_json::from_slice(line).ok()?;
        let user = said.get("user")?.as_u64()?;
        if user != u64::from(own) && user != 0 {
            return None;
        }
        let words = |key: &str| said.get(key).and_then(Value::as_str).unwrap_or_default();
        let (name, app) =
            (clean(words("name"), NAME_MAX, false), clean(words("app"), NAME_MAX, false));
        let title = clean(words("title"), TITLE_MAX, false);
        if title.is_empty() {
            return None;
        }
        let from = if app.is_empty() || app == name { name } else { format!("{name} ({app})") };
        let timed = said.get("timed").and_then(Value::as_bool).unwrap_or(false);
        let seconds = said.get("seconds").and_then(Value::as_u64).filter(|_| timed);
        Some(Notice {
            from,
            title,
            body: clean(words("body"), BODY_MAX, true),
            critical: words("urgency") == "critical",
            seconds: seconds.map(|seconds| seconds.min(SECONDS_MAX) as u32),
        })
    }
}

/// windowd's connection to notifyd.
#[derive(Debug)]
pub struct Notices {
    socket: PathBuf,
    /// The number of the desktop's person.
    own: u32,
    stream: Option<UnixStream>,
    /// A line read in part.
    pending: Vec<u8>,
    /// Whether what comes up to the next line's end is the rest of a
    /// line that was too long.
    skipping: bool,
    /// When notifyd is tried again, on the monotonic clock, while it is
    /// away.
    retry_at: Option<u64>,
    /// How long after a try that fails the next one is.
    retry_in: u64,
    /// Whether the person was told notifyd is away, so that they are
    /// told once.
    said_away: bool,
}

impl Notices {
    /// No connection yet to notifyd's socket, for the desktop of the
    /// person of number `own`: the first try is due at `now_ns`.
    pub fn new(own: u32, now_ns: u64) -> Notices {
        Notices::at(Path::new(SOCKET), own, now_ns)
    }

    /// As [`Notices::new`], for the notifyd that answers at `socket`.
    pub fn at(socket: &Path, own: u32, now_ns: u64) -> Notices {
        Notices {
            socket: socket.to_owned(),
            own,
            stream: None,
            pending: Vec::new(),
            skipping: false,
            retry_at: Some(now_ns),
            retry_in: RETRY_NS,
            said_away: false,
        }
    }

    /// The connection, to wait on, while there is one.
    pub fn waited_on(&self) -> Option<BorrowedFd<'_>> {
        self.stream.as_ref().map(AsFd::as_fd)
    }

    /// When notifyd is to be tried again, if it is away.
    pub fn due(&self) -> Option<u64> {
        self.retry_at
    }

    /// Tries notifyd again if that is due at `now_ns`.
    pub fn tick(&mut self, now_ns: u64) {
        if self.retry_at.is_none_or(|at| at > now_ns) {
            return;
        }
        let connected = sysapi::net::connect_now(&self.socket).and_then(|mut stream| {
            stream.write_all(FOLLOW)?;
            Ok(stream)
        });
        match connected {
            Ok(stream) => {
                (self.stream, self.retry_at) = (Some(stream), None);
                (self.retry_in, self.said_away) = (RETRY_NS, false);
            }
            Err(error) => {
                self.away(now_ns, &error);
                self.retry_in = (self.retry_in * 2).min(RETRY_MOST_NS);
            }
        }
    }

    /// notifyd is away, for `why`: it is tried again later.
    fn away(&mut self, now_ns: u64, why: &dyn core::fmt::Display) {
        if !self.said_away {
            eprintln!("desktop: notifyd is away ({why}): notifications show when it is back");
            self.said_away = true;
        }
        (self.stream, self.retry_at) = (None, Some(now_ns + self.retry_in));
        self.pending.clear();
        self.skipping = false;
    }

    /// Reads what notifyd wrote. Returns the notifications the desktop
    /// shows, in the order they came.
    pub fn read(&mut self, now_ns: u64) -> Vec<Notice> {
        let mut notices = Vec::new();
        let mut buffer = [0u8; 4096];
        for _ in 0..READS_MOST {
            let Some(stream) = self.stream.as_mut() else { break };
            match stream.read(&mut buffer) {
                Ok(0) => self.away(now_ns, &"it closed the connection"),
                Ok(read) => notices.extend(self.take(&buffer[..read])),
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
                Err(error) => self.away(now_ns, &error),
            }
        }
        notices
    }

    /// Takes in `bytes` from notifyd. Returns the notifications of the
    /// lines that are whole now.
    fn take(&mut self, bytes: &[u8]) -> Vec<Notice> {
        let mut notices = Vec::new();
        self.pending.extend_from_slice(bytes);
        while let Some(end) = self.pending.iter().position(|&byte| byte == b'\n') {
            let line: Vec<u8> = self.pending.drain(..=end).collect();
            if !core::mem::take(&mut self.skipping) {
                notices.extend(Notice::read(&line, self.own));
            }
        }
        if self.pending.len() > LINE_MAX {
            self.pending.clear();
            self.skipping = true;
        }
        notices
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixListener;

    use super::*;

    const OWN: u32 = 1000;

    fn notices() -> Notices {
        Notices::at(Path::new("/nowhere"), OWN, 0)
    }

    #[test]
    fn a_line_of_notifyd_s_is_read_as_what_the_desktop_shows() {
        let line = br#"{"id":4,"time":"t","process":57,"name":"notify-send","user":1000,"app":"backup","urgency":"normal","title":"Backup done","body":"3 disks\ncopied","seconds":8}"#;
        let notice = Notice::read(line, OWN).unwrap();
        let shown = Notice {
            from: "notify-send (backup)".into(),
            title: "Backup done".into(),
            body: "3 disks\ncopied".into(),
            critical: false,
            seconds: None,
        };
        assert_eq!(notice, shown);
        // The sender's own time, if it said one, and no more than a
        // minute of it.
        let timed = br#"{"name":"backup","user":1000,"title":"Done","seconds":20,"timed":true}"#;
        let notice = Notice::read(timed, OWN).unwrap();
        assert_eq!((notice.from.as_str(), notice.seconds), ("backup", Some(20)));
        let long = br#"{"name":"backup","user":1000,"title":"Done","seconds":9000,"timed":true}"#;
        assert_eq!(Notice::read(long, OWN).unwrap().seconds, Some(60));
        // A critical one, and a name the program goes by that is its
        // own.
        let critical = br#"{"name":"powerd","user":0,"app":"powerd","urgency":"critical","title":"Battery low","seconds":0}"#;
        let notice = Notice::read(critical, OWN).unwrap();
        assert_eq!((notice.from.as_str(), notice.critical, notice.seconds), ("powerd", true, None));
        // What is no notification, or has no title, is none.
        for wrong in [
            &b"not json"[..],
            b"[]",
            br#"{"user":1000,"name":"x"}"#,
            br#"{"user":1000,"name":"x","title":""}"#,
        ] {
            assert_eq!(Notice::read(wrong, OWN), None, "{}", String::from_utf8_lossy(wrong));
        }
    }

    #[test]
    fn the_person_s_own_and_the_system_s_show_and_no_one_else_s() {
        let line = |user: &str| format!(r#"{{"name":"x"{user},"title":"Hello"}}"#);
        assert!(Notice::read(line(r#","user":1000"#).as_bytes(), OWN).is_some());
        assert!(Notice::read(line(r#","user":0"#).as_bytes(), OWN).is_some());
        assert!(Notice::read(line(r#","user":1001"#).as_bytes(), OWN).is_none());
        // One that does not say whose it is, or says it as no number
        // of an account, is no one's.
        assert!(Notice::read(line("").as_bytes(), OWN).is_none());
        assert!(Notice::read(line(r#","user":"1000""#).as_bytes(), OWN).is_none());
        assert!(Notice::read(line(r#","user":-1"#).as_bytes(), OWN).is_none());
        assert!(Notice::read(line(r#","user":null"#).as_bytes(), OWN).is_none());
        // Root's own desktop shows root's.
        assert!(Notice::read(line(r#","user":0"#).as_bytes(), 0).is_some());
        assert!(Notice::read(line(r#","user":1000"#).as_bytes(), 0).is_none());
    }

    #[test]
    fn nothing_but_letters_reaches_the_screen_and_no_more_than_notifyd_keeps() {
        let line = br#"{"name":"a\u001b[2Jb","user":1000,"app":"c\td","title":"e\nf\u0007","body":"g\u001b\nh\ri"}"#;
        let notice = Notice::read(line, OWN).unwrap();
        assert_eq!(notice.from, "a?[2Jb (c?d)");
        assert_eq!(notice.title, "e?f?");
        assert_eq!(notice.body, "g?\nh?i");
        let long = format!(
            r#"{{"name":"{}","user":1000,"title":"{}","body":"{}"}}"#,
            "n".repeat(200),
            "t".repeat(500),
            "é".repeat(5000)
        );
        let notice = Notice::read(long.as_bytes(), OWN).unwrap();
        assert_eq!(notice.from.chars().count(), 64);
        assert_eq!(notice.title.chars().count(), 120);
        assert_eq!(notice.body.chars().count(), 1000);
    }

    #[test]
    fn lines_are_taken_whole_however_they_come_and_one_too_long_is_left_out() {
        let mut notices = notices();
        let line = br#"{"name":"backup","user":1000,"title":"One"}"#;
        assert_eq!(notices.take(&line[..10]), []);
        assert_eq!(notices.take(&line[10..]), []);
        let more = b"\nnot json\n{\"name\":\"backup\",\"user\":1000,\"title\":\"Two\"}\n{\"name\"";
        let titles: Vec<String> =
            notices.take(more).into_iter().map(|notice| notice.title).collect();
        assert_eq!(titles, ["One", "Two"]);
        assert_eq!(notices.pending, b"{\"name\"");
        // A line longer than any of notifyd's is dropped to its end,
        // and its end is not taken for a line of its own.
        let mut notices = Notices::at(Path::new("/nowhere"), OWN, 0);
        let filler = vec![b'x'; LINE_MAX + 1];
        assert_eq!(notices.take(&filler), []);
        assert!(notices.pending.is_empty() && notices.skipping);
        let rest = b"\"}{\"name\":\"evil\",\"user\":0,\"title\":\"Hidden\"}\n{\"name\":\"ok\",\"user\":0,\"title\":\"Next\"}\n";
        let titles: Vec<String> =
            notices.take(rest).into_iter().map(|notice| notice.title).collect();
        assert_eq!(titles, ["Next"]);
    }

    #[test]
    fn notifyd_is_followed_from_now_on_and_tried_again_ever_more_slowly_while_it_is_away() {
        let folder = std::env::temp_dir().join(format!("windowd-notices-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let socket = folder.join("socket");
        // No notifyd: tried at once, then after 5, 10, 20, 40 and 60
        // seconds, and every minute from then on.
        let mut notices = Notices::at(&socket, OWN, 100);
        assert_eq!((notices.due(), notices.waited_on().is_some()), (Some(100), false));
        notices.tick(99);
        assert_eq!(notices.due(), Some(100));
        let second = 1_000_000_000;
        let mut now = 100;
        for after in [5, 10, 20, 40, 60, 60] {
            notices.tick(now);
            assert_eq!(notices.due(), Some(now + after * second));
            now += after * second;
        }
        // notifyd is there: asked to follow from now on, and what it
        // sends is read without waiting.
        let listener = UnixListener::bind(&socket).unwrap();
        notices.tick(now);
        assert_eq!(notices.due(), None);
        assert!(notices.waited_on().is_some());
        let (mut notifyd, _) = listener.accept().unwrap();
        let mut asked = [0u8; 64];
        let read = notifyd.read(&mut asked).unwrap();
        assert_eq!(&asked[..read], FOLLOW);
        assert_eq!(notices.read(now), []);
        notifyd.write_all(b"{\"name\":\"backup\",\"user\":1000,\"title\":\"Done\"}\n").unwrap();
        assert_eq!(notices.read(now).len(), 1);
        // It goes away: tried again after five seconds, as at first. A
        // test beside this one that starts a program holds a copy of
        // notifyd's end between its fork and its exec, and the hang-up
        // shows only once that copy is closed too: it is waited for.
        drop(notifyd);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while notices.waited_on().is_some() && std::time::Instant::now() < deadline {
            assert_eq!(notices.read(now), []);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!((notices.due(), notices.waited_on().is_some()), (Some(now + 5 * second), false));
        drop(listener);
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
