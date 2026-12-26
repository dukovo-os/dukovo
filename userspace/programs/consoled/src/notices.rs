// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Notifications on the screen's bottom line (ADR 0212).
//!
//! consoled follows notifyd(8)'s notifications and shows the newest that
//! its account's settings give a banner (ADR 1205) on the bottom line of
//! the screen, over the shown console's last line, for as long as it asks
//! (8 seconds unless it says otherwise), or a critical one, or one of 0
//! seconds, until a key is pressed, though for a day at most if it is not
//! the system's. A newer notification takes the line at once, and one that
//! waits for a key comes back once a newer one's time is up;
//! `notifications` lists them. While notifyd is not running, consoled
//! tries again: after a tenth of a second, then after twice as long each
//! time, up to 5 seconds.
//!
//! consoled runs as root, so notifyd sends it every account's. A console
//! shows whoever is signed in on it their own and the system's, and one
//! that asks for a name the system's alone (ADR 1210).

use std::io::{self, Read, Write};
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::{Duration, Instant};

use notifications::{Item, Lines, List, Notification, ROOT, Request, SOCKET, Urgency};

use crate::term::{self, BOLD, Cell, WIDE_TAIL};

/// How long after notifyd went away it is first tried again, and the
/// longest between two tries.
const RETRY: Duration = Duration::from_millis(100);
const RETRY_MOST: Duration = Duration::from_secs(5);

/// How long one account's notification waits for a key, as that person
/// may never come to a console. The system's waits for whoever comes.
const WAITS_MOST: Duration = Duration::from_hours(24);

/// A non-blocking connection to the socket at `path`, made at once or
/// not at all: consoled's loop must never wait, not even for a notifyd
/// or an authd that does not accept.
pub fn connect_now(path: &str) -> io::Result<UnixStream> {
    sysapi::net::connect_now(Path::new(path))
}

/// Whom a notification is for, by notifyd's rule.
#[derive(Debug, Default, PartialEq, Eq)]
struct Readers {
    /// The account that sent it, if the kernel named one.
    sender: Option<u32>,
    /// The accounts root addressed it to, if it did.
    to: Vec<u32>,
}

impl Readers {
    /// Whether whoever is signed in as `person` is one, or a console
    /// nobody is signed in on may show it.
    fn include(&self, person: Option<u32>) -> bool {
        match person {
            Some(ROOT) => true,
            Some(person) if !self.to.is_empty() => self.to.contains(&person),
            person => {
                self.to.is_empty()
                    && (self.sender == Some(ROOT) || (person.is_some() && self.sender == person))
            }
        }
    }
}

/// A notification on the bottom line.
#[derive(Debug, PartialEq, Eq)]
pub struct Shown {
    /// The line's text: who sent it, its title and its body.
    pub text: String,
    pub urgency: Urgency,
    /// When it goes, if no key takes it before; None for never.
    pub until: Option<Instant>,
    /// Whether a key takes it off the line.
    pub waits: bool,
    /// The terminal it is about, as `pts/3`: it is not shown while that
    /// terminal's console is (ADR 0263), as the person sees it already.
    pub terminal: Option<String>,
    readers: Readers,
}

impl Shown {
    fn of(notification: Notification, now: Instant) -> Shown {
        let mut text = format!("{}: {}", notification.from(), notification.title);
        let body: Vec<&str> =
            notification.body.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
        if !body.is_empty() {
            text.push_str(" - ");
            text.push_str(&body.join(" "));
        }
        let urgency = notification.urgency;
        let readers = Readers { sender: notification.user, to: notification.to };
        let waits = urgency == Urgency::Critical || notification.seconds == 0;
        let time = match waits {
            false => Some(Duration::from_secs(u64::from(notification.seconds))),
            true if readers.include(None) => None,
            true => Some(WAITS_MOST),
        };
        let until = time.map(|time| now + time);
        Shown { text, urgency, until, waits, terminal: notification.terminal, readers }
    }

