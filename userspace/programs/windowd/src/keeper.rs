// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `desktop`, the command a person types: it keeps a desktop's session
//! while the window server serves it (desktop(1), ADR 0847). The same
//! keeper, started as `windowd --keep-screen`, keeps a screen session
//! (see [`run_screen`]).
//!
//! `desktop` makes the sockets programs find the desktop at, starts the
//! window server, which is this program again as `windowd --serve`, and
//! starts the person's command once that server says the desktop is up.
//! It draws nothing and reads nothing from the sockets: all it holds is
//! what must outlast a window server.
//!
//! The window server says two words on a pipe it is handed, a line
//! each: `up` once it serves the desktop, and `shown` once its first
//! frame is on a screen. The second is how `desktop` knows that the
//! desktop came up (`came_up`, ADR 0891).
//!
//! When the window server ends, how it ended says what comes next:
//!
//! - with status 0, the person ended the desktop, and `desktop` ends
//!   with 0;
//! - with status 75 it asked to be started again, as SIGUSR2 has it do
//!   after an update, and a signal or a panic ended one that went
//!   wrong: another is started in its place, told that it is not the
//!   first (`--again`). The sockets were open all along, so a program
//!   that connects meanwhile finds the new one;
//! - with any other status it said why the desktop cannot go on, and
//!   `desktop` ends with that status.
//!
//! More than [`STARTS_MOST`] starts within [`STARTS_WITHIN`] end the
//! desktop: a window server that cannot stay up is not started for
//! ever. Why a window server ended and why the desktop did are kept in
//! the system's log as well as said (`log`). When the command ends,
//! `desktop` ends the window server and ends with the command's status.
//! SIGTERM, SIGHUP and SIGINT end the desktop; SIGUSR1 and SIGUSR2 are
//! passed on to the window server.
//!
//! A screen session's keeper is started by authd as the person, with
//! the holder of the screens, its end of the link to sessiond and the
//! two listening sockets already open as descriptors 3 to 6. It binds
//! nothing, runs no command and has no pipe to hear from: the window
//! server says `up` on the link itself. It hands all four descriptors
//! to each window server it starts, so the sockets and the link outlast
//! one. A window server that ends is started again as above, and one
//! that cannot stay up ends the keeper with a failure status, which
//! ends the session.

use std::collections::VecDeque;
use std::ffi::OsString;
use std::fs::File;
use std::io::{self, Read};
use std::os::fd::{AsFd, BorrowedFd, OwnedFd, RawFd};
use std::os::unix::process::ExitStatusExt;
use std::path::PathBuf;
use std::process::{Child, Command, ExitCode, ExitStatus};
use std::time::{Duration, Instant};

use radix_abi::display::RETURN;
use sysapi::poll::{PollFd, poll};
use sysapi::signal::{self, Caught};
use sysapi::{Pid, fd, numbered, process};

use crate::came_up::CameUp;
use crate::log;
use crate::socket::{Place, Sockets};

/// The window server, as `desktop` starts it.
#[cfg(not(feature = "test-input"))]
const SERVER: &str = "/system/commands/windowd";

/// The exit status of a window server that asks to be started again.
pub const AGAIN: u8 = 75;

/// What the window server says on its pipe once it serves the desktop,
/// and once its first frame is on a screen.
pub const UP: &[u8] = b"up\n";
pub const SHOWN: &[u8] = b"shown\n";

/// The exit status of a Rust program that panicked.
const PANICKED: i32 = 101;

/// The exit status of a command a signal ended, less the signal's
/// number, as the shell gives it.
const SIGNALLED: u8 = 128;

/// How many times the window server is started within
/// [`STARTS_WITHIN`], at most.
pub const STARTS_MOST: usize = 3;

/// The time [`STARTS_MOST`] counts in.
pub const STARTS_WITHIN: Duration = Duration::from_secs(60);

/// How long a window server that was asked to end has to do so before
/// it is ended with SIGKILL.
const ENDS_WITHIN: Duration = Duration::from_secs(5);

/// SIGTERM, SIGHUP or SIGINT came: the desktop is to end.
static ENDS: Caught = Caught::new();

/// SIGCHLD came: the window server or the command may have ended.
static CHILD: Caught = Caught::new();

/// SIGUSR1 came, which has the window server read its settings again.
static RELOAD: Caught = Caught::new();

/// SIGUSR2 came, which has the window server ask to be started again.
static RESTART: Caught = Caught::new();

/// How a process ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum How {
    /// By itself, with this status.
    Status(i32),
    /// By this signal.
    Signal(i32),
}

