// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Ending a program that does not answer (`end-program`), and having one
//! that was paused go on (`go-on-program`): the person pressed *End it* or
//! *Go on* in the box their window server shows for a window whose program
//! is stuck. Which processes are the program's is the same for both.
//!
//! The window server names the process that connected to it, by the
//! kernel's word, and sessiond adds the session the line came from. Neither
//! is taken for more than that: which processes end is worked out here, from
//! `/processes` and from the runners authd noted ([`run_notes`]), so that a
//! window server gone wrong ends no program but one its own person started
//! in its own session. A process number is never used twice while the
//! machine runs, so the process named is the one that connected, or gone.
//!
//! They are killed at once: a program that does not answer its window server
//! seldom answers SIGTERM, and the person was told that unsaved work is
//! lost.

use std::path::Path;
use std::time::Duration;

use accounts::request::{Answer, StartedFor};

use super::screens::{Within, failed};
use super::{Authd, END_PASSES, Files, Peer, people, run_notes};
use crate::proc::{self, Process};

/// How many parents of a program are looked at for its runner, which is as
/// deep as any chain of programs goes.
const DEEPEST: usize = 64;

/// How long authd waits between two looks at what is left.
const PAUSE: Duration = Duration::from_millis(5);

/// How many processes one kill(1) is given, so that its arguments fit.
const HELPED_MOST: usize = 256;

/// kill(1), run as the person for the processes that are not below authd.
const KILL: &str = "/system/commands/kill";

/// The screen session a program is ended in.
#[derive(Debug, Clone, Copy)]
struct Session {
    /// Its number, its login session's and its keeper's.
    number: u64,
    /// Its person's account.
    uid: u32,
    /// Its first program, `login --screen`, if authd knows it.
    first: Option<u64>,
}

impl Session {
    /// The session's first program: the one authd started, or, after authd
    /// started again, the oldest of the person's own programs there, as
    /// nothing else runs in their domain before it.
    fn first(&self, all: &[Process]) -> Option<u64> {
        let own = |p: &&Process| p.login == self.number && !people::is_of_screen(&p.domain_path);
        self.first.or_else(|| all.iter().filter(own).map(|p| p.number).min())
    }

    /// Why `process` may not be ended for this session's person, if so.
    /// `first` is the session's first program.
    fn refuses(&self, process: &Process, first: Option<u64>) -> Option<&'static str> {
        if process.login != self.number {
            return Some("it is not of this session");
        }
        if process.user != self.uid {
            return Some("it runs as another account");
        }
        // The keeper, the window server, the desktop and the service for AI
        // clients run in the screen's domain; the first program's end signs
        // the person out.
        let desktop = process.number == self.number
            || people::is_of_screen(&process.domain_path)
            || first == Some(process.number);
        desktop.then_some("it is part of the desktop")
    }
}

/// Whether `process` runs: a zombie has ended and only waits for its parent.
fn runs(process: &Process) -> bool {
    !process.zombie() && process.state != "exited"
}

/// The processes of one program: its top first, then those below it.
#[derive(Debug, PartialEq, Eq)]
struct Program(Vec<u64>);

impl Program {
    /// The program that `process` is of, in `session`, by `all` the
    /// kernel's processes. `ran` says whether authd started a process as an
    /// app's runner: the app is everything below the nearest one, which runs
    /// nothing else. A program under no runner is itself and what it started.
    ///
    /// # Errors
    ///
    /// Why it may not be ended, in words that go after the process's number.
    fn of(
        process: u64,
        session: &Session,
        all: &[Process],
        ran: impl Fn(u64) -> bool,
    ) -> Result<Program, &'static str> {
        let find = |number: u64| all.iter().find(|p| p.number == number && runs(p));
        let named = find(process).ok_or("it is not running")?;
        let first = session.first(all);
        if let Some(why) = session.refuses(named, first) {
            return Err(why);
        }
        let mut top = named.number;
        let mut at = Some(named);
        for _ in 0..DEEPEST {
            let Some(p) = at.filter(|p| session.refuses(p, first).is_none()) else { break };
            if ran(p.number) {
                top = p.number;
                break;
            }
            at = find(p.parent);
        }
        let mut program = Program(vec![top]);
        program.grow(session, all);
        Ok(program)
    }

    /// Takes in what runs below the program's processes by `all`. What is
    /// not the person's stays out, as a command under elevate(8) does, and
    /// so does the desktop's.
    fn grow(&mut self, session: &Session, all: &[Process]) {
        let first = session.first(all);
        let mut next = 0;
        while let Some(&parent) = self.0.get(next) {
            for p in all.iter().filter(|p| p.parent == parent && runs(p)) {
                if session.refuses(p, first).is_none() && !self.0.contains(&p.number) {
                    self.0.push(p.number);
                }
            }
            next += 1;
        }
    }

    /// The program's processes that still run by `all`, those it made since
    /// among them.
    fn left(&mut self, session: &Session, all: &[Process]) -> Vec<u64> {
        self.grow(session, all);
        let still = |number: &u64| all.iter().any(|p| p.number == *number && runs(p));
        self.0.iter().copied().filter(still).collect()
    }
}

