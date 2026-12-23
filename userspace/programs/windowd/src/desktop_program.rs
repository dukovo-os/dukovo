// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The process of desktopd(8), which draws the taskbar, the Super menu and
//! the desktop's other panels in a screen session (ADR 1201).
//!
//! It is started with the session, unless `session.shell` in windowd.json(5)
//! is false, with the number of its connection to the desktop as its one
//! argument: the one connection `dukovo_shell_manager_v1` is offered on
//! ([`crate::shell_protocol`]). Its `LANGUAGE` is the person's languages.
//!
//! **When it ends,** it is started again, three times in a minute at the
//! most ([`Starts`]). When the third ends too, the person is told, and it is
//! tried once a minute from then on, until one has run for a minute. One
//! that ends for the second time without having run for a minute in between
//! is started with a second argument, [`PLAIN`]: what it cannot show may be
//! what ends it.
//!
//! **When it hangs,** it is ended and started again: it has [`HUNG_NS`] to
//! answer whether it runs, and [`STARTS_WITHIN_NS`] for its first word. A
//! desktopd that lost its connection is of no use
//! either, and has [`ENDS_WITHIN`] to end.
//!
//! It ends with the desktop as the service for AI clients does
//! ([`crate::consent::service`]): it reads the end of its connection, and
//! has [`ENDS_WITHIN`] to write what it keeps.

use std::io;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Child, Command};
use std::thread;
use std::time::{Duration, Instant};

use crate::handed::Handed;
use crate::log;
use crate::starts::{MINUTE_NS, Starts};

/// Where desktopd is.
pub const PROGRAM: &str = "/system/commands/desktopd";

/// The argument that has desktopd do without what may have ended it: the
/// icons of bundles and the wallpaper that the settings name.
const PLAIN: &str = "plain";

/// How long desktopd may take to say that it runs before it is ended.
pub const HUNG_NS: u64 = 5_000_000_000;

/// How long a desktopd that was started may take to say its first word,
/// with a machine that has the whole session to start beside it.
pub const STARTS_WITHIN_NS: u64 = 15_000_000_000;

/// How much later than it was due windowd may look, before the time it did
/// not look counts for nothing: a machine that slept, or a windowd that was
/// kept from running, has not waited for desktopd.
const LATE_NS: u64 = 1_000_000_000;

/// How long desktopd has to end once its connection did: many times what
/// it takes to write its files.
const ENDS_WITHIN: Duration = Duration::from_secs(1);
const ENDS_WITHIN_NS: u64 = ENDS_WITHIN.as_nanos() as u64;

/// How often it is looked at until then, as the desktop ends.
const LOOKS_EVERY: Duration = Duration::from_millis(5);

/// A desktopd that runs.
#[derive(Debug)]
struct Running {
    child: Child,
    started_ns: u64,
    /// Whether it drew the desktop.
    drawn: bool,
    /// Whether it was told to end, as the person wants none.
    told: bool,
    /// When it is killed: it has no connection any more.
    until_ns: Option<u64>,
    /// The ping it did not answer in time, by when that was sent, and when
    /// it is killed for it.
    hangs: Option<(u64, u64)>,
}

/// desktopd's process.
#[derive(Debug)]
pub struct Program {
    program: PathBuf,
    /// Whether the person has one, and the program is there.
    wanted: bool,
    running: Option<Running>,
    starts: Starts,
    /// When it was last started.
    last_ns: u64,
    /// How many ended one after another, none of which ran for a minute.
    fell: u32,
    /// Whether it was started as often as a minute lets and ended still: it
    /// is tried once a minute.
    slow: bool,
    /// Whether the person is to be told so.
    tells: bool,
}

impl Program {
    /// The desktopd `program`, which does not run yet.
    pub fn new(program: PathBuf) -> Program {
        Program {
            program,
            wanted: false,
            running: None,
            starts: Starts::default(),
            last_ns: 0,
            fell: 0,
            slow: false,
            tells: false,
        }
    }

    /// Whether the person has a desktopd is `wanted`. Returns whether the
    /// one that runs is to read the end of its connection for it: it is
    /// ended.
    pub fn want(&mut self, wanted: bool, now_ns: u64) -> bool {
        self.wanted = wanted && self.program.is_file();
        let Some(running) = self.running.as_mut().filter(|running| !running.told) else {
            return false;
        };
        if self.wanted {
            return false;
        }
        running.told = true;
        running.until_ns = Some(now_ns.saturating_add(ENDS_WITHIN_NS));
        true
    }