impl How {
    fn of(status: ExitStatus) -> How {
        match (status.code(), status.signal()) {
            (Some(code), _) => How::Status(code),
            (None, Some(signal)) => How::Signal(signal),
            // Neither: it is not known to have gone well.
            (None, None) => How::Status(1),
        }
    }

    /// The exit status that says it, as the shell gives a command's.
    fn status(self) -> u8 {
        match self {
            How::Status(code) => code as u8,
            How::Signal(signal) => SIGNALLED.saturating_add(signal as u8),
        }
    }
}

/// What `desktop` does about a window server that ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Next {
    /// Ends, with this status.
    End(u8),
    /// Starts another in its place.
    Again,
}

/// What `desktop` does about a window server that ended as `how` says.
fn next(how: How) -> Next {
    match how {
        How::Status(0) => Next::End(0),
        // A signal that asks a program to end, which reached a window
        // server before it caught them, is the person ending the
        // desktop all the same.
        How::Signal(libc::SIGTERM | libc::SIGHUP | libc::SIGINT) => Next::End(0),
        How::Signal(_) | How::Status(PANICKED) => Next::Again,
        How::Status(status) if status == i32::from(AGAIN) => Next::Again,
        // It said why it cannot go on. A status that is no status of a
        // program's is still not a success.
        How::Status(status) => Next::End(u8::try_from(status).unwrap_or(1)),
    }
}

/// When the window server was started, of late.
#[derive(Debug, Default)]
struct Starts(VecDeque<Instant>);

impl Starts {
    /// Whether the window server may be started at `now`: fewer than
    /// [`STARTS_MOST`] starts lie within [`STARTS_WITHIN`] before it.
    fn may(&mut self, now: Instant) -> bool {
        while self.0.front().is_some_and(|&at| now.duration_since(at) >= STARTS_WITHIN) {
            self.0.pop_front();
        }
        self.0.len() < STARTS_MOST
    }

    /// The window server was started at `now`.
    fn started(&mut self, now: Instant) {
        self.0.push_back(now);
    }
}

/// The descriptors a window server is handed: numbers that stay open
/// across its start, which it takes as its own
/// ([`fd::handed_down`]). They are closed here once it has started, so
/// that nothing `desktop` starts afterwards has them.
#[derive(Debug, Default)]
struct Handed(Vec<RawFd>);

impl Handed {
    /// A copy of `number`, one of the table's, that stays open across a
    /// start.
    fn copy(&mut self, number: RawFd) -> io::Result<()> {
        self.0.push(numbered::duplicate_above(number, 3, false)?);
        Ok(())
    }

    /// `end` itself, which the table then holds.
    fn give(&mut self, end: OwnedFd) -> io::Result<()> {
        let number = numbered::keep(end);
        self.0.push(number);
        numbered::set_close_on_exec(number, false)
    }

    /// The numbers as the window server reads them: `5,6,7`.
    fn argument(&self) -> String {
        let numbers: Vec<String> = self.0.iter().map(RawFd::to_string).collect();
        numbers.join(",")
    }
}

impl Drop for Handed {
    fn drop(&mut self) {
        for &number in &self.0 {
            let _ = numbered::close(number);
        }
    }
}

/// A desktop's session, as `desktop` keeps it.
#[derive(Debug)]
struct Keeper {
    /// The program that serves the desktop when it is given `--serve`.
    program: PathBuf,
    /// The descriptors every window server is handed, as numbers of
    /// the table's: the desktop's socket and the runners' socket, and
    /// for a screen session the holder and the link before them.
    kept: Vec<RawFd>,
    /// Whether this keeps a screen session, whose window server says
    /// `up` on its link and is started with `--screen`.
    screen: bool,
    /// Where the sockets lie, for the command's environment; a screen
    /// session starts no command.
    place: Option<Place>,
    /// The command to start once the desktop is up, until it is
    /// started.
    wanted: Option<Vec<OsString>>,
    /// The command, while it runs.
    command: Option<Child>,
    /// The window server, while one runs.
    server: Option<Child>,
    /// The pipe the window server says on that the desktop is up and
    /// that it shows, until that end of it is closed.
    up: Option<File>,
    starts: Starts,
    /// Whether the desktop came up, and what follows if it did not.
    came_up: CameUp,
    /// The status the desktop ends with once the window server has
    /// ended, when it is ending.
    ending: Option<u8>,
    /// When a window server that was asked to end is ended with
    /// SIGKILL.
    kill_at: Option<Instant>,
}