/// What ending a program needs of the system.
trait System {
    /// The kernel's processes now.
    fn processes(&mut self) -> Result<Vec<Process>, String>;
    /// Kills `process`. False when the kernel does not let authd.
    fn kill(&mut self, process: u64) -> bool;
    /// Has `processes` killed by a program of the person's.
    fn kill_as_person(&mut self, processes: &[u64]) -> Result<(), String>;
    /// Waits a moment for what was killed to end.
    fn pause(&mut self);
}

/// Kills `program` until nothing of it is left, as a process may make
/// another as it ends: how many processes it had.
///
/// # Errors
///
/// What kept the rest from ending, in words.
fn end(
    program: &mut Program,
    session: &Session,
    system: &mut impl System,
) -> Result<usize, String> {
    let mut left = program.0.clone();
    let mut asked: Vec<u64> = Vec::new();
    for _ in 0..END_PASSES {
        let mut refused: Vec<u64> = left.into_iter().filter(|&p| !system.kill(p)).collect();
        refused.retain(|process| !asked.contains(process));
        refused.truncate(HELPED_MOST);
        if !refused.is_empty() {
            system.kill_as_person(&refused)?;
            asked.extend(refused);
        }
        system.pause();
        left = program.left(session, &system.processes()?);
        if left.is_empty() {
            return Ok(program.0.len());
        }
    }
    Err(format!("{} of its processes did not end", left.len()))
}

/// The machine authd runs on, for a program of `user`'s.
struct Machine<'a> {
    authd: &'a mut Authd,
    files: &'a Files,
    number: u64,
    user: &'a accounts::User,
    /// The signal that is sent.
    signal: i32,
}

impl System for Machine<'_> {
    fn processes(&mut self) -> Result<Vec<Process>, String> {
        proc::processes().map_err(|err| format!("{} cannot be read: {err}", proc::PROC))
    }

    fn kill(&mut self, process: u64) -> bool {
        // No process has a number past what kill(2) takes.
        let Ok(process) = i32::try_from(process) else { return true };
        // One that ended meanwhile is found gone at the next look.
        !sysapi::process::kill(process, self.signal)
            .is_err_and(|err| err.raw_os_error() == Some(libc::EPERM))
    }

    /// The kernel lets authd signal what is below it, which leaves out the
    /// orphans of a program that ended and everything started before authd
    /// itself was started again. The person may signal their own programs in
    /// their own domain (ADR 0526), so kill(1) does it as them.
    fn kill_as_person(&mut self, processes: &[u64]) -> Result<(), String> {
        let numbers: Vec<String> = processes.iter().map(u64::to_string).collect();
        let named = if self.signal == libc::SIGCONT { "-CONT" } else { "-KILL" };
        let mut command = vec![KILL, named];
        command.extend(numbers.iter().map(String::as_str));
        let command = (&*command, StartedFor::Person, None);
        let (files, number, user) = (self.files, self.number, self.user);
        self.authd.start_in_screen(files, number, user, command, Within::OwnDomain)?;
        // From there it reaches nothing that runs apart from it.
        if self.authd.people.has_apart(user.uid) {
            self.authd.start_in_screen(files, number, user, command, Within::Apart)?;
        }
        Ok(())
    }

    fn pause(&mut self) {
        std::thread::sleep(PAUSE);
    }
}

