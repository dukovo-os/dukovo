// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The terminal of a box: a pseudo-terminal of its own, which the box's
//! runner relays to the person's.
//!
//! The box's program leads a session on it (ADR 1158). So no program in the
//! box is in the person's session, whose processes it could signal (ADR
//! 0526), and none has a descriptor of the person's terminal, whose keys it
//! could read and whose settings it could change. A box that was given files
//! or pipes for its input and outputs has them, and this terminal beside
//! them.
//!
//! While the box runs the person's terminal is raw, and each key goes to the
//! box's, which makes Ctrl+C a signal to what is in front there. What the
//! box writes comes back through [`Written`]. The size follows the person's
//! window. When the box's program stops, as Ctrl+Z has it do ([`START`]),
//! the runner stops as well, so that the shell that ran it has its terminal
//! back, and both go on together.
//!
//! When keys do nothing in a box, `ps` outside shows whether the runner
//! waits (`poll`) or is stopped; when it ended oddly, `stty sane` sets the
//! terminal right.

use std::io::{self, ErrorKind, IsTerminal};
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::process::ExitStatusExt;
use std::time::Duration;

use sysapi::Pid;
use sysapi::poll::{PollFd, poll};
use sysapi::process;
use sysapi::signal::{self, Caught};
use sysapi::terminal::{self, WindowSize};

use super::written::Written;
use crate::elevate::{self, Pty, Raw};

/// What the shell that starts a box's program runs, with the program and its
/// arguments as its own. The program has a process group of its own, whose
/// parent is this shell, since a terminal's Ctrl+Z stops no group whose
/// parent is in another session. Once the program is stopped the shell stops
/// too, which the runner sees, and it has the program go on when it does. Its
/// own words of that would come beside those of the person's shell. Without
/// a terminal for its errors a shell gives its jobs none (`set -m`).
pub(super) const START: &str = "[ -t 2 ] || exec \"$@\"
set -m
exec 9>&2 2>/devices/null
\"$@\" 2>&9 9>&-
code=$?
while [ -n \"$(jobs -s)\" ]; do kill -STOP $$; fg >&2; code=$?; done
exit $code
";

/// The most of what the person typed that waits for the box to read it. What
/// is typed after that stays with their terminal until then.
const OWED_MOST: usize = 64 * 1024;

/// How often what a terminal holds is read at the end: more than it holds.
/// Without an end to it a program that the box left running could hold up
/// the person's shell with its writing.
const LAST_READS: usize = 64;

/// The signals of the runner's, as they come: each writes its number to the
/// pipe that the relay waits on.
static SIGNALLED: Caught = Caught::new();

/// The signals that end the box.
const ENDING: [libc::c_int; 2] = [libc::SIGTERM, libc::SIGHUP];
/// Those that go to what is in front in the box. They come from the person's
/// keys only when the runner's input is no terminal.
const PASSED_ON: [libc::c_int; 3] = [libc::SIGINT, libc::SIGQUIT, libc::SIGTSTP];

/// A box's terminal, and what of the person's it is relayed to.
pub(super) struct Terminal<'a> {
    /// The side that the runner reads and writes.
    leader: OwnedFd,
    /// The side of the box's programs. The runner keeps it open, so that it
    /// does not hang up when each program of the box has closed its own.
    program: OwnedFd,
    /// Whether each of the runner's descriptors 0 to 2 is a terminal, for
    /// which the box's program gets this one.
    is_terminal: [bool; 3],
    /// Where the person types, if the runner's input is a terminal.
    typed: Option<BorrowedFd<'a>>,
    /// Where they see what is written, if one of the three is a terminal.
    shown: Option<BorrowedFd<'a>>,
    /// Where the numbers of the runner's signals come, and where they are
    /// written until the relay begins.
    signals: OwnedFd,
    wake: Option<OwnedFd>,
}

