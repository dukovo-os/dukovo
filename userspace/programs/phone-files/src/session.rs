// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A session with a device: one operation after the other, each a command,
//! its bytes one way or the other if it has any, and the device's answer
//! (the USB Still Image Capture Device Definition 1.0, sections 5 and 7).
//!
//! The bytes of a large file are fetched or put in pieces, by as many calls
//! as the caller likes, and until the last of them the device does nothing
//! else. A caller that asks for something else meanwhile takes that back.
//!
//! When a device falls silent or answers with nonsense, the transaction is
//! taken back and what it still sends is thrown away; if it does not come
//! round, it is reset, and the session has to be opened again. Either way
//! the next operation finds a device that listens.

use std::time::{Duration, Instant};

use crate::pipe::{About, Fault, Pipe, TRANSFER};
use crate::ptp::{self, HEADER, Header, Kind, PARAMETERS, UNKNOWN, event, operation, response};

/// How long a device may take for each transfer: short of what a folder that
/// is served may take to answer (`folder_server::ANSWER_MAX`), with time left
/// to get it to listen again.
const LIMIT: Duration = Duration::from_secs(12);
/// How long it may stay silent while what it still sends is thrown away.
const SILENCE: Duration = Duration::from_millis(200);
/// How many transfers of what it still sends are thrown away.
const LEFTOVERS: usize = 64;
/// How long it is waited for until it listens again, and how long apart it
/// is asked whether it does.
const BACK_WITHIN: Duration = Duration::from_secs(5);
const BETWEEN_LOOKS: Duration = Duration::from_millis(100);
/// What is left of a file that is no longer wanted is received rather than
/// taken back, up to this many bytes: not every device takes a transaction
/// back well.
const RECEIVED_ANYWAY: u64 = 4 << 20;
/// How many empty packets and answers to earlier operations are passed over
/// where an answer belongs.
const PASSED_OVER: usize = 8;

/// The class's requests (section 5.2).
mod request {
    /// Take a transaction back.
    pub const CANCEL: u8 = 0x64;
    /// Start over.
    pub const RESET: u8 = 0x66;
    /// Say how it is.
    pub const STATUS: u8 = 0x67;
}

/// Why an operation was not done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The device says why, by the number of a [`response`].
    Said(u16),
    /// It took too long.
    TimedOut,
    /// It answered with something that is no answer.
    Broken,
    /// It was unplugged.
    Unplugged,
    /// The folder that was to be deleted has something in it.
    NotEmpty,
}

/// The parameters of an answer.
pub type Answer = [u32; PARAMETERS];

/// The bytes of an operation that is not done yet.
#[derive(Debug)]
enum Held {
    /// They come: as many are left, if the device said; and those that
    /// came already, of which so many were taken.
    Coming { left: Option<u64>, ahead: Vec<u8>, taken: usize },
    /// They go: as many are left, and those that wait until they fill a
    /// transfer.
    Going { left: u64, gathered: Vec<u8> },
}

/// A session with the device behind `P`.
#[derive(Debug)]
pub struct Session<P> {
    pipe: P,
    /// Whether the device has one open.
    is_open: bool,
    /// The number of the last transaction.
    transaction: u32,
    held: Option<Held>,
}

impl<P: Pipe> Session<P> {
    /// Speaks with the device behind `pipe`, which has no session yet.
    pub fn new(mut pipe: P) -> Session<P> {
        pipe.limit(LIMIT);
        Session { pipe, is_open: false, transaction: 0, held: None }
    }

    /// What the device is.
    #[must_use]
    pub fn about(&self) -> About {
        self.pipe.about()
    }

    /// The way to the device.
    pub fn pipe(&mut self) -> &mut P {
        &mut self.pipe
    }

    /// Whether the session is open: a device that had to be reset has none.
    #[must_use]
    pub fn is_open(&self) -> bool {
        self.is_open
    }

