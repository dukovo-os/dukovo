// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The screen reader's process (desktop-reader(8), ADR 0881).
//!
//! windowd starts the reader when consoled says that something reads
//! the screens to the person, and ends it when nothing does. The
//! reader is started with one end of a pair of sockets, which is its
//! connection to the desktop: the other end is the one connection
//! windowd offers the reader's protocol on.
//!
//! A reader that ends on its own is started again, [`STARTS_MOST`]
//! times in a minute at the most: one that cannot run is not started
//! over and over, and one that fell over once is back at once.

use std::collections::VecDeque;
use std::io;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Child as Process, Command};

use sysapi::numbered;

/// Where the desktop's screen reader is.
pub const PROGRAM: &str = "/system/commands/desktop-reader";

/// How many times within [`MINUTE_NS`] the reader is started.
const STARTS_MOST: usize = 3;

/// A minute, on the monotonic clock.
const MINUTE_NS: u64 = 60_000_000_000;

/// A reader that was started for the desktop.
#[derive(Debug)]
pub struct Started {
    /// windowd's end of its connection.
    pub connection: UnixStream,
    /// Whether one ran before it since something began to read the
    /// screens: the person is told that the reader started again.
    pub again: bool,
}

/// The reader's process, and whether one is to run.
#[derive(Debug)]
pub struct Child {
    program: PathBuf,
    /// Whether something reads the screens to the person.
    wanted: bool,
    running: Option<Process>,
    /// The readers that were ended and have not been waited for yet.
    ending: Vec<Process>,
    /// When the reader was started, within the last minute.
    starts: VecDeque<u64>,
    /// Whether one was started since something began to read.
    started: bool,
}

impl Child {
    /// The reader `program`, which does not run yet.
    pub fn new(program: PathBuf) -> Child {
        Child {
            program,
            wanted: false,
            running: None,
            ending: Vec::new(),
            starts: VecDeque::new(),
            started: false,
        }
    }

    /// Something reads the screens to the person from now on, or
    /// nothing does: the reader is started when it is next looked
    /// after ([`Child::look_after`]), or is ended.
    pub fn want(&mut self, wanted: bool) {
        if wanted == self.wanted {
            return;
        }
        self.wanted = wanted;
        self.started = false;
        self.starts.clear();
        if let Some(mut running) = self.running.take().filter(|_| !wanted) {
            // One that ended already has nothing to be told.
            let _ = running.kill();
            self.ending.push(running);
        }
    }

    /// When the reader, which is to run and does not, may next be
    /// started, on the monotonic clock: once the first of as many
    /// starts as a minute may have is a minute past.
    pub fn due(&self) -> Option<u64> {
        let waits = self.wanted && self.running.is_none() && self.starts.len() >= STARTS_MOST;
        self.starts.front().filter(|_| waits).map(|first| first.saturating_add(MINUTE_NS))
    }

    /// Looks after the process at `now_ns`: a reader that ended is
    /// waited for, and one is started if one is to run and none does.
    /// Returns the one that was started.
    pub fn look_after(&mut self, now_ns: u64) -> Option<Started> {
        self.ending.retain_mut(|ended| !matches!(ended.try_wait(), Ok(Some(_)) | Err(_)));
        if let Some(running) = &mut self.running
            && !matches!(running.try_wait(), Ok(None))
        {
            eprintln!("desktop: the screen reader ended");
            self.running = None;
        }
        if !self.wanted || self.running.is_some() {
            return None;
        }
        while self.starts.front().is_some_and(|first| now_ns.saturating_sub(*first) >= MINUTE_NS) {
            self.starts.pop_front();
        }
        if self.starts.len() >= STARTS_MOST {
            return None;
        }
        self.starts.push_back(now_ns);
        match self.start() {
            Ok(connection) => {
                let again = core::mem::replace(&mut self.started, true);
                Some(Started { connection, again })
            }
            Err(why) => {
                if self.starts.len() == 1 {
                    eprintln!("desktop: the screen reader could not be started: {why}");
                }
                None
            }
        }
    }

