// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The programs the system started for a launcher, by their processes
//! (ADR 1200).
//!
//! The answer to a start names the process: the program's own for a
//! program of the system, such as a terminal, and the runner's for a
//! bundle's app, which lives as long as the app does. Whoever started a
//! program so says whose its windows are ([`super::belongs`]), which the
//! program itself has no part in.
//!
//! What desktopd starts itself, as a page of Help or a file that another
//! program had opened, is answered by nobody. desktopd says before which
//! launcher it starts, and gives the program the token that it is told
//! ([`Started::expect`]). A program of the system's that names that token for
//! its window is that launcher's then ([`Started::came`]): once, as the token
//! is good for one.
//!
//! In a screen session a window server that takes another's place started
//! none of the programs whose windows come back to it. sessiond, which has
//! each of them started, tells it what they were started for before desktopd
//! is there to be told of a window.

use std::collections::VecDeque;

use crate::typed;

/// The launcher of the system's terminal.
pub const TERMINAL: &str = "terminal";

/// The most programs that are kept, the ones started last: as many as may
/// be connected to the desktop at a time.
const STARTED_MOST: usize = crate::clients::CLIENTS_MAX;

/// How long what desktopd starts itself is waited for: a program that is
/// slower than that was not started, or never opened a window for it.
const EXPECTED_NS: u64 = 120_000_000_000;

/// The most starts of desktopd's own that are waited for, the last ones: a
/// program that has others started does so once a second.
const EXPECTED_MOST: usize = 64;

/// How the first window of a program that was started is to open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct First {
    /// Whether the person asked for the start.
    pub by_person: bool,
    /// When it was asked for, on the monotonic clock.
    pub at_ns: u64,
}

/// A program that was started.
#[derive(Debug)]
struct Program {
    process: u64,
    launcher: String,
    /// How its first window opens, until it has.
    first: Option<First>,
    /// Whether it was started without the person asking for it.
    quiet: bool,
}

/// A program that desktopd starts itself, with what another had opened. Its
/// process is not known.
#[derive(Debug)]
struct Expected {
    launcher: String,
    /// The token that it is given. A program of the system's names it, and an
    /// app in a sandbox may.
    token: String,
    first: First,
}

impl Expected {
    /// Whether its window may still come at `now_ns`.
    fn is_waited_for(&self, now_ns: u64) -> bool {
        now_ns.saturating_sub(self.first.at_ns) <= EXPECTED_NS
    }
}

/// The programs that were started, in the order they were.
#[derive(Debug)]
pub struct Started {
    programs: VecDeque<Program>,
    expected: VecDeque<Expected>,
    /// Whether a process still runs.
    runs: fn(u64) -> bool,
}

impl Default for Started {
    fn default() -> Started {
        // The processes of the tests are made up.
        let runs = if cfg!(test) { |_| true } else { typed::runs };
        Started { programs: VecDeque::new(), expected: VecDeque::new(), runs }
    }
}

impl Started {
    /// The process `process` was started for `launcher`, which is empty for a
    /// command that is no launcher's, and its first
    /// window opens as `first` says, if that is said. The programs that
    /// ended are forgotten: a session starts programs for weeks, and the
    /// number of one that ended is given to another.
    pub fn add(&mut self, process: u64, launcher: &str, first: Option<First>) {
        let runs = self.runs;
        self.programs.retain(|program| program.process != process && runs(program.process));
        if self.programs.len() == STARTED_MOST {
            self.programs.pop_front();
        }
        let quiet = first.is_some_and(|first| !first.by_person);
        self.programs.push_back(Program { process, launcher: launcher.to_owned(), first, quiet });
    }

    /// desktopd is about to start `launcher` with the token `token`. The next
    /// window of an app in a sandbox that names no token opens as `first`
    /// says. The system's own programs name the one they are given.
    pub fn expect(&mut self, launcher: &str, token: &str, first: First) {
        self.expected.retain(|one| one.is_waited_for(first.at_ns));
        if self.expected.len() == EXPECTED_MOST {
            self.expected.pop_front();
        }
        let (launcher, token) = (launcher.to_owned(), token.to_owned());
        self.expected.push_back(Expected { launcher, token, first });
    }

    /// The program that was given `token` named it for a window: `process`, if
    /// it is one of the person's own outside a sandbox. That process is of the
    /// launcher that the token was made for from here on, if that is one of the
    /// system's, the process is known as no other's and what was started is
    /// waited for still at `now_ns`: a token that is found later, as in what a
    /// program left behind, names nobody. Returns whether it is.
    pub fn came(&mut self, token: &str, process: Option<u64>, now_ns: u64) -> bool {
        let at = self.expected.iter().position(|expected| expected.token == token);
        let Some(expected) = at.and_then(|at| self.expected.remove(at)) else { return false };
        let is_systems = !expected.launcher.contains('/') && expected.is_waited_for(now_ns);
        let process = process.filter(|process| is_systems && self.launcher_of(*process).is_none());
        if let Some(process) = process {
            self.add(process, &expected.launcher, None);
        }
        process.is_some()
    }

