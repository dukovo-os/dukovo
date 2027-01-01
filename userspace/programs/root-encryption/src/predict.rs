// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the TPM's registers will hold when a slot starts (ADR 0979).
//!
//! No list of what each firmware measures is kept. The log of this start
//! is replayed instead, with the hash of each thing that will be another
//! put in place of the old one's, and nothing is foretold from a log that
//! does not lead to what the registers hold: that is a firmware that
//! measures more than it says.

use std::fmt;

use authenticode::pe;
use measured::log::{self, Algorithm, EV_NO_ACTION, Event, Log};
use measured::parts;
use startup_image::pe::{Layout, sections};

use crate::tokens::Values;

/// The firmware started a program (TCG PC Client Platform Firmware
/// Profile, 10.4.1): its digest is the program's Authenticode hash.
const STARTED_PROGRAM: u32 = 0x8000_0003;
/// It read a variable of Secure Boot's: its data is the variable as
/// `UEFI_VARIABLE_DATA` has it, and its digest the hash of that.
const READ_VARIABLE: u32 = 0x8000_0001;

/// The bytes of `UEFI_VARIABLE_DATA` before the name: the vendor, and the
/// lengths of the name in characters and of the value in bytes.
const VARIABLE_HEADER: usize = 32;

/// Gives the value of a variable of the firmware's as it is now, by its
/// vendor and name; `None` if there is none.
pub type Variable<'a> = dyn Fn(&[u8; 16], &str) -> std::io::Result<Option<Vec<u8>>> + 'a;

/// Why nothing is foretold.
#[derive(Debug)]
pub enum NotPredicted {
    /// The firmware keeps no log that can be read.
    Log(log::Error),
    /// The log does not lead to what this register holds.
    Differs(u32),
    /// The log has no boot manager that started a startup image.
    Programs,
    /// The boot manager or the startup image is no such program.
    Image(String),
    /// This variable changed, and the firmware measures it in a way that is
    /// not known, or it cannot be read.
    Variable(String),
}

impl fmt::Display for NotPredicted {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NotPredicted::Log(err) => err.fmt(f),
            NotPredicted::Differs(pcr) => write!(
                f,
                "the firmware measured something into PCR {pcr} of the TPM that its log does not say"
            ),
            NotPredicted::Programs => {
                f.write_str("the firmware's log does not say which programs started the computer")
            }
            NotPredicted::Image(why) => write!(f, "a startup file cannot be measured: {why}"),
            NotPredicted::Variable(name) => {
                write!(f, "how the firmware will measure its variable {name} is not known")
            }
        }
    }
}

impl std::error::Error for NotPredicted {}

/// This start, as the firmware's log has it.
#[derive(Debug)]
pub struct Start<'a> {
    log: Log<'a>,
}