    /// Notes that the device started over by itself, its session with it.
    pub fn lost(&mut self) {
        self.is_open = false;
    }

    /// Whether the bytes of [`Session::begin_fetch`] still come.
    #[must_use]
    pub fn is_fetching(&self) -> bool {
        matches!(self.held, Some(Held::Coming { .. }))
    }

    /// Opens the session. One that somebody left open is closed first.
    ///
    /// # Errors
    ///
    /// Why the device opened none.
    pub fn open(&mut self) -> Result<(), Error> {
        self.is_open = false;
        let mut opened = self.ask(operation::OPEN_SESSION, &[1]);
        if opened == Err(Error::Said(response::SESSION_ALREADY_OPEN)) {
            self.ask(operation::CLOSE_SESSION, &[])?;
            opened = self.ask(operation::OPEN_SESSION, &[1]);
        }
        opened?;
        self.is_open = true;
        Ok(())
    }

    /// Closes the session, so that the device is done with this computer.
    pub fn close(&mut self) {
        if self.is_open {
            let _ = self.ask(operation::CLOSE_SESSION, &[]);
            self.is_open = false;
        }
    }

    /// Has the device do `operation`, which carries no bytes.
    ///
    /// # Errors
    ///
    /// Why it did not.
    pub fn ask(&mut self, operation: u16, parameters: &[u32]) -> Result<Answer, Error> {
        self.command(operation, parameters)?;
        self.answer()
    }

    /// Has the device do `operation` and returns the bytes it brings, at
    /// most `most`.
    ///
    /// # Errors
    ///
    /// Why it did not; [`Error::Broken`] for more bytes than `most`.
    pub fn fetch(
        &mut self,
        operation: u16,
        parameters: &[u32],
        most: usize,
    ) -> Result<Vec<u8>, Error> {
        let size = self.begin_fetch(operation, parameters)?;
        if size.is_some_and(|size| size > most as u64) {
            self.take_back();
            return Err(Error::Broken);
        }
        // Room for what it says is made at once only as far as it is likely,
        // with some to spare, so that the last packet has room to be full.
        let likely = size.map_or(0, |size| usize::try_from(size).unwrap_or(0).min(TRANSFER));
        let mut bytes = vec![0; likely + self.packets_of(1024)];
        let mut length = 0;
        loop {
            if length == bytes.len() {
                bytes.resize(2 * length, 0);
            }
            let came = self.fetch_more(&mut bytes[length..])?;
            if came == 0 {
                break;
            }
            length += came;
            if length > most {
                self.take_back();
                return Err(Error::Broken);
            }
        }
        bytes.truncate(length);
        self.end_fetch()?;
        Ok(bytes)
    }

    /// Has the device begin `operation`, whose bytes [`Session::fetch_more`]
    /// takes; says how many there are, if the device does.
    ///
    /// # Errors
    ///
    /// Why it did not.
    pub fn begin_fetch(
        &mut self,
        operation: u16,
        parameters: &[u32],
    ) -> Result<Option<u64>, Error> {
        self.command(operation, parameters)?;
        // One packet, since only its header says how much there is: a
        // transfer that asks for more than comes would take the answer for
        // bytes, from a device that does not end full packets with an empty
        // one.
        let mut first = vec![0; self.packets_of(64)];
        for _ in 0..PASSED_OVER {
            let came = self.pipe.receive(&mut first).map_err(|fault| self.recover(fault))?;
            if came == 0 {
                continue;
            }
            let Some((header, rest)) = Header::read(&first[..came]) else {
                return Err(self.recover(Fault::Broken));
            };
            if self.is_earlier(header) {
                continue;
            }
            return match header.kind {
                Kind::Response => match Self::answered(header, rest) {
                    // Done with no bytes.
                    Ok(_) => Err(Error::Broken),
                    Err(error) => Err(error),
                },
                Kind::Data => {
                    let said = u64::from(header.length) - HEADER as u64;
                    let size = (header.length != UNKNOWN).then_some(said);
                    // A device may send the header as a packet of its own.
                    let ended = came < first.len() && came != HEADER;
                    let here = rest.len() as u64;
                    let left = if ended { Some(0) } else { size.map(|size| size - here) };
                    let ahead = rest.to_vec();
                    self.held = Some(Held::Coming { left, ahead, taken: 0 });
                    Ok(size)
                }
                Kind::Command | Kind::Event => Err(self.recover(Fault::Broken)),
            };
        }
        Err(self.recover(Fault::Broken))
    }

