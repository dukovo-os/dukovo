// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The signals that ask containers(1) to end: Ctrl+C, a closed terminal,
//! and the stop of a task in the web console (ADR 1156).
//!
//! A program that such a signal ends takes nothing back. So a command that
//! makes things on its way, or that leaves a Podman running, holds the
//! signals first ([`hold`]), waits for the Podman at work, which a terminal
//! and the console signal too, and asks between its steps whether to go on
//! ([`check`]). What it made goes as its values do.

use std::io::{self, Read};

use sysapi::signal::{self, Caught};

use crate::util::{Fail, fail};

/// The signals that [`hold`] holds.
const HELD: [libc::c_int; 3] = [libc::SIGHUP, libc::SIGINT, libc::SIGTERM];

/// A signal that asks for the end of the command.
static STOP: Caught = Caught::new();

/// Keeps the signals from ending the program, which then has to ask for
/// them.
///
/// # Errors
///
/// The kernel's refusal, which it has none of for these signals.
pub fn hold() -> Result<(), Fail> {
    for number in HELD {
        signal::catch(number, &STOP, 0)
            .map_err(|error| fail(format!("cannot catch signal {number}: {error} (CTR-114)")))?;
    }
    Ok(())
}

/// Whether a signal that is held asks for the end of the command.
pub fn asked() -> bool {
    STOP.is_set()
}

/// Goes on unless a held signal came.
///
/// # Errors
///
/// CTR-114, once one did.
pub fn check() -> Result<(), Fail> {
    if asked() { Err(fail("stopped by a signal (CTR-114)".into())) } else { Ok(()) }
}

/// A reader that fails once `stop` says so, for a long copy to end at.
pub struct Until<R, S> {
    input: R,
    stop: S,
}

impl<R: Read, S: Fn() -> bool> Until<R, S> {
    /// `input`, read until `stop`.
    pub fn new(input: R, stop: S) -> Until<R, S> {
        Until { input, stop }
    }
}

impl<R: Read, S: Fn() -> bool> Read for Until<R, S> {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        if (self.stop)() {
            return Err(io::Error::other("stopped by a signal"));
        }
        self.input.read(into)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    #[test]
    fn a_copy_ends_when_it_is_asked_to() {
        let reads = Cell::new(0);
        let stop = || reads.replace(reads.get() + 1) == 3;
        let long = io::repeat(0).take(1 << 20);
        let copied = io::copy(&mut Until::new(long, stop), &mut io::sink());
        assert_eq!(copied.unwrap_err().to_string(), "stopped by a signal");
        assert_eq!(reads.get(), 4);
    }
}