impl<'a> Terminal<'a> {
    /// Makes the terminal for a runner whose descriptors 0 to 2 are
    /// `standard`, with the settings and the size of the person's. All that
    /// the relay needs is opened here, before the runner keeps spare slots,
    /// one of which a descriptor could land in.
    ///
    /// # Errors
    ///
    /// When there is no pseudo-terminal left.
    pub(super) fn open(standard: [BorrowedFd<'a>; 3]) -> io::Result<Terminal<'a>> {
        let is_terminal = standard.map(|fd| fd.is_terminal());
        let [input, output, errors] = standard;
        let shown = [output, errors, input].into_iter().find(IsTerminal::is_terminal);
        let (leader, program) = match shown {
            Some(like) => {
                let Pty { master, slave } = Pty::open(like)?;
                (master, slave)
            }
            None => {
                let pty = terminal::open_pty(None)?;
                (pty.master, Some(pty.terminal))
            }
        };
        let program = program.ok_or(ErrorKind::NotFound)?;
        sysapi::fd::set_nonblocking(&leader, true)?;
        let typed = is_terminal[0].then_some(input);
        let (signals, wake) = sysapi::fd::pipe()?;
        Ok(Terminal { leader, program, is_terminal, typed, shown, signals, wake: Some(wake) })
    }

    /// The side of the box's programs.
    pub(super) fn program(&self) -> &OwnedFd {
        &self.program
    }

    /// Whether the box's program has this terminal at descriptor `fd`, 0 to
    /// 2, in the place of the runner's own.
    pub(super) fn is_at(&self, fd: usize) -> bool {
        self.is_terminal[fd]
    }

    /// Relays until the box's `program` has ended: its exit status as a shell
    /// gives it, or that of the signal which ended the box.
    ///
    /// # Errors
    ///
    /// When the runner cannot hear its signals or wait.
    pub(super) fn relay(mut self, program: Pid) -> io::Result<i32> {
        hear(self.wake.take())?;
        let mut relay = Relay::new(&self, program);
        let mut raw = Raw::new();
        relay.keys(&mut raw);
        loop {
            match relay.turn()? {
                Turn::Runs => {}
                Turn::Stopped => {
                    raw.off();
                    // A stop of this process cannot fail.
                    let _ = signal::raise(libc::SIGSTOP);
                    relay.keys(&mut raw);
                    relay.copy_size();
                    // The program may have been ended meanwhile, which the
                    // next turn sees.
                    let _ = process::kill(program, libc::SIGCONT);
                }
                Turn::Ended(code) => return Ok(code),
            }
        }
    }
}

/// What one turn of the relay found of the box's program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Turn {
    Runs,
    Stopped,
    /// It ended, or the box is to end, with this status.
    Ended(i32),
}

/// The relay of a run.
struct Relay<'a> {
    terminal: &'a Terminal<'a>,
    program: Pid,
    /// Where the person types, until that has an end.
    typed: Option<BorrowedFd<'a>>,
    /// What they typed that the box's terminal has not taken yet.
    owed: Vec<u8>,
    written: Written,
}