impl Authd {
    /// `end-program`: ends the program that `process` is of, in screen
    /// session `number`, for the session's person: sessiond's to ask.
    pub(super) fn end_program(
        &mut self,
        files: &Files,
        number: u64,
        process: u64,
        peer: Peer,
    ) -> Answer {
        let user = match self.running_screen(files, number, peer) {
            Ok(user) => user,
            Err(refusal) => return refusal,
        };
        let session = Session { number, uid: user.uid, first: self.screens.first_of(number) };
        let folder = Path::new(run_notes::FOLDER);
        let ran = |at| {
            run_notes::read(folder, at, user.uid).is_some_and(|note| note.screen == Some(number))
        };
        let signal = libc::SIGKILL;
        let mut machine = Machine { authd: self, files, number, user: &user, signal };
        let ended = machine.processes().and_then(|all| {
            let mut program = Program::of(process, &session, &all, ran)?;
            end(&mut program, &session, &mut machine)
        });
        let name = &user.name;
        match ended {
            Ok(count) => {
                audit!(
                    "{name} ended the program of process {process} in screen session {number}, \
                     which did not answer: {count} processes"
                );
                Answer::Done(count.to_string())
            }
            Err(why) => {
                audit!(
                    "{name} did not end the program of process {process} in screen session \
                     {number}: {why}"
                );
                failed(&format!("process {process} was not ended: {why}"))
            }
        }
    }
}

/// Has `program` go on, with every other copy of the program of `process`
/// that the person has in `session`, as System monitor pauses them together:
/// how many processes that is.
///
/// # Errors
///
/// Why they were not signaled, in words.
fn go_on(
    program: &mut Program,
    process: u64,
    session: &Session,
    all: &[Process],
    system: &mut impl System,
) -> Result<usize, String> {
    if let Some(named) = all.iter().find(|p| p.number == process && p.program.is_some()) {
        let first = session.first(all);
        let same = |p: &&Process| {
            (&p.program, &p.name, &p.domain_path)
                == (&named.program, &named.name, &named.domain_path)
                && runs(p)
                && session.refuses(p, first).is_none()
        };
        for other in all.iter().filter(same) {
            if !program.0.contains(&other.number) {
                program.0.push(other.number);
            }
        }
        program.grow(session, all);
    }
    let mut refused: Vec<u64> = program.0.iter().copied().filter(|&p| !system.kill(p)).collect();
    refused.truncate(HELPED_MOST);
    if !refused.is_empty() {
        system.kill_as_person(&refused)?;
    }
    Ok(program.0.len())
}