    /// Whether a desktopd runs that is not on its way out.
    pub fn runs(&self) -> bool {
        self.running.as_ref().is_some_and(|running| running.until_ns.is_none())
    }

    /// From when it may be started, on the monotonic clock, if none runs
    /// and one is wanted.
    fn may_start(&self) -> Option<u64> {
        if !self.wanted || self.running.is_some() {
            return None;
        }
        let slow = self.slow.then(|| self.last_ns.saturating_add(MINUTE_NS));
        Some(slow.or_else(|| self.starts.due()).unwrap_or(0))
    }

    /// When it is next looked at, on the monotonic clock, if it is by a
    /// time: `owes_since` is since when it owes an answer to whether it
    /// runs.
    pub fn due(&self, owes_since: Option<u64>) -> Option<u64> {
        let Some(running) = &self.running else { return self.may_start() };
        running.until_ns.or_else(|| {
            let since = owes_since?;
            let hangs = running.hangs.filter(|(hangs, _)| *hangs == since);
            Some(hangs.map_or(since.saturating_add(HUNG_NS), |(_, until_ns)| until_ns))
        })
    }

    /// Starts it, if one is wanted, none runs and it is due at `now_ns`,
    /// for a person who reads the `languages`, the most wanted first.
    /// Returns windowd's end of its connection.
    pub fn start(
        &mut self,
        now_ns: u64,
        languages: impl FnOnce() -> Vec<String>,
    ) -> Option<UnixStream> {
        self.may_start().filter(|due| *due <= now_ns)?;
        self.starts.started(now_ns);
        self.last_ns = now_ns;
        match self.spawn(now_ns, &languages()) {
            Ok(connection) => Some(connection),
            Err(why) => {
                self.ended(now_ns, false, &format!("could not be started: {why}"));
                None
            }
        }
    }

    fn spawn(&mut self, now_ns: u64, languages: &[String]) -> io::Result<UnixStream> {
        let (ours, theirs) = UnixStream::pair()?;
        let mut handed = Handed::default();
        handed.give(theirs.into())?;
        let mut command = Command::new(&self.program);
        command.arg(handed.argument()).env("LANGUAGE", languages.join(":"));
        let plain = self.fell >= 2;
        if plain {
            command.arg(PLAIN);
        }
        let child = command.spawn()?;
        let how = if plain { ", plain" } else { "" };
        log::say(&format!("desktopd is started: process {}{how}", child.id()));
        self.running = Some(Running {
            child,
            started_ns: now_ns,
            drawn: false,
            told: false,
            until_ns: None,
            hangs: None,
        });
        Ok(ours)
    }

    /// Notes at `now_ns` in the log how long the one that runs took to draw
    /// the desktop, once it is `ready`.
    pub fn drawn(&mut self, now_ns: u64, ready: impl FnOnce() -> bool) {
        let Some(running) = self.running.as_mut().filter(|running| !running.drawn) else { return };
        if ready() {
            running.drawn = true;
            let took = now_ns.saturating_sub(running.started_ns) / 1_000_000;
            log::say(&format!("desktopd drew the desktop within {took} ms"));
        }
    }

    /// Looks after it at `now_ns`: one that ended is let go of, and one
    /// that hangs, or has no use any more, is killed. `connected` is
    /// whether it has its connection still, and `owes_since` is since when
    /// it owes an answer to whether it runs.
    pub fn look_after(&mut self, now_ns: u64, connected: bool, owes_since: Option<u64>) {
        let Some(running) = &mut self.running else { return };
        let status = match running.child.try_wait() {
            Ok(None) => None,
            Ok(Some(status)) => Some(status.to_string()),
            Err(why) => Some(why.to_string()),
        };
        if let Some(status) = status {
            let (ran, told) = (now_ns.saturating_sub(running.started_ns), running.told);
            self.running = None;
            if !told {
                self.ended(now_ns, ran >= MINUTE_NS, &format!("ended: {status}"));
            }
            return;
        }
        if !connected && running.until_ns.is_none() {
            running.until_ns = Some(now_ns.saturating_add(ENDS_WITHIN_NS));
        }
        let why = if running.until_ns.is_some_and(|until| until <= now_ns) {
            "did not end with its connection"
        } else if running.is_hung(now_ns, owes_since) {
            "does not answer"
        } else {
            return;
        };
        // It is let go of once it is found ended, as any other.
        log::say(&format!("desktopd {why}, and is killed"));
        let _ = running.child.kill();
        running.until_ns = Some(now_ns.saturating_add(ENDS_WITHIN_NS));
    }

