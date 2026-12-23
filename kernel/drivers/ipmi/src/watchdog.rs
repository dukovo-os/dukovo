// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The BMC's watchdog (section 27 of the IPMI 2.0 specification): a timer
//! that resets the machine when it reaches 0. Set Watchdog Timer gives it
//! its use, its action and its timeout, and stops it unless told not to;
//! Reset Watchdog Timer starts the countdown again from the timeout; Get
//! Watchdog Timer says what it is.
//!
//! [`Timer`] keeps what the kernel asked for apart from what the BMC took.
//! A BMC may refuse a command, or not answer; it may restart, as for an
//! update of its firmware, and then knows of no timeout and counts nothing.
//! What was asked goes to it again with each [`Timer::tend`], and what the
//! kernel says of the watchdog is what the BMC took.

use crate::Error;

/// Reset Watchdog Timer, Set Watchdog Timer and Get Watchdog Timer (table
/// G-1), application commands ([`crate::NETFN_APP`]).
const RESET: u8 = 0x22;
const SET: u8 = 0x24;
const GET: u8 = 0x25;

/// The timer's use: the operating system's (SMS/OS, table 27-6).
const USE_OS: u8 = 0x04;
/// Set's bit that keeps a running timer running (table 27-6).
const DONT_STOP: u8 = 0x40;
/// Its actions at expiry: none, or a hard reset (table 27-6).
const NO_ACTION: u8 = 0x00;
const HARD_RESET: u8 = 0x01;
/// The OS use's bit among the expiration flags (tables 27-6, 27-7).
const EXPIRED_OS: u8 = 0x10;
/// The countdown counts tenths of a second, in 16 bits.
const MAX_TENTHS: u32 = 0xffff;
/// Reset's completion code when no Set has come since the BMC started
/// (table 27-4).
const NOT_INITIALIZED: u8 = 0x80;

/// The longest timeout, in seconds.
pub const MAX_SECONDS: u32 = MAX_TENTHS / 10;

/// How long after its timeout a timer that counts has surely ended, in
/// nanoseconds: a command may take 5 s to reach the BMC.
const SURELY_NS: u64 = 10_000_000_000;

/// The bytes of an answer that are kept, the completion code first.
pub type Answer = [u8; 16];

/// What [`Timer::tend`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tended {
    /// Nothing: it is stopped, as asked.
    Nothing,
    /// Its countdown started again.
    Petted,
    /// It runs with the timeout asked for.
    Started,
    /// The BMC had lost it, and runs it again.
    StartedAgain,
    /// It was stopped.
    Stopped,
}

/// The watchdog, as it was asked for and as the BMC has it.
#[derive(Debug, Default)]
pub struct Timer {
    /// The timeout it is to run with, in seconds; `None` for a watchdog that
    /// is to be stopped.
    asked: Option<u32>,
    /// The timeout it runs with, as far as the BMC has said.
    taken: Option<u32>,
    /// Whether the BMC was sent what starts the countdown and has not taken
    /// a stop since: it may count although its answer was lost.
    may_count: bool,
    /// When the BMC last took a command that starts the countdown.
    counted_ns: u64,
}

/// Sends the command `cmd` with `data` through `send`, and returns how long
/// the answer is, or its completion code if that is not success.
fn command<E: From<Error>>(
    send: &mut impl FnMut(u8, &[u8], &mut Answer) -> Result<usize, E>,
    cmd: u8,
    data: &[u8],
    answer: &mut Answer,
) -> Result<Result<usize, u8>, E> {
    match send(cmd, data, answer)? {
        0 => Err(Error::ShortResponse.into()),
        len => Ok(if answer[0] == 0 { Ok(len) } else { Err(answer[0]) }),
    }
}

/// Set Watchdog Timer with the OS's use, `used` being that and its flags,
/// `action` at expiry, `seconds`, no pre-timeout, and the expiration flags
/// in `clear` cleared.
fn set<E: From<Error>>(
    send: &mut impl FnMut(u8, &[u8], &mut Answer) -> Result<usize, E>,
    (used, action): (u8, u8),
    seconds: u32,
    clear: u8,
) -> Result<(), E> {
    let tenths = seconds.saturating_mul(10).min(MAX_TENTHS) as u16;
    let [low, high] = tenths.to_le_bytes();
    let data = [used, action, 0, clear, low, high];
    command(send, SET, &data, &mut Answer::default())?.map_err(Error::Completion)?;
    Ok(())
}

