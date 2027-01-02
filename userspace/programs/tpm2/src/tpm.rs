// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The chip: commands sent and answers taken apart (part 3), for those
//! commands that carry no secret. Those that do go through a
//! [`crate::session::Session`].

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::time::{Duration, Instant};

use zeroize::Zeroizing;

use crate::error::{INITIALIZE, is_again};
use crate::wire::{Reader, Writer};
use crate::{Digest, Error};

/// Where the kernel has the TPM (radix-tpm(4)).
pub const DEVICE: &str = "/devices/tpm0";

/// The longest command and answer: the kernel's buffer.
pub(crate) const MOST: usize = 4096;

/// How long [`Tpm::open`] waits for another program to let go of it.
const PATIENCE: Duration = Duration::from_secs(10);

/// How often a command is sent again that the TPM asks to have again.
const TRIES: u32 = 50;

/// The commands' numbers (part 2, 6.5.2).
pub(crate) mod command {
    pub const CLEAR: u32 = 0x126;
    pub const CREATE_PRIMARY: u32 = 0x131;
    pub const PCR_EVENT: u32 = 0x13c;
    pub const CREATE: u32 = 0x153;
    pub const LOAD: u32 = 0x157;
    pub const UNSEAL: u32 = 0x15e;
    pub const FLUSH_CONTEXT: u32 = 0x165;
    pub const POLICY_AUTH_VALUE: u32 = 0x16b;
    pub const START_AUTH_SESSION: u32 = 0x176;
    pub const GET_CAPABILITY: u32 = 0x17a;
    pub const PCR_READ: u32 = 0x17e;
    pub const POLICY_PCR: u32 = 0x17f;
}

/// Handles the TPM always has (part 2, 7.4).
pub(crate) mod handle {
    /// The owner, under whose seed the storage key is.
    pub const OWNER: u32 = 0x4000_0001;
    /// None.
    pub const NULL: u32 = 0x4000_0007;
    /// A session of a password in the clear: here always an empty one.
    pub const PASSWORD: u32 = 0x4000_0009;
    /// The one who may clear it and forgive wrong PINs.
    pub const LOCKOUT: u32 = 0x4000_000a;
}

/// What names a structure or an algorithm (part 2, 6.3 and 6.9).
pub(crate) mod id {
    pub const SHA256: u16 = 0x000b;
    pub const NO_SESSIONS: u16 = 0x8001;
    pub const SESSIONS: u16 = 0x8002;
}

/// `TPM_CAP_HANDLES`, and where the handles of each kind that a program
/// can leave behind start: sessions loaded and saved, and objects.
const CAPABILITY_HANDLES: u32 = 1;
const LEFT_BEHIND: [u32; 3] = [0x0200_0000, 0x0300_0000, 0x8000_0000];

/// Carries a command to the TPM and its answer back.
pub trait Transport {
    /// Sends `command`, whole, and returns the answer, whole.
    fn transmit(&mut self, command: &[u8]) -> io::Result<Zeroizing<Vec<u8>>>;
}

/// The kernel's device.
struct Device(File);

impl Transport for Device {
    fn transmit(&mut self, command: &[u8]) -> io::Result<Zeroizing<Vec<u8>>> {
        self.0.write_all(command)?;
        let mut answer = Zeroizing::new(vec![0; MOST]);
        let len = self.0.read(&mut answer)?;
        answer.truncate(len);
        Ok(answer)
    }
}

/// The TPM, held by this program until dropped.
pub struct Tpm {
    transport: Box<dyn Transport>,
}

/// What an answer holds after its header: the handle, for a command that
/// makes one, and the rest.
pub(crate) struct Answer(Zeroizing<Vec<u8>>);

impl Answer {
    pub(crate) fn read(&self) -> Reader<'_> {
        Reader::new(&self.0)
    }
}

impl Tpm {
    /// Takes the computer's TPM, waiting up to ten seconds for a program
    /// that has it, and empties it of the objects and sessions that one
    /// may have left.
    pub fn open() -> Result<Tpm, Error> {
        let start = Instant::now();
        loop {
            let device = match OpenOptions::new().read(true).write(true).open(DEVICE) {
                Ok(device) => device,
                Err(err) if err.kind() == io::ErrorKind::NotFound => return Err(Error::Absent),
                Err(err) => return Err(Error::Io(err)),
            };
            // The first command is what takes it.
            match Tpm::with(Box::new(Device(device))) {
                Err(Error::Busy) if start.elapsed() < PATIENCE => {
                    std::thread::sleep(Duration::from_millis(100));
                }
                taken => return taken,
            }
        }
    }

    /// The TPM behind `transport`, emptied of what was left in it.
    pub fn with(transport: Box<dyn Transport>) -> Result<Tpm, Error> {
        let mut tpm = Tpm { transport };
        for first in LEFT_BEHIND {
            for handle in tpm.handles(first)? {
                tpm.flush(handle)?;
            }
        }
        Ok(tpm)
    }

    /// The TPM behind `transport`, whatever is in it.
    #[cfg(test)]
    pub(crate) fn without_look(transport: Box<dyn Transport>) -> Tpm {
        Tpm { transport }
    }

    #[cfg(test)]
    pub(crate) fn into_transport(self) -> Box<dyn Transport> {
        self.transport
    }

    /// Sends a command of `handles` and `parameters`, without a session.
    pub(crate) fn plain(
        &mut self,
        command: u32,
        handles: &[u32],
        parameters: &[u8],
    ) -> Result<Answer, Error> {
        let mut body = Writer::new();
        for handle in handles {
            body.u32(*handle);
        }
        body.bytes(parameters);
        self.send(id::NO_SESSIONS, command, body.done())
    }