    /// Takes the next bytes of the operation begun into `into`: how many
    /// came, 0 once there are no more.
    ///
    /// # Errors
    ///
    /// Why the rest will not come; the operation is then over.
    pub fn fetch_more(&mut self, into: &mut [u8]) -> Result<usize, Error> {
        let packet = self.pipe.about().packet_in;
        let Some(Held::Coming { left, ahead, taken }) = &mut self.held else {
            return Err(Error::Broken);
        };
        if *taken == ahead.len() {
            if *left == Some(0) || into.is_empty() {
                return Ok(0);
            }
            let wanted = left.map_or(TRANSFER, |left| {
                usize::try_from(left).map_or(TRANSFER, |left| left.min(TRANSFER))
            });
            let wanted = wanted.next_multiple_of(packet);
            let straight = wanted.min(into.len() / packet * packet);
            let (length, came) = if straight > 0 {
                (straight, self.pipe.receive(&mut into[..straight]))
            } else {
                *taken = 0;
                ahead.resize(packet, 0);
                (packet, self.pipe.receive(ahead))
            };
            let came = match came {
                Ok(came) => came,
                Err(fault) => return Err(self.recover(fault)),
            };
            // No more than the device said, whatever fills the last packet.
            let count =
                left.map_or(came, |left| usize::try_from(left).map_or(came, |left| left.min(came)));
            *left = if came < length { Some(0) } else { left.map(|left| left - count as u64) };
            if straight > 0 {
                return Ok(count);
            }
            ahead.truncate(count);
        }
        let count = into.len().min(ahead.len() - *taken);
        into[..count].copy_from_slice(&ahead[*taken..*taken + count]);
        *taken += count;
        Ok(count)
    }

    /// The device's answer to the operation whose bytes were all fetched.
    ///
    /// # Errors
    ///
    /// Why it was not done.
    pub fn end_fetch(&mut self) -> Result<Answer, Error> {
        // One that did not say how many there are ends with a look for more.
        if matches!(self.held, Some(Held::Coming { left: None, .. }))
            && self.fetch_more(&mut [0])? > 0
        {
            self.take_back();
            return Err(Error::Broken);
        }
        match self.held {
            Some(Held::Coming { left: Some(0), .. }) => {
                self.held = None;
                self.answer()
            }
            _ => {
                self.take_back();
                Err(Error::Broken)
            }
        }
    }

    /// Has the device do `operation` with `bytes`.
    ///
    /// # Errors
    ///
    /// Why it did not.
    pub fn put(
        &mut self,
        operation: u16,
        parameters: &[u32],
        bytes: &[u8],
    ) -> Result<Answer, Error> {
        self.begin_put(operation, parameters, bytes.len() as u64)?;
        self.put_more(bytes)?;
        self.end_put()
    }

    /// Has the device begin `operation`, which takes the `size` bytes that
    /// [`Session::put_more`] gives.
    ///
    /// # Errors
    ///
    /// Why it did not.
    pub fn begin_put(
        &mut self,
        operation: u16,
        parameters: &[u32],
        size: u64,
    ) -> Result<(), Error> {
        self.command(operation, parameters)?;
        let length = u32::try_from(size + HEADER as u64).unwrap_or(UNKNOWN);
        let transaction = self.transaction;
        let header = Header { length, kind: Kind::Data, code: operation, transaction };
        let mut gathered = Vec::with_capacity(TRANSFER);
        gathered.extend(header.write());
        self.held = Some(Held::Going { left: size, gathered });
        Ok(())
    }