    /// The bottom line's `cols` cells: the text after a space, in white on
    /// blue, or on red and bold for a critical one, or in black on grey for
    /// a low one; cut with `...` if it does not fit.
    pub fn cells(&self, cols: usize) -> Vec<Cell> {
        let (fg, bg, flags) = match self.urgency {
            Urgency::Low => (0, 7, 0),
            Urgency::Normal => (15, 4, 0),
            Urgency::Critical => (15, 1, BOLD),
        };
        let blank = Cell { c: ' ', fg, bg, flags };
        // Control characters never reach the screen as themselves.
        let chars = self.text.chars().map(|c| if c.is_control() { '?' } else { c });
        let shown: Vec<(char, usize)> =
            chars.map(|c| (c, term::width(c))).filter(|&(_, width)| width > 0).collect();
        // After the space in front.
        let fits = shown.iter().map(|&(_, width)| width).sum::<usize>() < cols;
        let room = if fits { cols } else { cols.saturating_sub(3) };
        let mut cells = vec![blank];
        for (c, width) in shown {
            if cells.len() + width > room {
                break;
            }
            cells.push(Cell { c, ..blank });
            if width == 2 {
                cells.push(Cell { c: ' ', flags: flags | WIDE_TAIL, ..blank });
            }
        }
        if !fits {
            cells.resize(room, blank);
            cells.extend([Cell { c: '.', ..blank }; 3]);
        }
        cells.resize(cols, blank);
        cells.truncate(cols);
        cells
    }
}

/// consoled's connection to notifyd and what it shows.
pub struct Notices {
    stream: Option<UnixStream>,
    /// What notifyd sent since the last whole line.
    lines: Lines,
    /// When to try notifyd again.
    retry_at: Option<Instant>,
    /// How long after a try that fails the next one is.
    retry_in: Duration,
    /// Whether consoled said notifyd went away, so it says so once.
    said_gone: bool,
    /// The newest notification for each set of readers, the newest last,
    /// so that one account's takes nothing of another's off the line. Under
    /// one that goes by itself, the newest that waits for a key as well.
    shown: Vec<Shown>,
}

impl Notices {
    /// No connection yet: the first try is at once.
    pub fn new(now: Instant) -> Notices {
        Notices {
            stream: None,
            lines: Lines::default(),
            retry_at: Some(now),
            retry_in: RETRY,
            said_gone: false,
            shown: Vec::new(),
        }
    }