impl<'a> Relay<'a> {
    fn new(terminal: &'a Terminal<'a>, program: Pid) -> Relay<'a> {
        let written = Written::default();
        Relay { terminal, program, typed: terminal.typed, owed: Vec::new(), written }
    }

    /// Has each key of the person's come as it is typed.
    fn keys(&self, raw: &mut Raw) {
        if self.typed.is_some() {
            raw.on();
        }
    }

    /// Looks at the program, waits until there is something to do, and does
    /// it.
    fn turn(&mut self) -> io::Result<Turn> {
        match process::wait_with(self.program, libc::WUNTRACED | libc::WNOHANG) {
            Ok(Some((_, status))) => {
                self.show_last();
                if status.stopped_signal().is_some() {
                    return Ok(Turn::Stopped);
                }
                let by_signal = || status.signal().map(|signal| 128 + signal);
                return Ok(Turn::Ended(status.code().or_else(by_signal).unwrap_or(1)));
            }
            Err(err) if err.kind() != ErrorKind::Interrupted => return Err(err),
            _ => {}
        }
        let leader = &self.terminal.leader;
        let writes = if self.owed.is_empty() { 0 } else { libc::POLLOUT };
        let typed = self.typed.filter(|_| self.owed.len() < OWED_MOST);
        let mut fds = [
            PollFd::new(self.terminal.signals.as_fd(), libc::POLLIN),
            PollFd::new(leader.as_fd(), libc::POLLIN | writes),
            PollFd::optional(typed, libc::POLLIN),
        ];
        match poll(&mut fds, None) {
            Err(err) if err.kind() == ErrorKind::Interrupted => return Ok(Turn::Runs),
            Err(err) => return Err(err),
            Ok(_) => {}
        }
        let [signals, terminal, typing] = fds.map(|fd| fd.revents());
        if signals != 0
            && let Some(signal) = self.signalled()
        {
            return Ok(Turn::Ended(128 + signal));
        }
        if typing != 0 {
            self.take_typed();
        }
        self.send_owed();
        if terminal & !libc::POLLOUT != 0 {
            self.show();
        }
        Ok(Turn::Runs)
    }

    /// Acts on the signals that came: the one that ends the box, if one does.
    fn signalled(&self) -> Option<libc::c_int> {
        let mut came = [0u8; 16];
        let count = elevate::read_some(&self.terminal.signals, &mut came);
        for signal in came[..count].iter().copied().map(libc::c_int::from) {
            if ENDING.contains(&signal) {
                return Some(signal);
            }
            if signal == libc::SIGWINCH {
                self.copy_size();
            }
            if PASSED_ON.contains(&signal)
                && let Ok(group) = terminal::foreground_group(&self.terminal.leader)
                && group > 0
            {
                // It has ended if this fails, which the next turn sees.
                let _ = process::kill(-group, signal);
            }
        }
        None
    }

    /// Gives the box's terminal the size of the person's.
    fn copy_size(&self) {
        let size: Option<WindowSize> =
            self.terminal.shown.and_then(|shown| terminal::window_size(shown).ok());
        if let Some(size) = size {
            // Programs in the box draw for the size they had.
            let _ = terminal::set_window_size(&self.terminal.leader, size);
        }
    }

    fn take_typed(&mut self) {
        let mut keys = [0u8; 4096];
        let count = self.typed.map_or(0, |typed| elevate::read_some(typed, &mut keys));
        if count == 0 {
            // The person's terminal is gone. Its hang-up ends the box.
            self.typed = None;
        }
        self.owed.extend_from_slice(&keys[..count]);
    }

    /// Gives the box's terminal as much of what was typed as it takes now, so
    /// that a box which reads nothing holds up nothing else.
    fn send_owed(&mut self) {
        while !self.owed.is_empty() {
            match sysapi::fd::write(&self.terminal.leader, &self.owed) {
                Ok(count) if count > 0 => drop(self.owed.drain(..count)),
                Err(err) if err.kind() == ErrorKind::Interrupted => {}
                Err(err) if err.kind() != ErrorKind::WouldBlock => self.owed.clear(),
                _ => return,
            }
        }
    }

    /// Shows the person what the box wrote.
    fn show(&mut self) {
        let mut wrote = [0u8; 4096];
        let count = elevate::read_some(&self.terminal.leader, &mut wrote);
        let passed = self.written.pass(&wrote[..count]);
        // A box whose person sees none of its terminal writes there for
        // nobody.
        if let Some(shown) = self.terminal.shown {
            elevate::write_all(shown, &passed);
        }
    }

    /// Shows what the box's terminal still holds.
    fn show_last(&mut self) {
        for _ in 0..LAST_READS {
            let mut fds = [PollFd::new(self.terminal.leader.as_fd(), libc::POLLIN)];
            if !matches!(poll(&mut fds, Some(Duration::ZERO)), Ok(1..)) {
                return;
            }
            self.show();
        }
    }
}

/// Has the runner hear its signals, each of which writes its number to
/// `wake`.
fn hear(wake: Option<OwnedFd>) -> io::Result<()> {
    if let Some(wake) = wake {
        // The handler does not wait for room: a full pipe wakes the relay
        // already, and loses only a repeat of a signal.
        sysapi::fd::set_nonblocking(&wake, true)?;
        SIGNALLED.wake_through(wake)?;
    }
    let others = [libc::SIGWINCH, libc::SIGCHLD];
    for number in ENDING.into_iter().chain(PASSED_ON).chain(others) {
        signal::catch(number, &SIGNALLED, libc::SA_RESTART)?;
    }
    // A terminal that is gone must not end the runner before the box.
    signal::ignore(libc::SIGPIPE)
}

#[cfg(test)]
mod tests;
