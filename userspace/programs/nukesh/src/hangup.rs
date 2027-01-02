// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A hang-up at the prompt (ADR 0267). When the terminal goes away while
//! the line editor waits, its terminal library reads nothing forever and
//! never returns, so the shell would spin rather than reach the place
//! where it handles SIGHUP. So before each prompt the shell readies what
//! a hang-up must do, as a farewell (`sysapi::signal::Farewell`) that the
//! SIGHUP handler carries out with only async-signal-safe calls: SIGHUP
//! (and SIGCONT to the stopped) to each job not marked by `disown -h`, the
//! end of the shell's own git runs, which no hang-up reaches, the history
//! entries not yet saved appended to `HISTFILE`, and the exit, with status
//! 129. The EXIT trap does not run then; elsewhere SIGHUP is handled as
//! before.
//!
//! A terminal can go and send no SIGHUP, as one does that does not control
//! the shell's session, and a shell can ignore the signal. So it is the
//! shell that waits for a key ([`wait_for_key`]), with poll(2), which tells
//! of a hang-up, and the library reads only what is there. A wait that finds
//! the terminal gone ends the read of the line, and [`end_if_gone`] the
//! shell.

use std::io;
use std::os::fd::AsFd;
use std::path::PathBuf;
use std::time::Duration;

use reedline::{EditCommand, LineInWait, LineSource};
use sysapi::poll::{self, PollFd};
use sysapi::signal::{self, Farewell};

use crate::shell::Shell;
use crate::text;

/// How long the terminal library waits before the shell looks around once
/// more, where nothing else is to wake it.
const LONG: Duration = Duration::from_secs(3600);

/// Before the prompt: readies the hang-up, which a SIGHUP the shell
/// catches carries out until [`leave_prompt`].
pub fn enter_prompt(shell: &Shell) {
    let mut signals = Vec::new();
    for job in shell.jobs.list.iter().filter(|j| !j.nohup && !j.done()) {
        for target in job.targets() {
            signals.push((target, libc::SIGHUP));
            if job.stopped() {
                signals.push((target, libc::SIGCONT));
            }
        }
    }
    signals.extend(crate::git::behind().into_iter().map(|group| (group, libc::SIGKILL)));
    // A name with a NUL byte names no file.
    let append = (shell.interactive && !shell.private)
        .then(|| shell.history_file())
        .flatten()
        .filter(|path| !path.contains('\0'))
        .and_then(|path| {
            let new = shell.history.unsaved();
            if new.is_empty() {
                return None;
            }
            let data = text::encode(&crate::history::format_entries(new));
            Some((PathBuf::from(text::to_os(&path)), data))
        });
    let farewell = Farewell { signals, append, status: 128 + libc::SIGHUP };
    // SIGHUP is a signal, and the path has no NUL byte: it is armed.
    let _ = signal::arm_farewell(libc::SIGHUP, farewell);
}

/// After the prompt.
pub fn leave_prompt() {
    signal::disarm_farewell();
}

/// Before [`leave_prompt`], once the line editor failed: ends the shell as
/// SIGHUP does, if its terminal is gone. Where the shell ignores SIGHUP, this
/// returns, and its input is at its end.
pub fn end_if_gone() {
    if is_gone() {
        let _ = signal::raise(libc::SIGHUP);
    }
}

/// What descriptor 0, where the keys come from, has of `events` now, and
/// whether it hung up.
fn keyboard(events: i16) -> i16 {
    let keyboard = io::stdin();
    let mut looked_at = [PollFd::new(keyboard.as_fd(), events)];
    poll::poll(&mut looked_at, Some(Duration::ZERO)).map_or(0, |_| looked_at[0].revents())
}

/// Whether the terminal that the keys come from is gone.
fn is_gone() -> bool {
    keyboard(0) & libc::POLLHUP != 0
}

/// An error once the terminal that the keys come from is gone, which comes
/// before each time the terminal library is asked for a key.
///
/// # Errors
///
/// EIO, as a write to such a terminal has.
pub fn still_there() -> io::Result<()> {
    if is_gone() { Err(io::Error::from_raw_os_error(libc::EIO)) } else { Ok(()) }
}

/// Waits until a key or a signal comes or `timeout` passes; without one, for
/// as long as it takes. A key that the terminal library has read already ends
/// it at once.
///
/// # Errors
///
/// When the terminal is gone, or cannot be waited for.
pub fn wait_for_key(timeout: Option<Duration>) -> io::Result<()> {
    // The library learns of a change of the window's size from the signal,
    // which must not come between its look and the wait.
    signal::block(&[libc::SIGWINCH])?;
    let waited = wait(timeout);
    signal::unblock(&[libc::SIGWINCH])?;
    waited?;
    // What is there still after the library's look is at another terminal
    // than the one that the library began at, where it alone can wait.
    let there = keyboard(libc::POLLIN) & libc::POLLIN != 0;
    if there && !crossterm::event::poll(Duration::ZERO)? && keyboard(libc::POLLIN) != 0 {
        still_there()?;
        crossterm::event::poll(timeout.unwrap_or(LONG))?;
    }
    Ok(())
}

/// The wait of [`wait_for_key`] at descriptor 0, with SIGWINCH blocked.
fn wait(timeout: Option<Duration>) -> io::Result<()> {
    still_there()?;
    if crossterm::event::poll(Duration::ZERO)? {
        return Ok(());
    }
    let keyboard = io::stdin();
    let mut waited = [PollFd::new(keyboard.as_fd(), libc::POLLIN)];
    match poll::poll_letting_in(&mut waited, timeout, libc::SIGWINCH) {
        Ok(_) => still_there(),
        Err(error) if error.kind() == io::ErrorKind::Interrupted => Ok(()),
        Err(error) => Err(error),
    }
}

/// Waits for the next key or other event of the terminal.
///
/// # Errors
///
/// As [`wait_for_key`].
pub fn next_event() -> io::Result<crossterm::event::Event> {
    loop {
        wait_for_key(None)?;
        if crossterm::event::poll(Duration::ZERO)? {
            return crossterm::event::read();
        }
    }
}

/// The wait for a key of a line editor that gets its lines from the keyboard
/// alone.
pub struct Keyboard;

impl LineSource for Keyboard {
    fn wait(
        &mut self,
        _: &LineInWait<'_>,
        timeout: Option<Duration>,
    ) -> io::Result<Vec<EditCommand>> {
        wait_for_key(timeout)?;
        Ok(Vec::new())
    }
}