    /// The connection's descriptor, to poll, while there is one.
    pub fn fd(&self) -> Option<BorrowedFd<'_>> {
        self.stream.as_ref().map(AsFd::as_fd)
    }

    /// When something is to be done next: trying notifyd again, or taking
    /// a notification off the line.
    pub fn deadline(&self) -> Option<Instant> {
        self.shown.iter().filter_map(|shown| shown.until).chain(self.retry_at).min()
    }

    /// Whether a console may have one to show.
    pub fn any(&self) -> bool {
        !self.shown.is_empty()
    }

    /// The one on the bottom line of the console on `terminal`, where
    /// `person` is signed in.
    pub fn shown_to(&self, person: Option<u32>, terminal: Option<&str>) -> Option<&Shown> {
        self.shown.iter().rev().find(|shown| {
            shown.readers.include(person)
                && (shown.terminal.is_none() || shown.terminal.as_deref() != terminal)
        })
    }

    /// Does what is due at `now`: tries notifyd again, or takes a
    /// notification whose time is up off the line.
    pub fn tick(&mut self, now: Instant) {
        if self.retry_at.is_some_and(|at| at <= now) {
            self.connect(now);
        }
        self.shown.retain(|shown| shown.until.is_none_or(|until| until > now));
    }

    fn connect(&mut self, now: Instant) {
        let connected = connect_now(SOCKET).and_then(|mut stream| {
            // Each as it comes, and none of the old.
            let request = Request::List(List { count: Some(0), follow: true });
            let mut line = serde_json::to_vec(&request)?;
            line.push(b'\n');
            stream.write_all(&line)?;
            Ok(stream)
        });
        match connected {
            Ok(stream) => {
                eprintln!("consoled: showing notifications from notifyd");
                self.stream = Some(stream);
                (self.retry_at, self.retry_in) = (None, RETRY);
                self.said_gone = false;
            }
            Err(_) => self.try_again(now),
        }
    }

    /// Has the next try be due, and the one after it later.
    fn try_again(&mut self, now: Instant) {
        self.retry_at = Some(now + self.retry_in);
        self.retry_in = (self.retry_in * 2).min(RETRY_MOST);
    }

    fn lost(&mut self, now: Instant, why: &str) {
        if !self.said_gone {
            eprintln!("consoled: lost notifyd ({why}); trying again until it is back");
            self.said_gone = true;
        }
        self.stream = None;
        self.lines = Lines::default();
        self.try_again(now);
    }

    /// Reads what notifyd sent.
    pub fn read(&mut self, now: Instant) {
        let mut buffer = [0u8; 4096];
        loop {
            let Some(stream) = self.stream.as_mut() else { return };
            match stream.read(&mut buffer) {
                Ok(0) => return self.lost(now, "it closed the connection"),
                Ok(n) => self.take(&buffer[..n], now),
                Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => return,
                Err(err) => return self.lost(now, &err.to_string()),
            }
        }
    }

    /// Takes in `bytes` from notifyd, and shows the notifications whole
    /// in them that have a banner.
    fn take(&mut self, bytes: &[u8], now: Instant) {
        self.lines.push(bytes);
        loop {
            let line = match self.lines.take_next() {
                Ok(Some(Item::Line(line))) => line,
                Ok(Some(Item::Picture(_))) => continue,
                Ok(None) => return,
                Err(err) => return self.lost(now, &err.to_string()),
            };
            if let Ok(notification) = serde_json::from_slice::<Notification>(&line)
                && notification.banner
            {
                let new = Shown::of(notification, now);
                self.shown
                    .retain(|shown| shown.readers != new.readers || (shown.waits && !new.waits));
                self.shown.push(new);
            }
        }
    }

    /// A key was pressed on the console on `terminal`, where `person` is
    /// signed in: it takes a notification that waits for one off the
    /// line, and one about that console, which the person has seen there.
    pub fn key(&mut self, person: Option<u32>, terminal: Option<&str>) {
        let on_line = self.shown_to(person, terminal).map(std::ptr::from_ref);
        self.shown.retain(|shown| {
            let seen = on_line == Some(std::ptr::from_ref(shown))
                || (shown.terminal.is_some() && shown.terminal.as_deref() == terminal);
            !(seen && shown.waits && shown.readers.include(person))
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(cells: &[Cell]) -> String {
        cells.iter().filter(|cell| cell.flags & WIDE_TAIL == 0).map(|cell| cell.c).collect()
    }

    #[test]
    fn notifyd_is_tried_again_soon_and_then_ever_more_slowly() {
        let now = Instant::now();
        let mut notices = Notices::new(now);
        for after in [100, 200, 400, 800, 1600, 3200, 5000, 5000] {
            notices.try_again(now);
            assert_eq!(notices.deadline(), Some(now + Duration::from_millis(after)));
        }
    }

    #[test]
    fn shows_the_newest() {
        let now = Instant::now();
        let mut notices = Notices::new(now);
        let on_line = |notices: &Notices| {
            notices.shown_to(Some(1000), None).map(|shown| (shown.text.clone(), shown.until))
        };
        let first = br#"{"id":1,"user":1000,"time":"t","process":57,"name":"notify-send","app":"backup","urgency":"normal","title":"Backup done","body":"3 disks\ncopied","seconds":8,"banner":true}"#;
        notices.take(first, now);
        assert_eq!(on_line(&notices), None, "not a whole line yet");
        notices.take(b"\n", now);
        let (text, until) = on_line(&notices).unwrap();
        assert_eq!(text, "notify-send (backup): Backup done - 3 disks copied");
        assert_eq!(until, Some(now + Duration::from_secs(8)));
        // A key does not take a timed one off; its time does.
        notices.retry_at = None;
        notices.key(Some(1000), None);
        notices.tick(now + Duration::from_secs(7));
        assert!(on_line(&notices).is_some());
        notices.tick(now + Duration::from_secs(8));
        assert_eq!(on_line(&notices), None);
        // A critical one stays until a key is pressed; a bad line is skipped.
        let critical = b"not json\n{\"user\":0,\"name\":\"powerd\",\"urgency\":\"critical\",\"title\":\"Battery low\",\"seconds\":0,\"banner\":true}\n";
        notices.take(critical, now);
        assert_eq!(on_line(&notices).unwrap().1, None);
        notices.tick(now + Duration::from_secs(3600));
        assert!(on_line(&notices).is_some());
        notices.key(Some(1000), None);
        assert_eq!(on_line(&notices), None);
    }

    /// Has `notices` take one titled `title`, with the fields `more`.
    fn send(notices: &mut Notices, title: &str, more: &str, now: Instant) {
        let line = format!("{{\"name\":\"x\",\"title\":\"{title}\",\"banner\":true,{more}}}\n");
        notices.take(line.as_bytes(), now);
    }

    #[test]
    fn a_console_shows_its_persons_and_the_systems() {
        let now = Instant::now();
        let mut notices = Notices::new(now);
        send(&mut notices, "alice's", r#""user":1000,"seconds":8"#, now);
        let text = |notices: &Notices, person| {
            notices.shown_to(person, None).map(|shown| shown.text.clone())
        };
        assert_eq!(text(&notices, Some(1000)).as_deref(), Some("x: alice's"));
        assert_eq!(text(&notices, Some(0)).as_deref(), Some("x: alice's"));
        // Bob's console, and one that asks for a name.
        assert_eq!(text(&notices, Some(1001)), None);
        assert_eq!(text(&notices, None), None);

        send(&mut notices, "everyone's", r#""user":0,"seconds":8"#, now);
        for person in [Some(1000), Some(1001), Some(0), None] {
            assert_eq!(text(&notices, person).as_deref(), Some("x: everyone's"), "{person:?}");
        }
        // One root addresses to alice goes to no other console, and one
        // the kernel named no account for to root's alone.
        let mut notices = Notices::new(now);
        send(&mut notices, "to alice", r#""user":0,"to":[1000],"seconds":8"#, now);
        assert_eq!(text(&notices, Some(1000)).as_deref(), Some("x: to alice"));
        assert_eq!((text(&notices, Some(1001)), text(&notices, None)), (None, None));
        let mut notices = Notices::new(now);
        send(&mut notices, "nobody's", r#""seconds":8"#, now);
        assert_eq!((text(&notices, Some(1000)), text(&notices, None)), (None, None));
        assert!(text(&notices, Some(0)).is_some());
    }

    #[test]
    fn one_without_a_banner_is_not_on_the_line() {
        let now = Instant::now();
        let mut notices = Notices::new(now);
        send(&mut notices, "shown", r#""user":1000,"seconds":8"#, now);
        let quiet = br#"{"name":"x","title":"quiet","user":1000,"seconds":8,"banner":false}"#;
        notices.take(quiet, now);
        notices.take(b"\n", now);
        assert_eq!(notices.shown_to(Some(1000), None).unwrap().text, "x: shown");
    }

    #[test]
    fn one_accounts_notification_takes_no_other_accounts_off_the_line() {
        let now = Instant::now();
        let mut notices = Notices::new(now);
        send(&mut notices, "low", r#""user":0,"urgency":"critical""#, now);
        send(&mut notices, "hers", r#""user":1000,"urgency":"critical""#, now);
        let text = |notices: &Notices, person| {
            notices.shown_to(person, None).map(|shown| shown.text.clone())
        };
        assert_eq!(text(&notices, Some(1001)).as_deref(), Some("x: low"));
        // Alice's key takes off what is on her line alone, then the one
        // that was under it.
        notices.key(Some(1000), None);
        assert_eq!(text(&notices, Some(1000)).as_deref(), Some("x: low"));
        notices.key(Some(1000), None);
        assert_eq!(text(&notices, Some(1001)), None);
        // A newer one of the same account's takes the older one's place.
        for title in ["one", "two"] {
            send(&mut notices, title, r#""user":1000,"urgency":"critical""#, now);
        }
        assert_eq!(text(&notices, Some(1000)).as_deref(), Some("x: two"));
        notices.key(Some(1000), None);
        assert_eq!(text(&notices, Some(1000)), None);
    }

    #[test]
    fn one_that_waits_for_a_key_comes_back_after_those_that_go_by_themselves() {
        let now = Instant::now();
        let mut notices = Notices::new(now);
        notices.retry_at = None;
        let text = |notices: &Notices| notices.shown_to(None, None).map(|shown| shown.text.clone());
        send(&mut notices, "a disk is gone", r#""user":0,"urgency":"critical""#, now);
        for title in ["90% full", "91% full"] {
            send(&mut notices, title, r#""user":0,"seconds":8"#, now);
        }
        assert_eq!(text(&notices).as_deref(), Some("x: 91% full"));
        // A key is not for the one that it hides.
        notices.key(None, None);
        notices.tick(now + Duration::from_secs(8));
        assert_eq!(text(&notices).as_deref(), Some("x: a disk is gone"));
        notices.key(None, None);
        assert!(!notices.any());
    }

    #[test]
    fn one_nobody_comes_for_goes_after_a_day() {
        let now = Instant::now();
        let mut notices = Notices::new(now);
        notices.retry_at = None;
        send(&mut notices, "full", r#""user":0,"seconds":0"#, now);
        send(&mut notices, "ready", r#""user":300,"seconds":0"#, now);
        notices.tick(now + WAITS_MOST - Duration::from_secs(1));
        assert!(notices.shown_to(Some(300), None).unwrap().text.contains("ready"));
        notices.tick(now + WAITS_MOST);
        // The system's stays: whoever comes to the machine next reads it.
        assert!(notices.shown_to(Some(300), None).unwrap().text.contains("full"));
        assert_eq!(notices.deadline(), None);
    }

    #[test]
    fn one_about_a_console_shows_on_the_others() {
        let now = Instant::now();
        let mut notices = Notices::new(now);
        send(&mut notices, "ready", r#""user":1000,"terminal":"pts/3","seconds":0"#, now);
        assert!(notices.shown_to(Some(1000), Some("pts/3")).is_none());
        assert!(notices.shown_to(Some(1000), Some("pts/4")).is_some());
        // A key there says the person saw it.
        notices.key(Some(1000), Some("pts/3"));
        assert!(notices.shown_to(Some(1000), Some("pts/4")).is_none());
    }

    #[test]
    fn fits_the_line() {
        let line = |text: &str, urgency| Shown {
            text: text.into(),
            urgency,
            until: None,
            waits: true,
            terminal: None,
            readers: Readers::default(),
        };
        let shown = line("a: b", Urgency::Normal);
        let cells = shown.cells(10);
        assert_eq!(text(&cells), " a: b     ");
        assert_eq!((cells[0].fg, cells[0].bg), (15, 4));
        let shown = line("x: 0123456789", Urgency::Critical);
        let cells = shown.cells(10);
        assert_eq!(text(&cells), " x: 012...");
        assert_eq!(cells.len(), 10);
        assert_eq!((cells[1].bg, cells[1].flags), (1, BOLD));
        // Exactly full: no dots.
        let shown = line("x: 012345", Urgency::Low);
        assert_eq!(text(&shown.cells(10)), " x: 012345");
        // Wide characters take two cells; control characters show as `?`.
        let shown = line("日本\u{1b}[2J", Urgency::Normal);
        let cells = shown.cells(12);
        assert_eq!(text(&cells), " 日本?[2J   ");
        assert_eq!(cells[2].flags & WIDE_TAIL, WIDE_TAIL);
        // A wide character that would not fit before the dots goes.
        let shown = line("ab日本語です", Urgency::Normal);
        let cells = shown.cells(8);
        assert_eq!((cells.len(), text(&cells).as_str()), (8, " ab日..."));
    }
}