impl<'a> Start<'a> {
    /// Takes the log `bytes` if it leads to what the TPM holds. Of `held`,
    /// only PCRs 4 and 7 are looked at: what the startup image measured
    /// into the third is known without the log, and Dukovo measures into it
    /// again once the disks are open.
    ///
    /// # Errors
    ///
    /// [`NotPredicted::Log`] or [`NotPredicted::Differs`].
    pub fn read(bytes: &'a [u8], held: &Values) -> Result<Start<'a>, NotPredicted> {
        let log = Log::parse(bytes).map_err(NotPredicted::Log)?;
        for (pcr, held) in [(4, held.0[0]), (7, held.0[1])] {
            if log.replay(pcr, Algorithm::Sha256, &|_| None) != held {
                return Err(NotPredicted::Differs(pcr));
            }
        }
        Ok(Start { log })
    }

    /// What the registers will hold when the boot manager `manager` starts
    /// the startup image `image` with nothing odd in the request, and
    /// Secure Boot's variables are as `variable` gives them.
    ///
    /// # Errors
    ///
    /// The other [`NotPredicted`]s.
    pub fn predict(
        &self,
        manager: &[u8],
        image: &[u8],
        variable: &Variable<'_>,
    ) -> Result<Values, NotPredicted> {
        let damaged = |err: &dyn fmt::Display| NotPredicted::Image(err.to_string());
        let hash = |file| pe::image_hash(file).map_err(|err| damaged(&err));
        let parts = sections(image, Layout::File).map_err(|err| damaged(&err))?;
        Ok(Values([
            self.programs([hash(manager)?, hash(image)?])?,
            self.secure_boot(variable)?,
            parts::expected(&parts, ""),
        ]))
    }

    /// PCR 4 with the last two programs' digests replaced: what ran before
    /// those, if anything did, is the firmware's own affair.
    fn programs(&self, last: [[u8; 32]; 2]) -> Result<[u8; 32], NotPredicted> {
        let started = |event: &&Event<'_>| event.kind == STARTED_PROGRAM;
        let count = self.of(4).filter(started).count();
        let first = count.checked_sub(last.len()).ok_or(NotPredicted::Programs)?;
        let mut nth = 0;
        self.replay(4, |event| {
            if event.kind != STARTED_PROGRAM {
                return Ok(None);
            }
            nth += 1;
            Ok((nth > first).then(|| last[nth - 1 - first]))
        })
    }

    /// PCR 7 with each variable that changed since hashed as it is now, as
    /// it does when an update brings keys or revocations.
    fn secure_boot(&self, variable: &Variable<'_>) -> Result<[u8; 32], NotPredicted> {
        self.replay(7, |event| {
            if event.kind != READ_VARIABLE {
                return Ok(None);
            }
            let unknown = |name: &str| NotPredicted::Variable(name.to_owned());
            let read = Read::of(event.data).ok_or_else(|| unknown("?"))?;
            let now = variable(read.vendor, &read.name).map_err(|_| unknown(&read.name))?;
            let now = now.unwrap_or_default();
            if now == read.value {
                return Ok(None);
            }
            if event.digest(Algorithm::Sha256) != Some(&parts::sha256(event.data)) {
                return Err(unknown(&read.name));
            }
            let mut data = event.data[..event.data.len() - read.value.len()].to_vec();
            data[24..VARIABLE_HEADER].copy_from_slice(&(now.len() as u64).to_le_bytes());
            data.extend_from_slice(&now);
            Ok(Some(parts::sha256(&data)))
        })
    }

    fn of(&self, pcr: u32) -> impl Iterator<Item = &Event<'a>> {
        self.log.events().filter(move |event| event.pcr == pcr && event.kind != EV_NO_ACTION)
    }

    /// The register `pcr` after every event, with the digest that `other`
    /// gives for one, if it gives any, in place of the log's.
    fn replay(
        &self,
        pcr: u32,
        mut other: impl FnMut(&Event<'a>) -> Result<Option<[u8; 32]>, NotPredicted>,
    ) -> Result<[u8; 32], NotPredicted> {
        let mut value = [0; 32];
        for event in self.of(pcr) {
            let other = other(event)?;
            if let Some(digest) = other.as_ref().or(event.digest(Algorithm::Sha256)) {
                value = log::extend(&value, digest);
            }
        }
        Ok(value)
    }
}

/// A variable as the firmware read it.
struct Read<'a> {
    vendor: &'a [u8; 16],
    name: String,
    value: &'a [u8],
}

impl<'a> Read<'a> {
    fn of(data: &'a [u8]) -> Option<Read<'a>> {
        let long = |at: usize| {
            let bytes = data.get(at..at + 8)?.try_into().ok()?;
            usize::try_from(u64::from_le_bytes(bytes)).ok()
        };
        let name_end = long(16)?.checked_mul(2)?.checked_add(VARIABLE_HEADER)?;
        let name = data.get(VARIABLE_HEADER..name_end)?;
        let value = data.get(name_end..).filter(|value| Some(value.len()) == long(24))?;
        let name: Vec<u16> =
            name.as_chunks().0.iter().map(|unit| u16::from_le_bytes(*unit)).collect();
        Some(Read { vendor: data.first_chunk()?, name: String::from_utf16(&name).ok()?, value })
    }
}

#[cfg(test)]
mod tests;