impl Keeper {
    /// The session of a desktop whose sockets are `sockets`, which
    /// starts `command` once it is up, if that names a program, and
    /// whose window server is `program`. `came_up` is what is known of
    /// its start.
    fn new(sockets: Sockets, command: Vec<OsString>, program: PathBuf, came_up: CameUp) -> Keeper {
        let Sockets { listener, runners, place } = sockets;
        let kept = vec![numbered::keep(listener.into()), numbered::keep(runners.into())];
        let wanted = Some(command).filter(|command| !command.is_empty());
        Keeper::holding(kept, false, Some(place), wanted, program, came_up)
    }

    /// The session of a screen session whose descriptors are `held`:
    /// the holder, the link, the desktop's socket and the runners'
    /// socket, in that order.
    fn for_screen(held: [OwnedFd; 4], program: PathBuf) -> Keeper {
        let kept = held.into_iter().map(numbered::keep).collect();
        Keeper::holding(kept, true, None, None, program, CameUp::new(None, false))
    }

    /// A session that hands `kept` to each window server.
    fn holding(
        kept: Vec<RawFd>,
        screen: bool,
        place: Option<Place>,
        wanted: Option<Vec<OsString>>,
        program: PathBuf,
        came_up: CameUp,
    ) -> Keeper {
        Keeper {
            program,
            kept,
            screen,
            place,
            wanted,
            command: None,
            server: None,
            up: None,
            starts: Starts::default(),
            came_up,
            ending: None,
            kill_at: None,
        }
    }

    /// Starts a window server at `now`, with the sockets and the pipe
    /// it says on that the desktop is up; `again` if it is not the
    /// first.
    fn start_server(&mut self, again: bool, now: Instant) -> Result<(), String> {
        let failed = |err: io::Error| format!("the window server could not be started: {err}");
        let mut handed = Handed::default();
        self.kept.iter().try_for_each(|&kept| handed.copy(kept)).map_err(failed)?;
        // A screen session's server says its words on the link.
        let up = if self.screen {
            None
        } else {
            let (up, says_up) = fd::pipe().map_err(failed)?;
            handed.give(says_up).map_err(failed)?;
            Some(up)
        };
        let mut server = Command::new(&self.program);
        server.arg("--serve");
        if self.screen {
            server.arg("--screen");
        }
        server.arg(handed.argument());
        if again {
            server.arg("--again");
        }
        let started = server.spawn();
        // Its own copies are the only ones from here on: the pipe ends
        // when the window server does.
        drop(handed);
        self.server = Some(started.map_err(|err| format!("{}: {err}", self.program.display()))?);
        self.up = up.map(File::from);
        self.starts.started(now);
        Ok(())
    }