    /// The process `process` is a terminal that the system started, and its
    /// windows are the terminal's. One whose launcher is known already stays
    /// that launcher's: sessiond says each terminal again when it or the
    /// window server was started again, also one that a launcher of the
    /// person's own runs in.
    pub fn add_terminal(&mut self, process: u64) {
        if self.launcher_of(process).is_none() {
            self.add(process, TERMINAL, None);
        }
    }

    /// The programs that still run.
    fn running(&self) -> impl Iterator<Item = &Program> {
        self.programs.iter().filter(|program| (self.runs)(program.process))
    }

    /// The launcher the process `process` was started for.
    pub fn launcher_of(&self, process: u64) -> Option<&str> {
        let program = self.running().find(|program| program.process == process)?;
        Some(&*program.launcher).filter(|launcher| !launcher.is_empty())
    }

    /// Whether the process `process` was started, and the person did not ask
    /// for it.
    pub fn is_quiet(&self, process: u64) -> bool {
        self.running().any(|program| program.process == process && program.quiet)
    }

    /// The launcher of the bundle `bundle` that its app was started with,
    /// if all that run of it were started with one.
    pub fn launcher_of_bundle(&self, bundle: &str) -> Option<&str> {
        let mut with = self.running().filter(|program| is_of(&program.launcher, bundle));
        let first = &*with.next()?.launcher;
        with.all(|program| program.launcher == first).then_some(first)
    }

    /// How the window that opens for the process `process`, or of the
    /// bundle `bundle`, is to open, if it is the first of a program that
    /// was started. It is said once for each start.
    pub fn first_of(&mut self, process: u64, bundle: Option<&str>) -> Option<First> {
        let its = |program: &&mut Program| match bundle {
            Some(bundle) => is_of(&program.launcher, bundle) && program.first.is_some(),
            None => program.process == process,
        };
        if let Some(program) = self.programs.iter_mut().find(its) {
            return program.first.take();
        }
        let bundle = bundle?;
        let at = self.expected.iter().position(|one| is_of(&one.launcher, bundle))?;
        self.expected.remove(at).map(|expected| expected.first)
    }

    /// Has `runs` say whether a program still runs.
    #[cfg(test)]
    pub fn running_as(&mut self, runs: fn(u64) -> bool) {
        self.runs = runs;
    }
}