    /// It ended at `now_ns`, which nobody had asked for, after it had run
    /// for `long` enough to be one that works, or not.
    fn ended(&mut self, now_ns: u64, long: bool, what: &str) {
        log::say(&format!("desktopd {what}"));
        if long {
            (self.fell, self.slow) = (0, false);
            return;
        }
        self.fell = self.fell.saturating_add(1);
        if !self.slow && !self.starts.may(now_ns) {
            (self.slow, self.tells) = (true, true);
        }
    }

    /// Whether the person is to be told that desktopd ended again and
    /// again, once each time it does.
    pub fn take_tells(&mut self) -> bool {
        core::mem::take(&mut self.tells)
    }

    /// Waits for it to end with the desktop, whose connection to it ended,
    /// and kills one that does not within [`ENDS_WITHIN`].
    pub fn end(&mut self) {
        let Some(Running { mut child, .. }) = self.running.take() else { return };
        let until = Instant::now() + ENDS_WITHIN;
        while matches!(child.try_wait(), Ok(None)) {
            if Instant::now() >= until {
                log::say("desktopd did not end with the desktop, and is killed");
                // One that ended just then has nothing to be told.
                let _ = child.kill();
                let _ = child.wait();
                return;
            }
            thread::sleep(LOOKS_EVERY);
        }
    }
}

