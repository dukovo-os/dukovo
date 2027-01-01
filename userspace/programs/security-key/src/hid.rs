// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! CTAPHID (CTAP 2.1, 11.2): how a message travels to a key and back in
//! reports of 64 bytes, over whatever [`Reports`] carries them, which is a
//! key's file ([`crate::device`]) or a test's script.
//!
//! A key is a stranger's program. Reports of other channels are passed over,
//! a message's length is held to what the framing can carry and its reports
//! to their order, and every wait has an end.

use std::io;
use std::time::{Duration, Instant};

use crate::{Error, random};

/// The bytes of one report, either way.
pub const REPORT: usize = 64;

/// What the first report of a message holds of it, and each that follows.
const FIRST: usize = REPORT - 7;
const NEXT: usize = REPORT - 5;

/// The longest message: a first report and the 128 that a sequence number
/// can count.
pub const MESSAGE_MAX: usize = FIRST + 128 * NEXT;

/// The channel on which one is asked for.
const BROADCAST: [u8; 4] = [0xff; 4];

const INIT: u8 = 0x06;
/// The command that carries a CTAP2 message.
pub const CBOR: u8 = 0x10;
const CANCEL: u8 = 0x11;
const KEEPALIVE: u8 = 0x3b;
const ERROR: u8 = 0x3f;

/// The bit of a report's fifth byte that marks a message's first.
const STARTS: u8 = 0x80;

/// The capability bit of a key that takes CTAP2's messages.
const HAS_CBOR: u8 = 0x04;

const CHANNEL_BUSY: u8 = 0x06;
/// CTAP2's status for a command that CANCEL ended.
const CANCELLED: u8 = 0x2d;

/// How long a key has to answer what needs nobody.
pub const PROMPT: Duration = Duration::from_secs(2);

/// How long a busy channel is asked again, and how often.
const BUSY_FOR: Duration = Duration::from_secs(2);
const BUSY_PAUSE: Duration = Duration::from_millis(100);

/// How long the answer to CANCEL is waited for.
const CANCEL_WAIT: Duration = Duration::from_millis(500);

/// The most reports of an abandoned message that are thrown away before a
/// new one is sent.
const STALE_MAX: usize = 256;

/// What a key waits for while it keeps its answer back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Waiting {
    /// It is at work.
    Busy,
    /// It wants to be touched.
    Touch,
}

/// The way a key's reports travel.
pub trait Reports {
    /// Sends one report to the key.
    ///
    /// # Errors
    ///
    /// If the key did not take it.
    fn send(&mut self, report: &[u8; REPORT]) -> io::Result<()>;

    /// The key's next report, or none if none came before `until`.
    ///
    /// An error of the kind [`io::ErrorKind::Interrupted`] says that nobody
    /// wants the answer any more: the key is told to stop, and the command
    /// ends with [`Error::Cancelled`]. It is said once, so that the key's
    /// own last answer can still be read.
    ///
    /// # Errors
    ///
    /// If the key cannot be read, as once it is unplugged.
    fn receive(&mut self, until: Instant) -> io::Result<Option<[u8; REPORT]>>;
}

/// One channel to a key.
#[derive(Debug)]
pub struct Channel<R> {
    reports: R,
    id: [u8; 4],
}

impl<R: Reports> Channel<R> {
    /// Asks the key behind `reports` for a channel.
    ///
    /// # Errors
    ///
    /// [`Error::TooOld`] for a key that speaks only the protocol before
    /// CTAP2, [`Error::Timeout`] for one that does not answer, and
    /// [`Error::Device`] and [`Error::Answer`] as any command.
    pub fn open(reports: R) -> Result<Channel<R>, Error> {
        let mut channel = Channel { reports, id: BROADCAST };
        let mut nonce = [0; 8];
        random(&mut nonce)?;
        channel.drain()?;
        channel.send(INIT, &nonce)?;
        let until = Instant::now() + PROMPT;
        loop {
            let Some((command, answer)) = channel.message(until)? else {
                return Err(Error::Timeout);
            };
            // Another program's question on the same channel has an answer
            // here too, under its own nonce.
            if command != INIT || !answer.starts_with(&nonce) {
                continue;
            }
            // The nonce, the channel, a protocol version, the key's own
            // version in three bytes, and what it can do.
            let (Some(id), Some(&can)) = (answer.get(8..12), answer.get(16)) else {
                return Err(Error::Answer);
            };
            channel.id.copy_from_slice(id);
            if channel.id == BROADCAST || channel.id == [0; 4] {
                return Err(Error::Answer);
            }
            if can & HAS_CBOR == 0 {
                return Err(Error::TooOld);
            }
            return Ok(channel);
        }
    }