/// Whether the launcher of the ID `launcher` is one of the bundle
/// `bundle`.
pub fn is_of(launcher: &str, bundle: &str) -> bool {
    launcher.split_once('/').is_some_and(|(of, _)| of == bundle)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOTES: &str = "org.example.notes";

    #[test]
    fn a_process_is_the_launcher_s_it_was_started_for_until_it_ends() {
        let mut started = Started::default();
        started.add(40, TERMINAL, None);
        started.add(41, "help", None);
        assert_eq!(started.launcher_of(40), Some(TERMINAL));
        assert_eq!(started.launcher_of(42), None);
        // The number of a program that ended is another's.
        started.running_as(|process| process != 40);
        assert_eq!(started.launcher_of(40), None);
        started.add(43, "help", None);
        assert_eq!(started.programs.len(), 2);
        // A command that is no launcher's has none, and opens as it is to.
        let first = First { by_person: true, at_ns: 1 };
        started.add(44, "", Some(first));
        assert_eq!(started.launcher_of(44), None);
        assert_eq!(started.first_of(44, None), Some(first));
        started.running_as(|process| process != 44);
        // One started again under the same number is the newer's alone.
        started.add(41, TERMINAL, None);
        assert_eq!(started.launcher_of(41), Some(TERMINAL));
        assert_eq!(started.programs.len(), 2);
    }

    #[test]
    fn a_terminal_is_the_terminal_s_unless_it_was_started_for_another_launcher() {
        let mut started = Started::default();
        started.add_terminal(40);
        assert_eq!(started.launcher_of(40), Some(TERMINAL));
        started.add(41, "own/backup", None);
        started.add_terminal(41);
        assert_eq!(started.launcher_of(41), Some("own/backup"));
        // One that ended has no say in whose the next of its number is.
        started.running_as(|process| process != 41);
        started.add_terminal(41);
        started.running_as(|_| true);
        assert_eq!(started.launcher_of(41), Some(TERMINAL));
    }

    #[test]
    fn a_bundle_s_app_is_the_launcher_s_it_runs_from_if_that_is_one() {
        let mut started = Started::default();
        started.add(40, "org.example.notes/main", None);
        started.add(41, "org.example.notes.extra/other", None);
        assert_eq!(started.launcher_of_bundle(NOTES), Some("org.example.notes/main"));
        started.add(42, "org.example.notes/quick", None);
        assert_eq!(started.launcher_of_bundle(NOTES), None);
        started.running_as(|process| process != 40);
        assert_eq!(started.launcher_of_bundle(NOTES), Some("org.example.notes/quick"));
        assert_eq!(started.launcher_of_bundle("notes"), None);
    }

    #[test]
    fn how_the_first_window_opens_is_said_once_for_each_start() {
        let mut started = Started::default();
        let first = |at_ns| Some(First { by_person: true, at_ns });
        started.add(40, TERMINAL, first(1));
        started.add(41, "org.example.notes/main", first(2));
        started.add(42, "org.example.notes/main", first(3));
        assert_eq!(started.first_of(40, None), first(1));
        assert_eq!(started.first_of(40, None), None);
        started.add(43, TERMINAL, Some(First { by_person: false, at_ns: 4 }));
        assert!(started.first_of(43, None).is_some());
        assert_eq!([40, 43, 44].map(|process| started.is_quiet(process)), [false, true, false]);
        // The processes of a bundle's windows are not its runners'.
        assert_eq!(started.first_of(90, Some(NOTES)), first(2));
        assert_eq!(started.first_of(90, Some(NOTES)), first(3));
        assert_eq!(started.first_of(90, Some(NOTES)), None);
    }

    #[test]
    fn a_window_of_what_desktopd_starts_opens_as_was_said_once_or_as_the_token_it_names() {
        let mut started = Started::default();
        let first = |at_ns| First { by_person: false, at_ns };
        started.expect("org.example.notes/main", "a1", first(1));
        started.expect("org.example.notes/main", "a2", first(2));
        started.expect("settings", "a3", first(3));
        assert_eq!(started.first_of(90, None), None, "a program of the system's names its token");
        assert_eq!(started.first_of(90, Some("org.example.other")), None);
        started.came("a1", None, 2);
        assert_eq!(started.first_of(90, Some(NOTES)), Some(first(2)));
        assert_eq!(started.first_of(90, Some(NOTES)), None);
        started.expect("org.example.notes/main", "a4", first(4));
        started.expect("settings", "a5", first(5 + EXPECTED_NS));
        assert_eq!(started.first_of(90, Some(NOTES)), None, "it never came");
        for at_ns in 0..=EXPECTED_MOST as u64 {
            started.expect("org.example.notes/main", "", first(at_ns));
        }
        assert_eq!(started.first_of(90, Some(NOTES)), Some(first(1)));
        assert_eq!(started.expected.len(), EXPECTED_MOST - 1);
    }

    #[test]
    fn a_program_of_the_system_s_is_the_launcher_s_whose_token_it_names_once() {
        let mut started = Started::default();
        let first = First { by_person: true, at_ns: 1 };
        for (launcher, token) in
            [("help", "a1"), ("atlas", "a2"), ("org.example.notes/main", "a3"), ("help", "a4")]
        {
            started.expect(launcher, token, first);
        }
        assert!(!started.came("made up", Some(40), 2));
        assert!(started.came("a1", Some(40), 2));
        assert_eq!(started.launcher_of(40), Some("help"));
        assert!(!started.came("a1", Some(41), 2), "it is good once");
        assert!(!started.came("a2", Some(40), 2), "it is Help still");
        assert_eq!(started.launcher_of(40), Some("help"));
        // A bundle's app is known by its runner, and one in a sandbox is none
        // of the system's.
        assert!(!started.came("a3", Some(42), 2) && !started.came("a4", None, 2));
        assert_eq!(started.launcher_of(42), None);
        // What was started never opened a window, and another finds its token.
        started.expect("settings", "a5", first);
        assert!(!started.came("a5", Some(42), 2 + EXPECTED_NS));
        assert_eq!(started.launcher_of(42), None);
    }

    #[test]
    fn no_more_programs_are_kept_than_may_connect() {
        let mut started = Started::default();
        for process in 0..STARTED_MOST as u64 + 2 {
            started.add(process, TERMINAL, None);
        }
        assert_eq!(started.programs.len(), STARTED_MOST);
        assert_eq!(started.launcher_of(1), None);
        assert_eq!(started.launcher_of(2), Some(TERMINAL));
    }
}