/// Asks for the BMC's watchdog through `send`, and has it stopped, with
/// nothing to do at expiry. `None` if the BMC has none; else whether it
/// expired at the end of the boot before, which is cleared once read.
///
/// # Errors
///
/// Why the watchdog could not be stopped.
pub fn find<E: From<Error>>(
    mut send: impl FnMut(u8, &[u8], &mut Answer) -> Result<usize, E>,
) -> Option<Result<bool, E>> {
    // Completion code, use, actions, pre-timeout, expiration flags,
    // timeout and countdown (table 27-7).
    let mut answer = Answer::default();
    let len = command(&mut send, GET, &[], &mut answer).ok()?.ok()?;
    if len < 5 {
        return None;
    }
    let expired = answer[4] & EXPIRED_OS != 0;
    Some(set(&mut send, (USE_OS, NO_ACTION), 60, EXPIRED_OS).map(|()| expired))
}

impl Timer {
    /// A watchdog that [`find`] stopped.
    pub const fn new() -> Timer {
        Timer { asked: None, taken: None, may_count: false, counted_ns: 0 }
    }

    /// Asks for it to run with a timeout of `seconds`, or to stop with
    /// `None`. Returns the timeout, no longer than the BMC takes. The BMC is
    /// told by [`Timer::tend`].
    pub fn ask(&mut self, seconds: Option<u32>) -> Option<u32> {
        self.asked = seconds.map(|seconds| seconds.clamp(1, MAX_SECONDS));
        self.asked
    }

    /// The timeout the BMC runs it with, in seconds; `None` while it is
    /// stopped.
    pub fn runs(&self) -> Option<u32> {
        self.taken
    }

    /// Whether it may reset the machine: it runs, or the BMC did not say
    /// that it does not.
    pub fn may_count(&self) -> bool {
        self.may_count
    }

    /// Has the BMC do what was asked for, through `send`: stop the timer, or
    /// start its countdown again, with the timeout asked for if it has
    /// another or none. `now_ns` is the time on a clock that runs while the
    /// machine does.
    ///
    /// # Errors
    ///
    /// Why the BMC did not take a command. What it took before stays, and
    /// the rest goes to it with the next call.
    pub fn tend<E: From<Error>>(
        &mut self,
        now_ns: u64,
        mut send: impl FnMut(u8, &[u8], &mut Answer) -> Result<usize, E>,
    ) -> Result<Tended, E> {
        // A timer that still counted would have reset the machine.
        let ends_ns = |seconds: u32| u64::from(seconds) * 1_000_000_000 + SURELY_NS;
        let since_ns = now_ns.saturating_sub(self.counted_ns);
        self.taken = self.taken.filter(|&seconds| since_ns < ends_ns(seconds));

        let Some(seconds) = self.asked else {
            if !self.may_count {
                return Ok(Tended::Nothing);
            }
            set(&mut send, (USE_OS, NO_ACTION), 60, 0)?;
            (self.taken, self.may_count) = (None, false);
            return Ok(Tended::Stopped);
        };
        let answer = &mut Answer::default();
        let mut tended = Tended::Started;
        if self.taken == Some(seconds) {
            match command(&mut send, RESET, &[], answer)? {
                Ok(_) => {
                    self.counted_ns = now_ns;
                    return Ok(Tended::Petted);
                }
                Err(NOT_INITIALIZED) => {
                    self.taken = None;
                    tended = Tended::StartedAgain;
                }
                Err(code) => return Err(Error::Completion(code).into()),
            }
        }
        if self.taken.is_some() {
            // It counts on, from the new timeout.
            set(&mut send, (USE_OS | DONT_STOP, HARD_RESET), seconds, 0)?;
            self.taken = Some(seconds);
            self.counted_ns = now_ns;
        } else {
            set(&mut send, (USE_OS, HARD_RESET), seconds, 0)?;
        }
        self.may_count = true;
        command(&mut send, RESET, &[], answer)?.map_err(Error::Completion)?;
        self.taken = Some(seconds);
        self.counted_ns = now_ns;
        Ok(tended)
    }
}

#[cfg(test)]
mod tests;
