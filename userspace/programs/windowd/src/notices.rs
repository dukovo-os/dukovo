// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The notifications windowd shows itself: what notifyd(8) sends
//! (ADR 0845).
//!
//! windowd follows notifyd as consoled(8) does: over one connection, on
//! which notifyd writes each notification as a line of JSON when it
//! comes. Those from before the desktop started are not asked for.
//! Whether windowd shows them or leaves them to desktopd(8) is the
//! banners' ([`crate::banners`]).
//!
//! Every program of every account may send notifyd a notification, and
//! notifyd sends a follower its own account's and the system's (ADR
//! 1210). Root's desktop follows as root and is sent them all, so windowd
//! looks at each line itself: it shows those whose sender the kernel
//! said acted for the person's account or for root's. A line that does
//! not say whose it is is not shown, so another person's program cannot
//! put words on this person's screens. What shows as a banner at all is
//! notifyd's to say, which knows the person's choices and do not disturb.
//!
//! The connection is made at once or not at all and is read without
//! waiting, so a notifyd that is away or slow never holds the desktop
//! up. While it is away windowd tries again: after a tenth of a second,
//! then after twice as long each time, up to a minute. A desktop that is up
//! before notifyd at the start finds it soon.

use std::io::{self, Read, Write};
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};

use notifications::{
    BODY_MAX, Item, Lines, List, NAME_MAX, Notification, ROOT, Request, SECONDS_MAX, SOCKET,
    TITLE_MAX, Told, Urgency, clean,
};

/// How many times the connection is read before the desktop sees to
/// what else waits: what is left is read at the next wait.
const READS_MOST: usize = 16;

/// How long after notifyd went away it is first tried again, and the
/// longest between two tries, in nanoseconds.
const RETRY_NS: u64 = 100_000_000;
const RETRY_MOST_NS: u64 = 60_000_000_000;

/// The most characters of who sent a notification: a program's name, and
/// the name it says it goes by in parentheses.
const FROM_MAX: usize = 2 * NAME_MAX + 3;

/// A notification as the desktop shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    /// notifyd's number for it, or none for one of windowd's own.
    pub id: Option<u64>,
    /// Who sent it: the app, or the program's name as the kernel has it,
    /// then the name the program said it goes by, if that is another.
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

impl Notice {
    /// What the desktop of the person of number `own` shows of `note`, if
    /// it shows as a banner there. notifyd cleans and cuts what a sender
    /// wrote, and it is done here too: nothing reaches the screen as
    /// anything but letters.
    fn of(note: &Notification, own: u32) -> Option<Notice> {
        let its = note.user.is_some_and(|user| user == own || user == ROOT);
        let title = clean(&note.title, TITLE_MAX, false);
        (its && note.banner && !title.is_empty()).then(|| Notice {
            id: Some(note.id),
            from: clean(&note.from(), FROM_MAX, false),
            title,
            body: clean(&note.body, BODY_MAX, true),
            critical: note.urgency == Urgency::Critical,
            seconds: note.timed.then_some(note.seconds.min(SECONDS_MAX)),
        })
    }
}

/// What notifyd told that the desktop acts on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum News {
    /// A notification came, or what takes the place of the one with its
    /// number.
    Came(Notice),
    /// Those of these numbers are gone.
    Gone(Vec<u64>),
}

impl News {
    /// What the line `line` of notifyd's tells the desktop of the person
    /// of number `own`, if anything.
    fn read(line: &[u8], own: u32) -> Option<News> {
        match serde_json::from_slice(line) {
            Ok(Told::Notification(note)) => Notice::of(&note, own).map(News::Came),
            Ok(Told::Gone(ids)) => Some(News::Gone(ids)),
            Ok(_) => None,
            // A list has its notifications as they are.
            Err(_) => Notice::of(&serde_json::from_slice(line).ok()?, own).map(News::Came),
        }
    }
}

/// The line that asks for every notification from now on, and none of
/// those notifyd keeps.
fn follow() -> io::Result<String> {
    let list = Request::List(List { count: Some(0), follow: true });
    Ok(serde_json::to_string(&list)? + "\n")
}