    /// Sends `data` as `command` and gives the key's answer to it. `waiting`
    /// is told each time what the key waits for changes. After `until`, the
    /// key is told to stop.
    ///
    /// # Errors
    ///
    /// [`Error::Timeout`] and [`Error::Cancelled`] for a command that was
    /// stopped, [`Error::Busy`], [`Error::Transport`] for what the key
    /// refused to carry, and [`Error::Device`] and [`Error::Answer`].
    pub fn command(
        &mut self,
        command: u8,
        data: &[u8],
        until: Instant,
        waiting: &mut dyn FnMut(Waiting),
    ) -> Result<Vec<u8>, Error> {
        if data.len() > MESSAGE_MAX {
            return Err(Error::TooLarge);
        }
        let busy_until = until.min(Instant::now() + BUSY_FOR);
        self.drain()?;
        self.send(command, data)?;
        let mut told = None;
        loop {
            let (answered, answer) = match self.message(until) {
                Ok(Some(message)) => message,
                Ok(None) => return self.stop(command, Error::Timeout),
                Err(Error::Cancelled) => return self.stop(command, Error::Cancelled),
                Err(err) => return Err(err),
            };
            match answered {
                KEEPALIVE => {
                    let now = match answer.first() {
                        Some(1) => Waiting::Busy,
                        Some(2) => Waiting::Touch,
                        _ => continue,
                    };
                    if told != Some(now) {
                        told = Some(now);
                        waiting(now);
                    }
                }
                ERROR => match answer.first() {
                    Some(&CHANNEL_BUSY) if Instant::now() < busy_until => {
                        std::thread::sleep(BUSY_PAUSE);
                        self.send(command, data)?;
                    }
                    Some(&CHANNEL_BUSY) => return Err(Error::Busy),
                    Some(&code) => return Err(Error::Transport(code)),
                    None => return Err(Error::Answer),
                },
                _ if answered == command => return Ok(answer),
                _ => return Err(Error::Answer),
            }
        }
    }

    /// Has the key give up `command`, and reads its last word on it, so that
    /// it is ready for the next. A command that was done before the key
    /// heard of it counts as done, unless nobody wants to know.
    fn stop(&mut self, command: u8, why: Error) -> Result<Vec<u8>, Error> {
        // The reason that the command ends is worth more to the caller than
        // a failure to say so to the key.
        if self.send(CANCEL, &[]).is_err() {
            return Err(why);
        }
        let until = Instant::now() + CANCEL_WAIT;
        while let Ok(Some((answered, answer))) = self.message(until) {
            if answered == KEEPALIVE {
                continue;
            }
            let done = answered == command && answer.first() != Some(&CANCELLED);
            if done && matches!(why, Error::Timeout) {
                return Ok(answer);
            }
            break;
        }
        Err(why)
    }

    /// Throws away what is left of a message that was given up on.
    fn drain(&mut self) -> Result<(), Error> {
        for _ in 0..STALE_MAX {
            if self.reports.receive(Instant::now()).map_err(failed)?.is_none() {
                break;
            }
        }
        Ok(())
    }

    /// Sends `data`, at most [`MESSAGE_MAX`] bytes of it, as `command`.
    fn send(&mut self, command: u8, data: &[u8]) -> Result<(), Error> {
        let (first, rest) = data.split_at(data.len().min(FIRST));
        let mut report = [0; REPORT];
        report[..4].copy_from_slice(&self.id);
        report[4] = STARTS | command;
        let length = u16::try_from(data.len()).map_err(|_| Error::TooLarge)?;
        report[5..7].copy_from_slice(&length.to_be_bytes());
        report[7..7 + first.len()].copy_from_slice(first);
        self.reports.send(&report).map_err(Error::Device)?;
        for (sequence, part) in (0u8..).zip(rest.chunks(NEXT)) {
            report[4..].fill(0);
            report[4] = sequence;
            report[5..5 + part.len()].copy_from_slice(part);
            self.reports.send(&report).map_err(Error::Device)?;
        }
        Ok(())
    }

    /// The channel's next report, or none once `until` has passed.
    fn report(&mut self, until: Instant) -> Result<Option<[u8; REPORT]>, Error> {
        // A key that never stops sending to other channels is left too.
        while Instant::now() < until {
            let Some(report) = self.reports.receive(until).map_err(failed)? else {
                break;
            };
            if report[..4] == self.id {
                return Ok(Some(report));
            }
        }
        Ok(None)
    }

    /// The channel's next message: its command and what it holds.
    fn message(&mut self, until: Instant) -> Result<Option<(u8, Vec<u8>)>, Error> {
        let first = loop {
            let Some(report) = self.report(until)? else { return Ok(None) };
            // Anything else is the rest of a message that was given up on.
            if report[4] & STARTS != 0 {
                break report;
            }
        };
        let length = usize::from(u16::from_be_bytes([first[5], first[6]]));
        if length > MESSAGE_MAX {
            return Err(Error::Answer);
        }
        let mut data = first[7..7 + length.min(FIRST)].to_vec();
        let mut sequence = 0;
        while data.len() < length {
            let Some(report) = self.report(until)? else { return Ok(None) };
            if report[4] != sequence {
                return Err(Error::Answer);
            }
            // At most 127, since no message takes more than 128 of these.
            sequence += 1;
            data.extend_from_slice(&report[5..5 + (length - data.len()).min(NEXT)]);
        }
        Ok(Some((first[4] & !STARTS, data)))
    }
}

/// What a failure to receive means ([`Reports::receive`]).
fn failed(err: io::Error) -> Error {
    match err.kind() {
        io::ErrorKind::Interrupted => Error::Cancelled,
        _ => Error::Device(err),
    }
}

#[cfg(test)]
mod tests;