impl Running {
    /// Whether it has not answered in time at `now_ns` whether it runs. It
    /// is looked at once more after the time is over, for an answer that
    /// came and was not read.
    fn is_hung(&mut self, now_ns: u64, owes_since: Option<u64>) -> bool {
        let Some(since) = owes_since else {
            self.hangs = None;
            return false;
        };
        let due = since.saturating_add(HUNG_NS);
        if now_ns < due {
            return false;
        }
        match self.hangs {
            Some((hangs, until_ns)) if hangs == since => until_ns <= now_ns,
            _ => {
                let late = now_ns - due > LATE_NS;
                let until_ns = if late { now_ns.saturating_add(HUNG_NS) } else { now_ns };
                self.hangs = Some((since, until_ns));
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::Read;
    use std::net::Shutdown;

    use super::*;

    const SECOND: u64 = 1_000_000_000;

    /// A desktopd in a folder of the test's own, which goes with it.
    struct Rig {
        desktopd: Program,
        folder: PathBuf,
    }

    impl Drop for Rig {
        fn drop(&mut self) {
            if let Some(mut running) = self.desktopd.running.take() {
                let _ = running.child.kill();
                let _ = running.child.wait();
            }
            let _ = std::fs::remove_dir_all(&self.folder);
        }
    }

    /// A desktopd that is wanted, whose program is a shell with the script
    /// `script`, in a folder for the test `name`.
    fn rig(name: &str, script: &str) -> Rig {
        let folder = std::env::temp_dir().join(format!("desktopd-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let program = folder.join("desktopd");
        // Written by a shell, not the test: a descriptor of the test's own
        // that is open for writing is held for a moment by whatever another
        // test starts just then, and the file then does not run (ETXTBSY).
        // The script is bash's, which writes to descriptors past 9.
        let written = Command::new("/bin/sh")
            .args(["-c", "printf '#!/bin/bash\n%s\n' \"$1\" > \"$0\" && chmod 700 \"$0\""])
            .arg(&program)
            .arg(script)
            .status();
        assert!(written.unwrap().success());
        let mut desktopd = Program::new(program);
        assert!(!desktopd.want(true, 0));
        Rig { desktopd, folder }
    }

    /// A desktopd that says what it was started with and ends.
    const SAYS: &str = r#"printf '%s %s %s' "$#" "$2" "$LANGUAGE" >&"$1""#;

    fn languages() -> Vec<String> {
        vec!["de-AT".to_owned(), "en-US".to_owned()]
    }

    impl Rig {
        /// Starts it at `now_ns`, and returns what it said until it ended,
        /// which is found then.
        fn runs_and_ends(&mut self, now_ns: u64, ends_ns: u64) -> Option<String> {
            let mut connection = self.desktopd.start(now_ns, languages)?;
            let mut said = String::new();
            connection.read_to_string(&mut said).unwrap();
            self.until_ended(ends_ns);
            Some(said)
        }

        /// Looks after it at `now_ns` until it has ended.
        fn until_ended(&mut self, now_ns: u64) {
            while self.desktopd.running.is_some() {
                self.desktopd.look_after(now_ns, true, None);
            }
        }

        fn process(&self) -> i32 {
            self.desktopd.running.as_ref().unwrap().child.id().cast_signed()
        }
    }

    #[test]
    fn it_is_started_with_its_connection_s_number_and_the_person_s_languages() {
        let mut rig = rig("start", SAYS);
        assert_eq!(rig.desktopd.due(None), Some(0));
        assert_eq!(rig.runs_and_ends(5, 6).as_deref(), Some("1  de-AT:en-US"));
        assert!(!rig.desktopd.runs());
    }

    #[test]
    fn it_is_not_started_for_a_person_who_wants_none_or_where_it_is_not() {
        let mut rig = rig("unwanted", SAYS);
        assert!(!rig.desktopd.want(false, 5));
        assert!(rig.desktopd.start(5, languages).is_none());
        assert_eq!(rig.desktopd.due(None), None);
        let mut nowhere = Program::new(rig.folder.join("nothing"));
        assert!(!nowhere.want(true, 5));
        assert!(nowhere.start(5, languages).is_none());
        assert_eq!(nowhere.due(None), None);
    }

    #[test]
    fn one_that_ends_starts_three_times_a_minute_then_once_a_minute_and_the_person_is_told_once() {
        let mut rig = rig("ends", SAYS);
        // The second end within a minute has it start plain.
        for (now, says) in [(1, "1 "), (2, "1 "), (3, "2 plain")] {
            let said = rig.runs_and_ends(now * SECOND, now * SECOND).unwrap();
            assert!(said.starts_with(says), "{now}: {said}");
            assert_eq!(rig.desktopd.take_tells(), now == 3);
        }
        for start in [3 * SECOND + MINUTE_NS, 3 * SECOND + 2 * MINUTE_NS] {
            assert_eq!(rig.desktopd.due(None), Some(start));
            assert!(rig.desktopd.start(start - 1, languages).is_none());
            assert!(rig.runs_and_ends(start, start + 1).unwrap().starts_with("2 plain"));
            assert!(!rig.desktopd.take_tells());
        }
        // One that ran for a minute works again: it starts at once, and
        // whole.
        let start = 3 * SECOND + 3 * MINUTE_NS;
        assert!(rig.runs_and_ends(start, start + MINUTE_NS).is_some());
        let now = start + MINUTE_NS;
        assert!(rig.runs_and_ends(now, now).unwrap().starts_with("1 "));
        assert!(!rig.desktopd.take_tells());
    }

    #[test]
    fn one_that_does_not_run_at_all_is_tried_as_often_as_one_that_ends() {
        let mut rig = rig("broken", SAYS);
        // A program that is there and is none.
        rig.desktopd.program = rig.folder.join("text");
        std::fs::write(&rig.desktopd.program, "no program").unwrap();
        assert!(!rig.desktopd.want(true, 0));
        for now in 1..=3 {
            assert!(rig.desktopd.start(now, languages).is_none());
            assert_eq!(rig.desktopd.take_tells(), now == 3);
        }
        assert_eq!(rig.desktopd.due(None), Some(3 + MINUTE_NS));
    }

    #[test]
    fn one_that_does_not_answer_for_five_seconds_is_killed_and_started_again() {
        let mut rig = rig("hangs", "exec sleep 600");
        let _connection = rig.desktopd.start(1, languages).unwrap();
        let asked = 10 * SECOND;
        assert_eq!(rig.desktopd.due(Some(asked)), Some(asked + HUNG_NS));
        rig.desktopd.look_after(asked + HUNG_NS - 1, true, Some(asked));
        assert!(rig.desktopd.runs());
        // The answer may have come and wait to be read.
        rig.desktopd.look_after(asked + HUNG_NS, true, Some(asked));
        assert!(rig.desktopd.runs());
        assert_eq!(rig.desktopd.due(Some(asked)), Some(asked + HUNG_NS));
        let process = rig.process();
        rig.desktopd.look_after(asked + HUNG_NS + 1, true, Some(asked));
        assert!(!rig.desktopd.runs());
        rig.until_ended(asked + HUNG_NS + 2);
        assert!(sysapi::process::kill(process, 0).is_err());
        assert!(rig.desktopd.start(asked + HUNG_NS + 3, languages).is_some());
    }

    #[test]
    fn one_that_answers_late_or_was_not_waited_for_is_left_alone() {
        let mut rig = rig("answers", "exec sleep 600");
        let _connection = rig.desktopd.start(1, languages).unwrap();
        let (one, other) = (10 * SECOND, 20 * SECOND);
        rig.desktopd.look_after(one + HUNG_NS, true, Some(one));
        // It answered, and was asked again.
        rig.desktopd.look_after(one + HUNG_NS, true, None);
        rig.desktopd.look_after(other + HUNG_NS, true, Some(other));
        assert!(rig.desktopd.runs());
        rig.desktopd.look_after(other + HUNG_NS, true, None);
        // The machine slept for an hour with a ping under way: desktopd has
        // its time from when it woke.
        let (asked, woke) = (30 * SECOND, 60 * MINUTE_NS);
        rig.desktopd.look_after(woke, true, Some(asked));
        rig.desktopd.look_after(woke + 1, true, Some(asked));
        assert!(rig.desktopd.runs());
        assert_eq!(rig.desktopd.due(Some(asked)), Some(woke + HUNG_NS));
        rig.desktopd.look_after(woke + HUNG_NS, true, Some(asked));
        assert!(!rig.desktopd.runs());
    }

    #[test]
    fn a_person_who_wants_none_any_more_has_it_end_and_one_who_does_again_has_it_back() {
        let mut rig = rig("toggled", "cat <&\"$1\" > /dev/null");
        for now in 1..=2 {
            let connection = rig.desktopd.start(now, languages).unwrap();
            assert!(!rig.desktopd.want(true, now), "it is wanted already");
            assert!(rig.desktopd.want(false, now));
            assert!(!rig.desktopd.want(false, now), "it is ending already");
            assert_eq!(rig.desktopd.due(None), Some(now + ENDS_WITHIN_NS));
            connection.shutdown(Shutdown::Write).unwrap();
            rig.until_ended(now);
            assert_eq!(rig.desktopd.due(None), None);
            assert!(!rig.desktopd.want(true, now));
        }
        // That it ended was no fault of its own.
        assert_eq!((rig.desktopd.fell, rig.desktopd.take_tells()), (0, false));
        assert!(rig.desktopd.start(3, languages).is_some());
    }

    #[test]
    fn one_that_lost_its_connection_and_does_not_end_is_killed() {
        let mut rig = rig("lost", "exec sleep 600");
        let _connection = rig.desktopd.start(1, languages).unwrap();
        rig.desktopd.look_after(5, false, None);
        assert!(!rig.desktopd.runs());
        assert_eq!(rig.desktopd.due(None), Some(5 + ENDS_WITHIN_NS));
        rig.desktopd.look_after(5 + ENDS_WITHIN_NS, false, None);
        rig.until_ended(6 + ENDS_WITHIN_NS);
        assert_eq!(rig.desktopd.fell, 1);
    }

    #[test]
    fn it_has_a_second_to_end_with_the_desktop_and_is_killed_then() {
        let mut rig = rig("end", "cat <&\"$1\" > /dev/null; sleep 0.1; printf kept >&\"$1\"");
        let mut connection = rig.desktopd.start(1, languages).unwrap();
        connection.shutdown(Shutdown::Write).unwrap();
        rig.desktopd.end();
        let mut said = String::new();
        connection.read_to_string(&mut said).unwrap();
        assert_eq!(said, "kept");
        let mut rig = self::rig("stays", "exec sleep 600");
        let _connection = rig.desktopd.start(1, languages).unwrap();
        let (process, start) = (rig.process(), Instant::now());
        rig.desktopd.end();
        assert!(start.elapsed() >= ENDS_WITHIN);
        assert!(sysapi::process::kill(process, 0).is_err());
    }
}