/// windowd's connection to notifyd.
#[derive(Debug)]
pub struct Notices {
    socket: PathBuf,
    /// The number of the desktop's person.
    own: u32,
    stream: Option<UnixStream>,
    /// What came of a line that is not whole.
    lines: Lines,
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
            lines: Lines::default(),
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
            stream.write_all(follow()?.as_bytes())?;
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
        self.lines = Lines::default();
    }

    /// Reads what notifyd wrote. Returns what the desktop acts on, in the
    /// order it came.
    pub fn read(&mut self, now_ns: u64) -> Vec<News> {
        let mut news = Vec::new();
        let mut buffer = [0u8; 4096];
        for _ in 0..READS_MOST {
            let Some(stream) = self.stream.as_mut() else { break };
            match stream.read(&mut buffer) {
                Ok(0) => self.away(now_ns, &"it closed the connection"),
                Ok(read) => {
                    if let Err(error) = self.take(&buffer[..read], &mut news) {
                        self.away(now_ns, &error);
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
                Err(error) => self.away(now_ns, &error),
            }
        }
        news
    }

    /// Takes in `bytes` from notifyd, and adds to `news` what the lines
    /// say that are whole with them.
    ///
    /// # Errors
    ///
    /// When a line is longer than any of notifyd's.
    fn take(&mut self, bytes: &[u8], news: &mut Vec<News>) -> io::Result<()> {
        self.lines.push(bytes);
        while let Some(item) = self.lines.take_next()? {
            if let Item::Line(line) = item {
                news.extend(News::read(&line, self.own));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixListener;

    use super::*;

    const OWN: u32 = 1000;

    /// The notification that `line` has the desktop of `own` show.
    fn came(line: &str, own: u32) -> Option<Notice> {
        match News::read(line.as_bytes(), own)? {
            News::Came(notice) => Some(notice),
            News::Gone(ids) => panic!("{ids:?} are gone"),
        }
    }

    /// The titles of those that came.
    fn titles(news: &[News]) -> Vec<&str> {
        let titles = news.iter().map(|news| match news {
            News::Came(notice) => notice.title.as_str(),
            News::Gone(_) => "gone",
        });
        titles.collect()
    }

    #[test]
    fn a_line_of_notifyd_s_is_read_as_what_the_desktop_shows() {
        let line = r#"{"id":4,"time":"t","process":57,"name":"notify-send","user":1000,"app":"backup","urgency":"normal","title":"Backup done","body":"3 disks\ncopied","seconds":8,"banner":true}"#;
        let shown = Notice {
            id: Some(4),
            from: "notify-send (backup)".into(),
            title: "Backup done".into(),
            body: "3 disks\ncopied".into(),
            critical: false,
            seconds: None,
        };
        assert_eq!(came(line, OWN).as_ref(), Some(&shown));
        // As one that is told, and not listed.
        assert_eq!(came(&format!(r#"{{"notification":{line}}}"#), OWN), Some(shown));
        // The sender's own time, if it said one, and no more than a
        // minute of it.
        let timed = r#"{"name":"backup","user":1000,"title":"Done","seconds":20,"timed":true,"banner":true}"#;
        let notice = came(timed, OWN).unwrap();
        assert_eq!((notice.from.as_str(), notice.seconds), ("backup", Some(20)));
        let long = timed.replace("20", "9000");
        assert_eq!(came(&long, OWN).unwrap().seconds, Some(60));
        // A critical one, and a name the program goes by that is its
        // own. An app is called by its bundle.
        let critical = r#"{"name":"powerd","user":0,"app":"powerd","urgency":"critical","title":"Battery low","seconds":0,"banner":true}"#;
        let notice = came(critical, OWN).unwrap();
        assert_eq!((notice.from.as_str(), notice.critical, notice.seconds), ("powerd", true, None));
        let app =
            r#"{"name":"mail","bundle":"org.example.mail","user":1000,"title":"Hi","banner":true}"#;
        assert_eq!(came(app, OWN).unwrap().from, "org.example.mail");
        // What is no notification, or has no title, is none.
        for wrong in [
            "not json",
            "[]",
            r#""ready""#,
            r#"{"user":1000,"name":"x","banner":true}"#,
            r#"{"user":1000,"name":"x","title":"","banner":true}"#,
        ] {
            assert_eq!(News::read(wrong.as_bytes(), OWN), None, "{wrong}");
        }
        assert_eq!(News::read(br#"{"gone":[4,7]}"#, OWN), Some(News::Gone(vec![4, 7])));
    }

    #[test]
    fn what_notifyd_keeps_from_the_banners_does_not_show() {
        let line = r#"{"id":4,"name":"x","user":1000,"title":"Hello","banner":false}"#;
        assert_eq!(came(line, OWN), None);
        assert!(came(&line.replace("false", "true"), OWN).is_some());
    }

    #[test]
    fn the_person_s_own_and_the_system_s_show_and_no_one_else_s() {
        let shows = |user: &str, own: u32| {
            came(&format!(r#"{{"name":"x"{user},"title":"Hello","banner":true}}"#), own).is_some()
        };
        assert!(shows(r#","user":1000"#, OWN));
        assert!(shows(r#","user":0"#, OWN));
        assert!(!shows(r#","user":1001"#, OWN));
        // One that does not say whose it is, or says it as no number
        // of an account, is no one's.
        assert!(!shows("", OWN));
        assert!(!shows(r#","user":"1000""#, OWN));
        assert!(!shows(r#","user":-1"#, OWN));
        assert!(!shows(r#","user":null"#, OWN));
        // Root's own desktop shows root's.
        assert!(shows(r#","user":0"#, 0));
        assert!(!shows(r#","user":1000"#, 0));
    }

    #[test]
    fn nothing_but_letters_reaches_the_screen_and_no_more_than_notifyd_keeps() {
        let line = r#"{"name":"a\u001b[2Jb","user":1000,"app":"c\td","title":"e\nf\u0007","body":"g\u001b\nh\ri","banner":true}"#;
        let notice = came(line, OWN).unwrap();
        assert_eq!(notice.from, "a?[2Jb (c d)");
        assert_eq!(notice.title, "e f?");
        assert_eq!(notice.body, "g?\nhi");
        let long = format!(
            r#"{{"name":"{}","user":1000,"title":"{}","body":"{}","banner":true}}"#,
            "n".repeat(200),
            "t".repeat(500),
            "é".repeat(5000)
        );
        let notice = came(&long, OWN).unwrap();
        assert_eq!(notice.from.chars().count(), FROM_MAX);
        assert_eq!(notice.title.chars().count(), 120);
        assert_eq!(notice.body.chars().count(), 1000);
    }

    #[test]
    fn lines_are_taken_whole_however_they_come_and_one_too_long_ends_the_connection() {
        let mut notices = Notices::at(Path::new("/nowhere"), OWN, 0);
        let mut take = |bytes: &[u8]| {
            let mut news = Vec::new();
            notices.take(bytes, &mut news).map(|()| news)
        };
        let line = br#"{"name":"backup","user":1000,"title":"One","banner":true}"#;
        assert_eq!(take(&line[..10]).unwrap(), []);
        assert_eq!(take(&line[10..]).unwrap(), []);
        let more = b"\nnot json\n{\"name\":\"backup\",\"user\":1000,\"title\":\"Two\",\"banner\":true}\n{\"name\"";
        assert_eq!(titles(&take(more).unwrap()), ["One", "Two"]);
        // Nothing after a line longer than any of notifyd's can be told
        // apart.
        assert!(take(&vec![b'x'; notifications::LINE_MAX + 1]).is_err());
    }

    #[test]
    fn notifyd_is_followed_from_now_on_and_tried_again_ever_more_slowly_while_it_is_away() {
        let folder = std::env::temp_dir().join(format!("windowd-notices-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let socket = folder.join("socket");
        // No notifyd: tried at once, then after a tenth of a second, twice
        // as long after each try, and every minute in the end.
        let mut notices = Notices::at(&socket, OWN, 100);
        assert_eq!((notices.due(), notices.waited_on().is_some()), (Some(100), false));
        notices.tick(99);
        assert_eq!(notices.due(), Some(100));
        let tenth = 100_000_000;
        let mut now = 100;
        for after in [1, 2, 4, 8, 16, 32, 64, 128, 256, 512, 600, 600] {
            notices.tick(now);
            assert_eq!(notices.due(), Some(now + after * tenth));
            now += after * tenth;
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
        assert_eq!(&asked[..read], b"{\"ask\":\"list\",\"count\":0,\"follow\":true}\n");
        assert_eq!(notices.read(now), []);
        let line = b"{\"name\":\"backup\",\"user\":1000,\"title\":\"Done\",\"banner\":true}\n";
        notifyd.write_all(line).unwrap();
        assert_eq!(notices.read(now).len(), 1);
        // It goes away: tried again as soon as at first. A
        // test beside this one that starts a program holds a copy of
        // notifyd's end between its fork and its exec, and the hang-up
        // shows only once that copy is closed too: it is waited for.
        drop(notifyd);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while notices.waited_on().is_some() && std::time::Instant::now() < deadline {
            assert_eq!(notices.read(now), []);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!((notices.due(), notices.waited_on().is_some()), (Some(now + tenth), false));
        drop(listener);
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
