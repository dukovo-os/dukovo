// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! sessiond's connections to Spark's power socket (spark(8), ADRs 1182 and
//! 1183). One stays open, on which Spark tells each sleep before and after
//! it, whoever asked for it, and hands over the presses of the power button
//! when sessiond is set to do something else than shut down for one. A
//! sleep sessiond asks for itself is a second connection, answered once the
//! machine is awake again.
//!
//! When the open one ends, it is made again after a moment; meanwhile the
//! machine sleeps without a lock and the button shuts it down, as Spark
//! does by itself.

use std::io::{self, ErrorKind, Read, Write};
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::net::UnixStream;

use screen_loan::Retry;
use spark_api::power::{Event, Reply, Request, SOCKET, Sleep, woken};

/// The longest line Spark says here, with its newline.
const LINE_MOST: usize = 1024;

/// What Spark said.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Heard {
    /// The machine is about to sleep, or woke, or its button was pressed.
    Event(Event),
    /// Why the machine did not sleep as sessiond asked.
    Refused(String),
}

/// A connection, and what of its next line came.
#[derive(Debug)]
struct Connection {
    stream: UnixStream,
    read: Vec<u8>,
}

impl Connection {
    /// Connects and asks `request`.
    fn ask(request: &Request) -> io::Result<Connection> {
        let mut stream = UnixStream::connect(SOCKET)?;
        stream.write_all(format!("{request}\n").as_bytes())?;
        stream.set_nonblocking(true)?;
        Ok(Connection { stream, read: Vec::new() })
    }

    /// The whole lines that came, and whether Spark's end is open yet.
    fn lines(&mut self) -> (Vec<String>, bool) {
        let mut open = true;
        let mut buffer = [0u8; 256];
        while open {
            match self.stream.read(&mut buffer) {
                Ok(0) => open = false,
                Ok(count) => self.read.extend_from_slice(&buffer[..count]),
                Err(err) if err.kind() == ErrorKind::Interrupted => {}
                Err(err) if err.kind() == ErrorKind::WouldBlock => break,
                Err(_) => open = false,
            }
            open &= self.read.len() <= LINE_MOST;
        }
        let mut lines = Vec::new();
        while let Some(end) = self.read.iter().position(|&byte| byte == b'\n') {
            lines.push(String::from_utf8_lossy(&self.read[..end]).into_owned());
            self.read.drain(..=end);
        }
        (lines, open)
    }
}

/// Spark, as sessiond has it.
#[derive(Debug)]
pub struct Spark {
    /// Whether the presses of the power button are to come here.
    button: bool,
    watch: Option<Connection>,
    /// When the open connection is made again.
    retry: Retry,
    /// The sleep sessiond asked for, until Spark answers it.
    asked: Option<Connection>,
    /// Whether that is one nobody asked sessiond for.
    idle: bool,
}

impl Spark {
    /// Watches from `now` on, and hears the power button if `button`.
    pub fn watch(button: bool, now: u64) -> Spark {
        let mut spark =
            Spark { button, watch: None, retry: Retry::none(), asked: None, idle: false };
        spark.connect(now);
        spark
    }

    /// Hears the power button from `now` on if `button`, or no longer.
    pub fn set_button(&mut self, button: bool, now: u64) {
        if self.button != button {
            self.button = button;
            self.watch = None;
            self.connect(now);
        }
    }

    /// Makes the open connection at `now`.
    fn connect(&mut self, now: u64) {
        match Connection::ask(&Request::Watch { button: self.button }) {
            Ok(watch) => {
                self.watch = Some(watch);
                self.retry = Retry::none();
            }
            Err(err) => {
                if self.retry.due().is_none() {
                    eprintln!("sessiond: {SOCKET}: {err}; the machine's sleep is not heard of");
                }
                self.retry.failed(now);
            }
        }
    }

    /// The connections, to wait on.
    pub fn waited_on(&self) -> Vec<BorrowedFd<'_>> {
        self.watch.iter().chain(&self.asked).map(|connection| connection.stream.as_fd()).collect()
    }

    /// When the open connection is made again, if it is not made.
    pub fn due(&self) -> Option<u64> {
        self.watch.is_none().then(|| self.retry.due()).flatten()
    }

    /// Asks for a sleep, unless one asked for is not over. Spark tells of it
    /// on the open connection as of any other.
    pub fn sleep(&mut self, sleep: Sleep) -> Result<(), String> {
        if self.asked.is_none() {
            let asked = Connection::ask(&Request::Sleep(sleep));
            self.asked = Some(asked.map_err(|err| format!("{SOCKET}: {err}"))?);
            self.idle = sleep.idle;
        }
        Ok(())
    }

    /// Whether a sleep nobody asked sessiond for is under way.
    pub fn sleeps_idle(&self) -> bool {
        self.asked.is_some() && self.idle
    }

    /// Calls off the sleep sessiond asked for, if the machine is awake yet:
    /// Spark stays awake once who asked is gone, and says so on the open
    /// connection.
    pub fn call_off(&mut self) {
        self.asked = None;
    }

    /// Answers the last event.
    pub fn reply(&mut self, reply: Reply) {
        if let Some(watch) = &mut self.watch {
            // A socket that takes no more has an end that reads no more,
            // and its end is heard next.
            let _ = watch.stream.write_all(format!("{reply}\n").as_bytes());
        }
    }

    /// What Spark said by `now`.
    pub fn heard(&mut self, now: u64) -> Vec<Heard> {
        let mut heard = Vec::new();
        if let Some(watch) = &mut self.watch {
            let (lines, open) = watch.lines();
            for line in lines {
                match (line.strip_prefix("error: "), Event::parse(&line)) {
                    (Some(why), _) => eprintln!("sessiond: Spark refused: {why}"),
                    (None, Some(event)) => heard.push(Heard::Event(event)),
                    // The answer to the request, or an event of a later
                    // Spark's.
                    (None, None) => {}
                }
            }
            if !open {
                self.watch = None;
                self.retry.failed(now);
            }
        } else if self.due().is_some_and(|at| at <= now) {
            self.connect(now);
        }
        if let Some(asked) = &mut self.asked {
            let (lines, open) = asked.lines();
            if let Some(Err(why)) = lines.first().map(|line| woken(line)) {
                heard.push(Heard::Refused(why));
            }
            if !open || !lines.is_empty() {
                self.asked = None;
            }
        }
        heard
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_come_whole_however_they_are_cut_and_the_end_is_heard() {
        let (ours, mut theirs) = UnixStream::pair().unwrap();
        ours.set_nonblocking(true).unwrap();
        let mut connection = Connection { stream: ours, read: Vec::new() };
        assert_eq!(connection.lines(), (Vec::new(), true));
        theirs.write_all(b"ok: watching\nsle").unwrap();
        assert_eq!(connection.lines(), (vec!["ok: watching".to_owned()], true));
        theirs.write_all(b"ep\nwoke lid 9\n").unwrap();
        drop(theirs);
        assert_eq!(connection.lines(), (vec!["sleep".to_owned(), "woke lid 9".to_owned()], false));
    }

    #[test]
    fn a_line_without_an_end_is_not_read_for_good() {
        let (ours, mut theirs) = UnixStream::pair().unwrap();
        ours.set_nonblocking(true).unwrap();
        let mut connection = Connection { stream: ours, read: Vec::new() };
        theirs.write_all(&[b'x'; LINE_MOST + 1]).unwrap();
        assert_eq!(connection.lines(), (Vec::new(), false));
    }
}