    /// The pipe the window server says its words on, to wait on, until
    /// it has closed its end or ended.
    fn waited_on(&self) -> Option<BorrowedFd<'_>> {
        self.up.as_ref().map(AsFd::as_fd)
    }

    /// The pipe spoke. The window server writes each word at once, so a
    /// read gives whole words.
    fn server_spoke(&mut self) -> Result<(), String> {
        let Some(up) = self.up.as_mut() else { return Ok(()) };
        let mut said = [0u8; 16];
        let length = match up.read(&mut said) {
            Err(err) if err.kind() == io::ErrorKind::Interrupted => return Ok(()),
            length => length.unwrap_or(0),
        };
        if length == 0 {
            // It closed its end: it has no more to say.
            self.up = None;
            return Ok(());
        }
        for word in said[..length].split_inclusive(|&byte| byte == b'\n') {
            if word == SHOWN {
                self.came_up.shown();
            } else if word == UP {
                self.is_up()?;
            }
        }
        Ok(())
    }

    /// The desktop is up: the command is started in it, if there is one
    /// that was not started yet and the desktop is not ending.
    fn is_up(&mut self) -> Result<(), String> {
        if self.ending.is_some() {
            return Ok(());
        }
        let Some(command) = self.wanted.take() else { return Ok(()) };
        let Some((program, arguments)) = command.split_first() else { return Ok(()) };
        let mut command = Command::new(program);
        command.args(arguments);
        if let Some(place) = &self.place {
            command.env("XDG_RUNTIME_DIR", &place.folder).env("WAYLAND_DISPLAY", &place.name);
        }
        let started = command.spawn();
        self.command =
            Some(started.map_err(|err| format!("{}: {err}", program.to_string_lossy()))?);
        Ok(())
    }

    /// Sends the window server `signal`, if one runs.
    fn tell_server(&self, signal: libc::c_int) {
        if let Some(server) = &self.server {
            // One that ended since is not there to be told.
            let _ = process::kill(server.id() as Pid, signal);
        }
    }

    /// The desktop is to end with `status`, unless it is ending
    /// already: the window server is asked to end at `now`.
    fn end_with(&mut self, status: u8, now: Instant) {
        if self.ending.is_none() {
            self.ending = Some(status);
            self.kill_at = Some(now + ENDS_WITHIN);
            self.tell_server(libc::SIGTERM);
        }
    }

    /// When [`Keeper::tick`] has something to do, if it has.
    fn due(&self) -> Option<Instant> {
        self.kill_at.filter(|_| self.server.is_some())
    }

    /// Ends a window server that was asked to end and has not by `now`.
    fn tick(&mut self, now: Instant) {
        if self.due().is_some_and(|at| at <= now) {
            self.kill_at = None;
            log::say("the window server did not end when asked, and is ended");
            self.tell_server(libc::SIGKILL);
        }
    }

    /// Looks at `now` whether the command or the window server ended,
    /// and does what follows. Returns the status the desktop ends with,
    /// once it is over.
    fn children(&mut self, now: Instant) -> Result<Option<u8>, String> {
        if let Some(status) = ended(&mut self.command) {
            self.end_with(How::of(status).status(), now);
        }
        let Some(status) = ended(&mut self.server) else { return Ok(None) };
        self.up = None;
        self.give_back_the_front();
        if let Some(status) = self.ending {
            return Ok(Some(status));
        }
        let how = How::of(status);
        match next(how) {
            Next::End(status) => Ok(Some(status)),
            Next::Again if self.starts.may(now) => {
                match how {
                    How::Signal(signal) => log::say(&format!(
                        "signal {signal} ended the window server; it is started again"
                    )),
                    How::Status(PANICKED) => {
                        log::say("the window server went wrong; it is started again");
                    }
                    How::Status(_) => {}
                }
                self.start_server(true, now).map(|()| None)
            }
            Next::Again => {
                log::say(&format!(
                    "the window server was started {STARTS_MOST} times within {} seconds and \
                     ended again: the desktop ends",
                    STARTS_WITHIN.as_secs()
                ));
                if let Some(said) = self.came_up.gave_up() {
                    log::say(&said);
                }
                Ok(Some(1))
            }
        }
    }

    /// A screen session's window server ended: the front it held goes
    /// back to sessiond, the holder's lender, which shows that the desktop
    /// starts again (ADR 1120). The keeper holds the holder for the next
    /// window server, so the kernel does not see it end. Nothing when the
    /// holder was not in front, which the kernel refuses.
    fn give_back_the_front(&self) {
        let Some(&holder) = self.kept.first().filter(|_| self.screen) else { return };
        if let Ok(lent) = numbered::lend(holder) {
            let _ = sysapi::kernel::control(&lent, RETURN, 0, &mut []);
        }
    }

    /// The desktop is over: the command, if it still runs, is asked to
    /// end, and a window server that still runs is ended.
    fn over(&mut self) {
        if let Some(command) = self.command.take() {
            // A command that ended since is not there to be asked.
            let _ = process::kill(command.id() as Pid, libc::SIGTERM);
        }
        if let Some(mut server) = self.server.take() {
            let _ = server.kill();
            let _ = server.wait();
        }
    }
}

/// The status `child` ended with, if it ran and has ended: it is then
/// no child any more.
fn ended(child: &mut Option<Child>) -> Option<ExitStatus> {
    let status = child.as_mut()?.try_wait().ok()??;
    *child = None;
    Some(status)
}

/// Has the signals `desktop` acts on wake the wait. Returns the read
/// end of the pipe they wake it through.
fn catch_signals() -> io::Result<File> {
    let (woken, wakes) = fd::pipe()?;
    fd::set_nonblocking(&woken, true)?;
    fd::set_nonblocking(&wakes, true)?;
    for caught in [&ENDS, &RELOAD, &RESTART] {
        caught.wake_through(wakes.try_clone()?)?;
    }
    CHILD.wake_through(wakes)?;
    for ends in [libc::SIGTERM, libc::SIGHUP, libc::SIGINT] {
        signal::catch(ends, &ENDS, libc::SA_RESTART)?;
    }
    signal::catch(libc::SIGUSR1, &RELOAD, libc::SA_RESTART)?;
    signal::catch(libc::SIGUSR2, &RESTART, libc::SA_RESTART)?;
    signal::catch(libc::SIGCHLD, &CHILD, libc::SA_RESTART | libc::SA_NOCLDSTOP)?;
    Ok(File::from(woken))
}