    /// Sends a command on `target` with its password, which is empty, and
    /// returns what it gives: the handle if `makes` one, and the
    /// parameters.
    pub(crate) fn with_empty_password(
        &mut self,
        command: u32,
        target: u32,
        makes: bool,
        parameters: &[u8],
    ) -> Result<(u32, Zeroizing<Vec<u8>>), Error> {
        let mut body = Writer::new();
        // The session: no nonce, to go on with it, and no password.
        body.u32(target).u32(9).u32(handle::PASSWORD).u16(0).u8(1).u16(0);
        body.bytes(parameters);
        let answer = self.send(id::SESSIONS, command, body.done())?;
        let mut read = answer.read();
        let made = if makes { read.u32()? } else { 0 };
        let len = read.u32()?;
        let parameters = read.bytes(usize::try_from(len).map_err(|_| Error::Answer)?)?;
        Ok((made, Zeroizing::new(parameters.to_vec())))
    }

    /// Sends the command `command` with `body`, and again when the TPM asks
    /// for that; returns what the answer holds after its header.
    pub(crate) fn send(&mut self, tag: u16, command: u32, body: &[u8]) -> Result<Answer, Error> {
        let size = 10 + body.len();
        if size > MOST {
            return Err(Error::Io(io::ErrorKind::InvalidInput.into()));
        }
        let mut text = Writer::new();
        text.u16(tag).u32(size as u32).u32(command).bytes(body);
        let mut tries = 0;
        loop {
            let answer = self.transport.transmit(text.done()).map_err(|err| match err.kind() {
                io::ErrorKind::ResourceBusy => Error::Busy,
                _ => Error::Io(err),
            })?;
            let mut read = Reader::new(&answer);
            let (answered, size, code) = (read.u16()?, read.u32()?, read.u32()?);
            if usize::try_from(size) != Ok(answer.len()) {
                return Err(Error::Answer);
            }
            if code == 0 {
                // An answer to a command with a session has one too.
                let fine = answered == tag;
                let body = Zeroizing::new(read.rest().to_vec());
                return if fine { Ok(Answer(body)) } else { Err(Error::Answer) };
            }
            tries += 1;
            if !is_again(code) || tries > TRIES {
                return Err(Error::from_code(code));
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// The handles there are from `first` on, of its kind.
    fn handles(&mut self, first: u32) -> Result<Vec<u32>, Error> {
        let mut parameters = Writer::new();
        parameters.u32(CAPABILITY_HANDLES).u32(first).u32(64);
        let answer = match self.plain(command::GET_CAPABILITY, &[], parameters.done()) {
            Err(Error::Code(INITIALIZE)) => return Err(Error::Disabled),
            answer => answer?,
        };
        let mut read = answer.read();
        let (_more, capability, count) = (read.u8()?, read.u32()?, read.u32()?);
        if capability != CAPABILITY_HANDLES {
            return Err(Error::Answer);
        }
        // Fails at the end of the answer, however many it claims.
        let mut handles = Vec::new();
        for _ in 0..count {
            handles.push(read.u32()?);
        }
        Ok(handles)
    }

    /// Lets go of the object or session `handle`.
    pub(crate) fn flush(&mut self, handle: u32) -> Result<(), Error> {
        let mut parameters = Writer::new();
        parameters.u32(handle);
        self.plain(command::FLUSH_CONTEXT, &[], parameters.done()).map(|_| ())
    }

    /// The value of the register `number`, in the bank of SHA-256.
    pub fn register(&mut self, number: u32) -> Result<Digest, Error> {
        let mut parameters = Writer::new();
        selection(&mut parameters, &[number]);
        let answer = self.plain(command::PCR_READ, &[], parameters.done())?;
        let mut read = answer.read();
        let _update_counter = read.u32()?;
        // What it read, in the form it was asked: nothing, where the bank
        // is turned off.
        let banks = read.u32()?;
        for _ in 0..banks {
            read.u16()?;
            let len = read.u8()?;
            read.bytes(len.into())?;
        }
        if read.u32()? != 1 {
            return Err(Error::Disabled);
        }
        read.sized()?.try_into().map_err(|_| Error::Answer)
    }

    /// Extends the register `number` with the digest of `event`, in every
    /// bank. Only a restart takes it back.
    pub fn extend(&mut self, number: u32, event: &[u8]) -> Result<(), Error> {
        let mut parameters = Writer::new();
        parameters.sized(event);
        self.with_empty_password(command::PCR_EVENT, number, false, parameters.done())?;
        Ok(())
    }

    /// Clears the TPM: gives its owner's hierarchy a new seed, so that
    /// nothing sealed or made in it before opens again, and takes away its
    /// owner's passwords.
    pub fn clear(&mut self) -> Result<(), Error> {
        self.with_empty_password(command::CLEAR, handle::LOCKOUT, false, &[])
            .map(|_| ())
            .map_err(owned)
    }
}

/// An empty password that was wrong: there is one.
pub(crate) fn owned(err: Error) -> Error {
    match err {
        Error::Pin | Error::LockedOut => Error::Owned,
        err => err,
    }
}

/// Writes the list of the registers `numbers` in the bank of SHA-256
/// (`TPML_PCR_SELECTION`), one bit each of the 24 a PC's TPM has.
pub(crate) fn selection(out: &mut Writer, numbers: &[u32]) {
    let bits = numbers.iter().filter(|&&number| number < 24).fold(0u32, |bits, n| bits | 1 << n);
    let [a, b, c, _] = bits.to_le_bytes();
    out.u32(1).u16(id::SHA256).u8(3).bytes(&[a, b, c]);
}