    /// Gives the operation begun its next `bytes`, no more than are left.
    ///
    /// # Errors
    ///
    /// Why the device takes no more; the operation is then over.
    pub fn put_more(&mut self, mut bytes: &[u8]) -> Result<(), Error> {
        let Some(Held::Going { left, gathered }) = &mut self.held else {
            return Err(Error::Broken);
        };
        let Some(rest) = left.checked_sub(bytes.len() as u64) else {
            self.take_back();
            return Err(Error::Broken);
        };
        *left = rest;
        while !bytes.is_empty() {
            let (now, later) = bytes.split_at(bytes.len().min(TRANSFER - gathered.len()));
            gathered.extend_from_slice(now);
            bytes = later;
            if gathered.len() == TRANSFER {
                if let Err(fault) = self.pipe.send(gathered) {
                    return Err(self.recover(fault));
                }
                gathered.clear();
            }
        }
        Ok(())
    }

    /// The device's answer to the operation that was given all its bytes.
    ///
    /// # Errors
    ///
    /// Why it was not done.
    pub fn end_put(&mut self) -> Result<Answer, Error> {
        match self.held.take() {
            Some(Held::Going { left: 0, gathered }) => {
                self.end_phase(&gathered)?;
                self.answer()
            }
            held => {
                self.held = held;
                self.take_back();
                Err(Error::Broken)
            }
        }
    }

    /// Takes back the operation whose bytes are on their way, if there is
    /// one.
    pub fn take_back(&mut self) {
        let little = match &self.held {
            None => return,
            Some(Held::Coming { left: Some(left), .. }) => *left <= RECEIVED_ANYWAY,
            Some(_) => false,
        };
        if little {
            let mut thrown_away = vec![0; TRANSFER];
            loop {
                match self.fetch_more(&mut thrown_away) {
                    Ok(0) => break,
                    Ok(_) => {}
                    // It was taken back.
                    Err(_) => return,
                }
            }
            let _ = self.end_fetch();
        } else {
            self.recover(Fault::Broken);
        }
    }

    /// Sends the command `operation`, once nothing else goes on.
    fn command(&mut self, operation: u16, parameters: &[u32]) -> Result<(), Error> {
        self.take_back();
        // Outside a session, and for the one that opens it, it is 0.
        self.transaction = match self.transaction {
            _ if !self.is_open => 0,
            0xffff_fffe.. => 1,
            last => last + 1,
        };
        let length = u32::try_from(HEADER + 4 * parameters.len()).unwrap_or(UNKNOWN);
        let transaction = self.transaction;
        let header = Header { length, kind: Kind::Command, code: operation, transaction };
        let mut bytes = header.write().to_vec();
        bytes.extend(parameters.iter().flat_map(|parameter| parameter.to_le_bytes()));
        self.end_phase(&bytes)
    }

    /// Sends the last `bytes` of a phase, and an empty packet if they end
    /// with a full one.
    fn end_phase(&mut self, bytes: &[u8]) -> Result<(), Error> {
        let packet = self.pipe.about().packet_out;
        let mut sent = if bytes.is_empty() { Ok(()) } else { self.pipe.send(bytes) };
        if sent.is_ok() && bytes.len().is_multiple_of(packet) {
            sent = self.pipe.end();
        }
        sent.map_err(|fault| self.recover(fault))
    }