impl Authd {
    /// `go-on-program`: has the program that `process` is of go on, in screen
    /// session `number`, for the session's person: sessiond's to ask.
    pub(super) fn go_on_program(
        &mut self,
        files: &Files,
        number: u64,
        process: u64,
        peer: Peer,
    ) -> Answer {
        let user = match self.running_screen(files, number, peer) {
            Ok(user) => user,
            Err(refusal) => return refusal,
        };
        let session = Session { number, uid: user.uid, first: self.screens.first_of(number) };
        let folder = Path::new(run_notes::FOLDER);
        let ran = |at| {
            run_notes::read(folder, at, user.uid).is_some_and(|note| note.screen == Some(number))
        };
        let signal = libc::SIGCONT;
        let mut machine = Machine { authd: self, files, number, user: &user, signal };
        let told = machine.processes().and_then(|all| {
            let mut program = Program::of(process, &session, &all, ran)?;
            go_on(&mut program, process, &session, &all, &mut machine)
        });
        let name = &user.name;
        match told {
            Ok(count) => {
                audit!(
                    "{name} had the program of process {process} in screen session {number} go \
                     on: {count} processes"
                );
                Answer::Done(count.to_string())
            }
            Err(why) => {
                audit!(
                    "{name} did not have the program of process {process} in screen session \
                     {number} go on: {why}"
                );
                failed(&format!("process {process} does not go on: {why}"))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALICE: u32 = 1000;
    const SESSION: Session = Session { number: 10, uid: ALICE, first: Some(20) };

    /// A process of Alice's in her own domain and session 10.
    fn own(number: u64, parent: u64) -> Process {
        Process {
            number,
            parent,
            user: ALICE,
            login: 10,
            state: "running".into(),
            run: "sleeping".into(),
            domain_path: "people/alice".into(),
            ..Process::default()
        }
    }

    /// One of the desktop's, in the screen's domain.
    fn desktop(number: u64, parent: u64) -> Process {
        Process { domain_path: "people/=screen-alice".into(), ..own(number, parent) }
    }

    /// Alice's session: the keeper 10, the window server 11 and the taskbar
    /// 12; `login --screen` 20 with the terminal 21, its shell 22 and a game
    /// 23 with a helper 24; the runner 30 of an app 31 with a child 32; and
    /// under the shell a command 25 that elevate runs as root.
    fn machine() -> Vec<Process> {
        vec![
            Process { user: 0, login: 0, domain_path: "services/authd".into(), ..own(1, 0) },
            desktop(10, 1),
            desktop(11, 10),
            desktop(12, 11),
            own(20, 1),
            own(21, 20),
            own(22, 21),
            own(23, 22),
            own(24, 23),
            Process { user: 0, ..own(25, 22) },
            own(30, 1),
            own(31, 30),
            own(32, 31),
        ]
    }

    fn ran(process: u64) -> bool {
        process == 30
    }

    fn of(process: u64, all: &[Process]) -> Result<Vec<u64>, &'static str> {
        Program::of(process, &SESSION, all, ran).map(|program| program.0)
    }

    #[test]
    fn a_program_is_itself_and_what_it_started() {
        assert_eq!(of(23, &machine()), Ok(vec![23, 24]));
        assert_eq!(of(24, &machine()), Ok(vec![24]));
        // The command that runs as root is not Alice's to end.
        assert_eq!(of(21, &machine()), Ok(vec![21, 22, 23, 24]));
    }

    #[test]
    fn an_app_is_its_runner_and_everything_below_it() {
        for process in [30, 31, 32] {
            assert_eq!(of(process, &machine()), Ok(vec![30, 31, 32]), "{process}");
        }
        // Where one app runs another, the nearest runner's ends.
        let both = |process| process == 30 || process == 31;
        let nearest = Program::of(32, &SESSION, &machine(), both);
        assert_eq!(nearest, Ok(Program(vec![31, 32])));
    }

    #[test]
    fn a_process_that_is_gone_is_refused() {
        assert_eq!(of(99, &machine()), Err("it is not running"));
        let mut all = machine();
        all[7].run = "zombie".into();
        assert_eq!(of(23, &all), Err("it is not running"));
        let mut all = machine();
        all[7].state = "exited".into();
        assert_eq!(of(23, &all), Err("it is not running"));
    }

    #[test]
    fn a_program_of_root_s_or_of_another_account_is_refused() {
        assert_eq!(of(25, &machine()), Err("it runs as another account"));
        let mut all = machine();
        all[7].user = 1001;
        assert_eq!(of(23, &all), Err("it runs as another account"));
    }

    #[test]
    fn a_program_of_another_login_session_is_refused() {
        let mut all = machine();
        all[7].login = 11;
        assert_eq!(of(23, &all), Err("it is not of this session"));
        assert_eq!(of(1, &all), Err("it is not of this session"));
    }

    #[test]
    fn no_part_of_the_desktop_is_ended() {
        for process in [10, 11, 12, 20] {
            assert_eq!(of(process, &machine()), Err("it is part of the desktop"), "{process}");
        }
        // The keeper is one whatever its domain.
        let mut all = machine();
        all[1].domain_path = "people/alice".into();
        assert_eq!(of(10, &all), Err("it is part of the desktop"));
    }

    #[test]
    fn the_first_program_is_known_after_authd_started_again() {
        let again = Session { first: None, ..SESSION };
        let of = |process| Program::of(process, &again, &machine(), ran).map(|program| program.0);
        assert_eq!(of(20), Err("it is part of the desktop"));
        assert_eq!(of(21), Ok(vec![21, 22, 23, 24]));
    }

    #[test]
    fn a_runner_of_another_session_is_not_the_top() {
        let mut all = machine();
        all[10].login = 11;
        assert_eq!(of(31, &all), Ok(vec![31, 32]));
    }

    #[test]
    fn parents_that_go_round_end_the_search() {
        let all = [own(40, 41), own(41, 40)];
        let round = Program::of(40, &Session { first: Some(20), ..SESSION }, &all, |_| false);
        assert_eq!(round, Ok(Program(vec![40, 41])));
    }

    /// A machine whose processes end when they are killed.
    #[derive(Default)]
    struct Fake {
        all: Vec<Process>,
        /// Those that are not below authd.
        apart: Vec<u64>,
        /// Those that no signal ends.
        stuck: Vec<u64>,
        /// One that starts as the first is killed.
        late: Option<Process>,
        killed: Vec<u64>,
        helped: Vec<Vec<u64>>,
    }

    impl Fake {
        fn take(&mut self, process: u64) {
            self.killed.push(process);
            self.all.extend(self.late.take());
            if !self.stuck.contains(&process) {
                self.all.retain(|p| p.number != process);
            }
        }
    }

    impl System for Fake {
        fn processes(&mut self) -> Result<Vec<Process>, String> {
            Ok(self.all.clone())
        }

        fn kill(&mut self, process: u64) -> bool {
            let may = !self.apart.contains(&process);
            if may {
                self.take(process);
            }
            may
        }

        fn kill_as_person(&mut self, processes: &[u64]) -> Result<(), String> {
            self.helped.push(processes.to_vec());
            processes.iter().for_each(|&process| self.take(process));
            Ok(())
        }

        fn pause(&mut self) {}
    }

    fn end_in(fake: &mut Fake, process: u64) -> Result<usize, String> {
        let mut program = Program::of(process, &SESSION, &fake.all, ran).unwrap();
        end(&mut program, &SESSION, fake)
    }

    #[test]
    fn a_program_is_killed_from_its_top_with_what_it_makes_meanwhile() {
        let mut fake = Fake { all: machine(), late: Some(own(33, 31)), ..Fake::default() };
        assert_eq!(end_in(&mut fake, 32), Ok(4));
        assert_eq!(fake.killed, [30, 31, 32, 33]);
        assert!(fake.helped.is_empty());
        // Everything else runs on.
        assert_eq!(fake.all.len(), machine().len() - 3);
    }

    #[test]
    fn what_is_not_below_authd_is_killed_as_the_person_and_asked_once() {
        let mut fake = Fake { all: machine(), apart: vec![23, 24], ..Fake::default() };
        assert_eq!(end_in(&mut fake, 23), Ok(2));
        assert_eq!(fake.helped, [vec![23, 24]]);
        let mut fake = Fake { all: machine(), apart: vec![24], stuck: vec![24], ..Fake::default() };
        assert_eq!(end_in(&mut fake, 24).unwrap_err(), "1 of its processes did not end");
        assert_eq!(fake.helped, [vec![24]]);
    }

    /// Notes what is signaled.
    struct Told(Vec<u64>);

    impl System for Told {
        fn processes(&mut self) -> Result<Vec<Process>, String> {
            Ok(Vec::new())
        }

        fn kill(&mut self, process: u64) -> bool {
            self.0.push(process);
            true
        }

        fn kill_as_person(&mut self, _: &[u64]) -> Result<(), String> {
            Ok(())
        }

        fn pause(&mut self) {}
    }

    #[test]
    fn go_on_reaches_every_copy_of_the_program_and_what_they_started() {
        let tool = |mut process: Process| {
            process.program = Some("/system/commands/tool".into());
            process
        };
        let mut all = machine();
        // Two copies of one program, one of them with a child, and one of
        // root's that runs the same file.
        all.push(tool(own(40, 20)));
        all.push(tool(own(41, 20)));
        all.push(own(42, 41));
        all.push(tool(Process { user: 0, ..own(43, 20) }));
        let mut program = Program::of(40, &SESSION, &all, ran).unwrap();
        let mut told = Told(Vec::new());
        assert_eq!(go_on(&mut program, 40, &SESSION, &all, &mut told), Ok(3));
        told.0.sort_unstable();
        assert_eq!(told.0, [40, 41, 42]);
    }
}