/// Keeps `keeper`'s desktop until it is over. Returns the status it
/// ends with.
fn keep(keeper: &mut Keeper, mut woken: &File) -> Result<u8, String> {
    keeper.start_server(false, Instant::now())?;
    loop {
        let now = Instant::now();
        keeper.tick(now);
        if let Some(status) = keeper.children(now)? {
            return Ok(status);
        }
        let until = keeper.due().map(|at| at.saturating_duration_since(now));
        let (signal, spoke) = {
            let heard = libc::POLLIN;
            let mut fds =
                [PollFd::new(woken.as_fd(), heard), PollFd::optional(keeper.waited_on(), heard)];
            match poll(&mut fds, until) {
                // A signal's byte is in the pipe, which the next wait
                // finds.
                Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                polled => polled.map_err(|err| format!("poll: {err}"))?,
            };
            (fds[0].revents() != 0, fds[1].revents() != 0)
        };
        if signal {
            // The bytes only woke the wait: the flags say which came.
            let _ = woken.read(&mut [0u8; 64]);
        }
        if ENDS.take() {
            keeper.end_with(0, Instant::now());
        }
        if RELOAD.take() {
            keeper.tell_server(libc::SIGUSR1);
        }
        if RESTART.take() {
            keeper.tell_server(libc::SIGUSR2);
        }
        // Whether a child ended is looked at on every turn.
        CHILD.take();
        if spoke {
            keeper.server_spoke()?;
        }
    }
}

/// The program that serves the desktop: the installed windowd.
#[cfg(not(feature = "test-input"))]
fn server() -> Result<PathBuf, String> {
    Ok(SERVER.into())
}

/// The program that serves the desktop: this one, as it was started, so
/// that a test image's windowd, which runs from wherever the test
/// carries it, starts itself and not the installed one (ADR 1039).
#[cfg(feature = "test-input")]
fn server() -> Result<PathBuf, String> {
    std::env::current_exe().map_err(|err| format!("the window server's own path: {err}"))
}

/// Runs a desktop that starts `command` in it, if that names a program,
/// to its end; `at_sign_in` if the person's sign-in starts it, and not
/// the person by hand. Returns the exit status: the command's if the
/// desktop ended because it did.
///
/// # Errors
///
/// Why the desktop could not start or cannot go on, for the person to
/// read.
pub fn run(command: Vec<OsString>, at_sign_in: bool) -> Result<ExitCode, String> {
    let named = std::env::var_os("XDG_RUNTIME_DIR").map(Into::into);
    let sockets = Sockets::start(named, process::euid())
        .map_err(|err| format!("the socket for the programs: {err}"))?;
    let woken = catch_signals().map_err(|err| format!("the signals could not be caught: {err}"))?;
    let came_up = CameUp::new(crate::came_up::note(), at_sign_in);
    let mut keeper = Keeper::new(sockets, command, server()?, came_up);
    let kept = keep(&mut keeper, &woken);
    keeper.over();
    kept.map(ExitCode::from)
}

/// The numbers authd hands a screen keeper its descriptors at: the
/// holder of the screens, the link to sessiond, the desktop's socket
/// and the runners' socket.
const SCREEN_HANDED: [RawFd; 4] = [3, 4, 5, 6];