    /// Starts the reader. Returns windowd's end of its connection.
    fn start(&mut self) -> io::Result<UnixStream> {
        let (ours, theirs) = UnixStream::pair()?;
        // The reader's end is a number that stays open across its
        // start, and is closed here once it has started.
        let number = numbered::keep(OwnedFd::from(theirs));
        let started = numbered::set_close_on_exec(number, false)
            .and_then(|()| Command::new(&self.program).arg(number.to_string()).spawn());
        let _ = numbered::close(number);
        self.running = Some(started?);
        Ok(ours)
    }

    /// Ends the reader with the desktop.
    pub fn end(&mut self) {
        self.want(false);
        for mut ended in self.ending.drain(..) {
            let _ = ended.wait();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::Read;
    use std::time::Duration;

    use super::*;

    /// A stand-in reader: a script in a folder of the test's own.
    struct Script(PathBuf);

    impl Script {
        fn new(test: &str, script: &str) -> Script {
            let folder =
                std::env::temp_dir().join(format!("windowd-reader-{}-{test}", std::process::id()));
            let _ = std::fs::remove_dir_all(&folder);
            std::fs::create_dir_all(&folder).unwrap();
            let program = folder.join("reader");
            // A shell writes the script, not the test: a descriptor of
            // the test's own that is open for writing is held for a
            // moment by whatever another test starts just then, and a
            // file that is open for writing does not run (ETXTBSY). The
            // script is bash's: the connection's number is whichever is
            // free, and dash writes to no descriptor past 9.
            let written = Command::new("/bin/sh")
                .arg("-c")
                .arg("printf '#!/bin/bash\\n%s\\n' \"$1\" > \"$0\" && chmod 755 \"$0\"")
                .arg(&program)
                .arg(script)
                .status()
                .unwrap();
            assert!(written.success());
            Script(folder)
        }

        fn child(&self) -> Child {
            Child::new(self.0.join("reader"))
        }
    }

    impl Drop for Script {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Looks after `child` until its process has ended.
    fn until_ended(child: &mut Child, now_ns: u64) -> Option<Started> {
        for _ in 0..2000 {
            let started = child.look_after(now_ns);
            if started.is_some() || child.running.is_none() {
                return started;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("the stand-in reader did not end");
    }

    #[test]
    fn the_reader_runs_while_something_reads_and_has_its_connection_as_a_number() {
        // It writes on the descriptor it was given the number of.
        let script = Script::new("runs", "echo here >&$1; exec sleep 600");
        let mut child = script.child();
        assert!(child.look_after(0).is_none());
        child.want(true);
        let mut started = child.look_after(0).expect("the reader is started");
        assert!(!started.again);
        let mut said = [0u8; 5];
        started.connection.read_exact(&mut said).unwrap();
        assert_eq!(&said, b"here\n");
        // It runs: nothing is started beside it, and nothing is due.
        assert!(child.look_after(1).is_none());
        assert_eq!(child.due(), None);
        // Nothing reads any more: it is ended, and its end is read.
        child.want(false);
        assert!(child.running.is_none());
        assert_eq!(started.connection.read(&mut said).unwrap(), 0);
        child.end();
        assert!(child.ending.is_empty());
    }

    #[test]
    fn a_reader_that_ends_is_started_again_three_times_in_a_minute_at_most() {
        let script = Script::new("ends", "exit 1");
        let mut child = script.child();
        child.want(true);
        assert!(!child.look_after(0).expect("the first").again);
        assert!(until_ended(&mut child, 1).expect("the second").again);
        assert!(until_ended(&mut child, 2).expect("the third").again);
        // The fourth waits until the first is a minute past.
        assert!(until_ended(&mut child, 3).is_none());
        assert_eq!(child.due(), Some(MINUTE_NS));
        assert!(child.look_after(MINUTE_NS - 1).is_none());
        assert!(child.look_after(MINUTE_NS).expect("the fourth").again);
        child.end();
    }

    #[test]
    fn a_reader_that_is_not_there_is_tried_as_often_and_no_more() {
        let mut child = Child::new(PathBuf::from("/nowhere/desktop-reader"));
        child.want(true);
        for now in 0..5 {
            assert!(child.look_after(now).is_none());
        }
        assert_eq!(child.starts.len(), STARTS_MOST);
        assert_eq!(child.due(), Some(MINUTE_NS));
        // When something begins to read again, it is tried anew.
        child.want(false);
        child.want(true);
        assert_eq!(child.due(), None);
    }
}