    /// Waits for the device's answer to the last command.
    fn answer(&mut self) -> Result<Answer, Error> {
        let mut bytes = vec![0; self.packets_of(512)];
        for _ in 0..PASSED_OVER {
            let came = self.pipe.receive(&mut bytes).map_err(|fault| self.recover(fault))?;
            // An empty packet may end the bytes before it.
            if came == 0 {
                continue;
            }
            match Header::read(&bytes[..came]) {
                Some((header, _)) if self.is_earlier(header) => {}
                Some((header, rest)) if header.kind == Kind::Response => {
                    self.is_open &= header.code != response::SESSION_NOT_OPEN;
                    return Self::answered(header, rest);
                }
                _ => break,
            }
        }
        Err(self.recover(Fault::Broken))
    }

    fn answered(header: Header, rest: &[u8]) -> Result<Answer, Error> {
        match header.code {
            response::OK => Ok(ptp::parameters(rest)),
            code => Err(Error::Said(code)),
        }
    }

    /// Whether the container that starts with `header` belongs to an
    /// operation before the last, which was taken back. Some devices number
    /// their answers as they like, and those are believed.
    fn is_earlier(&self, header: Header) -> bool {
        (1..self.transaction).contains(&header.transaction)
    }

    /// At least `bytes`, in whole packets from the device.
    fn packets_of(&self, bytes: usize) -> usize {
        bytes.next_multiple_of(self.pipe.about().packet_in)
    }

    /// Gets the device to listen again after `fault`, and says what that
    /// makes of the operation. The computer's keyboard and disks may wait
    /// with each request, so one that does not answer the first is asked no
    /// other: the next operation opens a session anew.
    fn recover(&mut self, fault: Fault) -> Error {
        self.held = None;
        let error = match fault {
            Fault::Unplugged => return Error::Unplugged,
            Fault::TimedOut => Error::TimedOut,
            Fault::Refused | Fault::Broken => Error::Broken,
        };
        let until = Instant::now() + BACK_WITHIN;
        if fault != Fault::Refused {
            let mut taken_back = event::CANCEL_TRANSACTION.to_le_bytes().to_vec();
            taken_back.extend(self.transaction.to_le_bytes());
            // A device that does not know the request still falls silent.
            match self.pipe.request(request::CANCEL, &taken_back) {
                Err(Fault::Unplugged) => return Error::Unplugged,
                Err(Fault::TimedOut) => return self.given_up(error),
                _ => {}
            }
            self.pipe.limit(SILENCE);
            let mut thrown_away = vec![0; TRANSFER];
            let mut left = (0..LEFTOVERS).take_while(|_| Instant::now() < until);
            let silent = left.any(|_| self.pipe.receive(&mut thrown_away).is_err());
            self.pipe.limit(LIMIT);
            if !silent {
                return self.reset(error);
            }
        }
        while Instant::now() < until {
            let mut status = [0; 32];
            match self.pipe.answer(request::STATUS, &mut status) {
                Ok(count) if count >= 4 => {
                    let code = u16::from_le_bytes([status[2], status[3]]);
                    match code {
                        response::DEVICE_BUSY => self.pipe.rest(BETWEEN_LOOKS),
                        response::OK | response::TRANSACTION_CANCELLED => return error,
                        // Why it refused.
                        code if fault == Fault::Refused => return Error::Said(code),
                        _ => return error,
                    }
                }
                // It does not know the request, which not all do.
                Ok(_) | Err(Fault::Refused) => return error,
                Err(Fault::Unplugged) => return Error::Unplugged,
                Err(Fault::TimedOut) => return self.given_up(error),
                Err(Fault::Broken) => break,
            }
        }
        self.reset(error)
    }

    /// Has the device start over, its session with it.
    fn reset(&mut self, error: Error) -> Error {
        match self.pipe.request(request::RESET, &[]) {
            Err(Fault::Unplugged) => return Error::Unplugged,
            Err(Fault::TimedOut) => {}
            _ => {
                let _ = self.pipe.clear();
            }
        }
        self.given_up(error)
    }

    /// Leaves the session, which the device may have lost.
    fn given_up(&mut self, error: Error) -> Error {
        self.is_open = false;
        error
    }
}