/// Keeps a screen session until it is over, as `windowd --keep-screen`.
/// It makes a POSIX session of its own first, so that nothing the
/// person runs can signal it through a group or a terminal. Returns the
/// exit status: 0 when the window server ended the session, and
/// otherwise a failure, which ends the session (ADR 1120).
///
/// # Errors
///
/// Why the session could not start: a descriptor authd should have
/// handed down is not open, or the signals could not be caught.
pub fn run_screen() -> Result<ExitCode, String> {
    process::new_session().map_err(|err| format!("the keeper has no session of its own: {err}"))?;
    let taken = |number: RawFd| {
        fd::handed_down(number).map_err(|err| format!("descriptor {number} is not open: {err}"))
    };
    let held = [
        taken(SCREEN_HANDED[0])?,
        taken(SCREEN_HANDED[1])?,
        taken(SCREEN_HANDED[2])?,
        taken(SCREEN_HANDED[3])?,
    ];
    let woken = catch_signals().map_err(|err| format!("the signals could not be caught: {err}"))?;
    let mut keeper = Keeper::for_screen(held, SERVER.into());
    let kept = keep(&mut keeper, &woken);
    keeper.over();
    kept.map(ExitCode::from)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::DirBuilderExt;
    use std::os::unix::net::UnixStream;
    use std::path::Path;

    use super::*;

    #[test]
    fn how_the_window_server_ended_says_what_comes_next() {
        // The person ended the desktop, by its keys or by a signal.
        assert_eq!(next(How::Status(0)), Next::End(0));
        for signal in [libc::SIGTERM, libc::SIGHUP, libc::SIGINT] {
            assert_eq!(next(How::Signal(signal)), Next::End(0));
        }
        // It asked to be started again, or went wrong.
        assert_eq!(next(How::Status(75)), Next::Again);
        assert_eq!(next(How::Status(101)), Next::Again);
        for signal in [libc::SIGSEGV, libc::SIGABRT, libc::SIGKILL, libc::SIGBUS] {
            assert_eq!(next(How::Signal(signal)), Next::Again);
        }
        // It said why it cannot go on.
        assert_eq!(next(How::Status(1)), Next::End(1));
        assert_eq!(next(How::Status(2)), Next::End(2));
        assert_eq!(next(How::Status(-1)), Next::End(1));
        assert_eq!(next(How::Status(256)), Next::End(1));
    }

    #[test]
    fn a_command_s_status_is_what_the_shell_would_give() {
        assert_eq!(How::Status(0).status(), 0);
        assert_eq!(How::Status(7).status(), 7);
        assert_eq!(How::Signal(libc::SIGTERM).status(), 143);
        assert_eq!(How::Signal(200).status(), 255);
    }

    #[test]
    fn the_window_server_is_started_three_times_in_a_minute_at_most() {
        let mut starts = Starts::default();
        let start = Instant::now();
        let after = |seconds: u64| start + Duration::from_secs(seconds);
        for seconds in [0, 10, 20] {
            assert!(starts.may(after(seconds)));
            starts.started(after(seconds));
        }
        assert!(!starts.may(after(21)));
        assert!(!starts.may(after(59)));
        // A minute after the first, there is room for one more.
        assert!(starts.may(after(60)));
        starts.started(after(60));
        assert!(!starts.may(after(69)));
        assert!(starts.may(after(70)));
    }

    /// A folder of the test's own, which is gone with it, and a desktop
    /// kept in it whose window server is a shell script.
    struct Kept {
        folder: PathBuf,
        keeper: Keeper,
    }

    /// The note of a desktop that did not come up, in the folder of a
    /// test's.
    const NOTE: &str = "note";

    impl Kept {
        /// A desktop whose window server runs `script`, a shell's, with
        /// `$handed` the numbers it was handed, `$up` the last of them,
        /// `$again` `--again` or nothing, and `$folder` the test's
        /// folder; and whose command is `command`, a shell's too, if it
        /// is not empty.
        fn new(name: &str, script: &str, command: &str) -> Kept {
            Kept::started(name, script, command, false)
        }

        /// The same, of a desktop a sign-in started if `at_sign_in`.
        fn started(name: &str, script: &str, command: &str, at_sign_in: bool) -> Kept {
            let folder =
                std::env::temp_dir().join(format!("desktop-{name}-{}", std::process::id()));
            fs::DirBuilder::new().mode(0o700).create(&folder).unwrap();
            let program = folder.join("server");
            let text = format!(
                "#!/bin/sh\nfolder={}\nhanded=$2\nagain=$3\nup=${{handed##*,}}\n{script}\n",
                folder.display()
            );
            // A shell writes the script, and not this process: while a
            // file of this process's is open for writing, another
            // test's child gets a copy of it as it starts, and a file
            // that is open for writing cannot be run.
            let mut write = Command::new("/bin/sh");
            write.args(["-c", "printf '%s' \"$1\" > \"$2\" && chmod 700 \"$2\"", "sh"]);
            assert!(write.arg(text).arg(&program).status().unwrap().success());
            let sockets = Sockets::start(Some(folder.clone()), process::euid()).unwrap();
            let command = match command {
                "" => vec![],
                command => vec!["/bin/sh".into(), "-c".into(), command.into()],
            };
            let came_up = CameUp::new(Some(folder.join(NOTE)), at_sign_in);
            Kept { keeper: Keeper::new(sockets, command, program, came_up), folder }
        }

        /// A screen session whose window server runs `script`, a
        /// shell's, with `$folder` the test's folder and `$@` the
        /// arguments the server was given. The four descriptors are
        /// sockets.
        fn screen(name: &str, script: &str) -> Kept {
            let folder =
                std::env::temp_dir().join(format!("desktop-{name}-{}", std::process::id()));
            fs::DirBuilder::new().mode(0o700).create(&folder).unwrap();
            let program = folder.join("server");
            let text = format!("#!/bin/sh\nfolder={}\n{script}\n", folder.display());
            let mut write = Command::new("/bin/sh");
            write.args(["-c", "printf '%s' \"$1\" > \"$2\" && chmod 700 \"$2\"", "sh"]);
            assert!(write.arg(text).arg(&program).status().unwrap().success());
            let held = [(); 4].map(|()| OwnedFd::from(UnixStream::pair().unwrap().0));
            Kept { keeper: Keeper::for_screen(held, program), folder }
        }

        /// Keeps the desktop to its end, as [`keep`] does, but for the
        /// signals: the children are looked at every few milliseconds.
        fn run(&mut self) -> u8 {
            let keeper = &mut self.keeper;
            keeper.start_server(false, Instant::now()).unwrap();
            let started = Instant::now();
            loop {
                let now = Instant::now();
                assert!(now.duration_since(started) < Duration::from_secs(60), "{keeper:?}");
                keeper.tick(now);
                if let Some(status) = keeper.children(now).unwrap() {
                    keeper.over();
                    return status;
                }
                let mut fds = [PollFd::optional(keeper.waited_on(), libc::POLLIN)];
                poll(&mut fds, Some(Duration::from_millis(5))).unwrap();
                if fds[0].revents() != 0 {
                    keeper.server_spoke().unwrap();
                }
            }
        }

        /// What the file `name` of the folder holds, once it is there.
        fn read(&self, name: &str) -> String {
            let path = self.folder.join(name);
            let started = Instant::now();
            loop {
                match fs::read_to_string(&path) {
                    Ok(text) if !text.is_empty() => return text,
                    _ if started.elapsed() > Duration::from_secs(20) => {
                        panic!("{} was not written", path.display())
                    }
                    _ => std::thread::sleep(Duration::from_millis(5)),
                }
            }
        }

        fn has(&self, name: &str) -> bool {
            Path::new(&self.folder).join(name).exists()
        }
    }

    impl Drop for Kept {
        fn drop(&mut self) {
            self.keeper.over();
            let _ = fs::remove_dir_all(&self.folder);
        }
    }

    /// The script lines that say the desktop is up, and that it shows,
    /// on the pipe handed down for it. The shell's own redirections
    /// take no number of two digits, so the pipe is written by its
    /// path.
    const UP: &str = "echo up > /proc/self/fd/$up";
    const SHOWN: &str = "echo shown > /proc/self/fd/$up";

    #[test]
    fn the_command_starts_once_the_desktop_is_up_and_its_end_ends_the_desktop_with_its_status() {
        // The window server stays until it is asked to end.
        let script = format!("trap 'exit 0' TERM\n{UP}\nwhile :; do sleep 0.05; done");
        let command =
            "echo \"$XDG_RUNTIME_DIR $WAYLAND_DISPLAY\" > \"$XDG_RUNTIME_DIR/ran\"; exit 7";
        let mut kept = Kept::new("command", &script, command);
        assert_eq!(kept.run(), 7);
        assert_eq!(kept.read("ran"), format!("{} wayland-0\n", kept.folder.display()));
    }

    #[test]
    fn a_screen_session_starts_its_server_with_four_descriptors_and_starts_it_again() {
        // The first asks to be started again, the second is killed, and
        // the third ends the session with status 0.
        let script = "count=$(cat $folder/count 2>/dev/null || echo 0)\n\
             echo $((count + 1)) > $folder/count\n\
             open=yes\n\
             for number in $(echo $3 | tr , ' '); do\n\
             [ -S /proc/self/fd/$number ] || open=no; done\n\
             echo \"$1 $2 $open${4:+ $4}\" >> $folder/starts\n\
             case $count in 0) exit 75;; 1) kill -SEGV $$;; *) exit 0;; esac";
        let mut kept = Kept::screen("screen", script);
        assert_eq!(kept.run(), 0);
        assert_eq!(
            kept.read("starts"),
            "--serve --screen yes\n--serve --screen yes --again\n--serve --screen yes --again\n"
        );
    }

    #[test]
    fn a_screen_session_whose_server_keeps_ending_ends_with_a_failure() {
        let mut kept = Kept::screen("screen-often", "echo start >> $folder/starts\nexit 75");
        assert_eq!(kept.run(), 1);
        assert_eq!(kept.read("starts"), "start\nstart\nstart\n");
    }

    #[test]
    fn a_window_server_that_cannot_start_ends_the_desktop_and_the_command_never_runs() {
        let mut kept = Kept::new("refused", "exit 3", "touch \"$XDG_RUNTIME_DIR/ran\"");
        assert_eq!(kept.run(), 3);
        assert!(!kept.has("ran"));
    }

    #[test]
    fn a_window_server_that_asks_or_is_killed_is_started_again_with_the_same_sockets() {
        // The first asks to be started again, the second is killed, and
        // the third is ended by the person. Each notes what it was
        // told, and that both sockets it was handed are open.
        let script = format!(
            "{UP}\ncount=$(cat $folder/count 2>/dev/null || echo 0)\n\
             echo $((count + 1)) > $folder/count\n\
             first=${{handed%%,*}}; rest=${{handed#*,}}; second=${{rest%%,*}}\n\
             open=no; [ -S /proc/self/fd/$first ] && [ -S /proc/self/fd/$second ] && open=yes\n\
             echo \"$count:$again:$open\" >> $folder/starts\n\
             case $count in 0) exit 75;; 1) kill -SEGV $$;; *) exit 0;; esac"
        );
        let command = "touch \"$XDG_RUNTIME_DIR/ran\"; exec sleep 30";
        let mut kept = Kept::new("again", &script, command);
        assert_eq!(kept.run(), 0);
        assert_eq!(kept.read("starts"), "0::yes\n1:--again:yes\n2:--again:yes\n");
        // The command was started once, by the first.
        assert!(kept.has("ran"));
        // The sockets are the desktop's to the end.
        assert!(kept.has("wayland-0") && kept.has("wayland-0.apps"));
    }

    #[test]
    fn a_window_server_that_keeps_ending_is_started_three_times_and_no_more() {
        let script = "echo start >> $folder/starts\nexit 75";
        let mut kept = Kept::new("often", script, "");
        assert_eq!(kept.run(), 1);
        assert_eq!(kept.read("starts"), "start\nstart\nstart\n");
    }

    #[test]
    fn a_desktop_of_a_sign_in_whose_window_servers_showed_nothing_leaves_the_note() {
        // Each says the desktop is up, and ends before a frame.
        let script = format!("{UP}\nkill -SEGV $$");
        let mut kept = Kept::started("unshown", &script, "", true);
        assert_eq!(kept.run(), 1);
        assert!(kept.has(NOTE));
        // The same desktop, started by hand, leaves none.
        let mut kept = Kept::new("by-hand", &script, "");
        assert_eq!(kept.run(), 1);
        assert!(!kept.has(NOTE));
    }

    #[test]
    fn a_desktop_that_showed_a_frame_came_up_and_takes_the_note_away() {
        // The first window server shows a frame, with both words in
        // the pipe at once; it and the two after it end.
        let script = format!(
            "count=$(cat $folder/count 2>/dev/null || echo 0)\n\
             echo $((count + 1)) > $folder/count\n\
             [ $count = 0 ] && printf 'up\\nshown\\n' > /proc/self/fd/$up\n\
             [ $count = 0 ] && while [ -e $folder/{NOTE} ]; do sleep 0.01; done\n\
             exit 75"
        );
        let mut kept = Kept::started("shown", &script, "", true);
        fs::write(kept.folder.join(NOTE), "an earlier sign-in's").unwrap();
        assert_eq!(kept.run(), 1);
        assert!(!kept.has(NOTE));
        assert_eq!(kept.read("count"), "3\n");
    }

    #[test]
    fn the_command_starts_at_the_first_word_and_the_second_takes_the_note_away() {
        // The window server says its words one after the other, as the
        // real one does.
        let script =
            format!("trap 'exit 0' TERM\n{UP}\nsleep 0.1\n{SHOWN}\nwhile :; do sleep 0.05; done");
        // The command ends once the note is gone.
        let command = "while [ -e \"$XDG_RUNTIME_DIR/note\" ]; do sleep 0.01; done; exit 5";
        let mut kept = Kept::new("words", &script, command);
        fs::write(kept.folder.join(NOTE), "an earlier sign-in's").unwrap();
        assert_eq!(kept.run(), 5);
        assert!(!kept.has(NOTE));
    }

    #[test]
    fn a_window_server_that_does_not_end_when_asked_is_ended() {
        let script = format!("trap '' TERM\n{UP}\nwhile :; do sleep 0.05; done");
        let mut kept = Kept::new("stuck", &script, "exit 4");
        let keeper = &mut kept.keeper;
        let start = Instant::now();
        keeper.start_server(false, start).unwrap();
        while keeper.command.is_none() && keeper.ending.is_none() {
            let mut fds = [PollFd::optional(keeper.waited_on(), libc::POLLIN)];
            poll(&mut fds, Some(Duration::from_secs(20))).unwrap();
            assert_ne!(fds[0].revents(), 0, "the window server did not say the desktop is up");
            keeper.server_spoke().unwrap();
        }
        // The command ends, and the window server is asked to.
        while keeper.ending.is_none() {
            assert_eq!(keeper.children(start).unwrap(), None);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!((keeper.ending, keeper.due()), (Some(4), Some(start + ENDS_WITHIN)));
        keeper.tick(start + ENDS_WITHIN - Duration::from_millis(1));
        assert!(keeper.due().is_some());
        // Five seconds on it is ended, and the desktop ends with the
        // command's status.
        keeper.tick(start + ENDS_WITHIN);
        assert_eq!(keeper.due(), None);
        let ended = loop {
            match keeper.children(start + ENDS_WITHIN).unwrap() {
                Some(status) => break status,
                None => std::thread::sleep(Duration::from_millis(5)),
            }
        };
        assert_eq!(ended, 4);
    }
}
