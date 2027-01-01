// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The TCG event log in its crypto-agile form (TCG PC Client Platform
//! Firmware Profile, 10): a header event that names the digest algorithms and
//! their sizes, then one `TCG_PCR_EVENT2` for each measurement.
//!
//! The firmware writes the log and anyone who can change the startup files
//! decides part of what is in it, so every length is checked and no input
//! makes a reader panic. A log proves nothing by itself: only a register of
//! the TPM that [`Log::replay`] agrees with does.
//!
//! [`Sizes`] and [`after`] allocate nothing, for the stub, which appends to
//! the log after boot services have ended.

use alloc::vec::Vec;
use core::fmt;

use startup_image::hash::Sha256;

/// An event that extends no register, such as the log's header.
pub const EV_NO_ACTION: u32 = 3;

/// What starts the header event's data.
const SPEC_ID: &[u8; 16] = b"Spec ID Event03\0";

/// What starts the data of the event that says from which locality the TPM
/// was started.
const STARTUP_LOCALITY: &[u8; 16] = b"StartupLocality\0";

/// `TPM_ALG_SHA256` (TPM 2.0 Library, part 2, 6.3).
const ALG_SHA256: u16 = 0x000B;

/// The header event is a `TCG_PCR_EVENT`: register, type, a 20-byte digest
/// and the data's length.
const HEADER_EVENT_SIZE: usize = 32;

/// The header event's data up to its list of algorithms.
const SPEC_ID_FIXED_SIZE: usize = 28;

/// The most digest algorithms a header may name. The TCG registry has fewer
/// for a TPM's registers, and a chip has at most five banks.
const MAX_ALGORITHMS: usize = 8;

/// The most data one event may say it has. Firmware logs whole certificate
/// databases, which are far smaller.
const MAX_EVENT_DATA: usize = 1 << 20;

/// A digest algorithm whose register bank Dukovo reads. Digests of other
/// banks are checked for their length and passed over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Algorithm {
    /// SHA-256.
    Sha256,
}

/// One measurement of the log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event<'a> {
    /// The register it extended.
    pub pcr: u32,
    /// The TCG event type, such as [`EV_NO_ACTION`].
    pub kind: u32,
    /// What extended the register, for each bank Dukovo reads.
    pub digests: Vec<(Algorithm, &'a [u8])>,
    /// What the event says of itself. Its form depends on `kind`.
    pub data: &'a [u8],
}

impl Event<'_> {
    /// The digest of the bank `algorithm`.
    pub fn digest(&self, algorithm: Algorithm) -> Option<&[u8; 32]> {
        self.digests
            .iter()
            .find(|(of, _)| *of == algorithm)
            .and_then(|(_, digest)| (*digest).try_into().ok())
    }

    /// The locality of a `StartupLocality` event.
    pub fn startup_locality(&self) -> Option<u8> {
        if self.kind != EV_NO_ACTION || self.pcr != 0 {
            return None;
        }
        self.data.strip_prefix(STARTUP_LOCALITY)?.first().copied()
    }
}

/// Why a log could not be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The log does not start with the header of a crypto-agile log.
    NotALog,
    /// The log ends inside an event, which starts at this byte.
    CutShort(usize),
    /// The event at this byte has a digest of an algorithm the header does
    /// not name, more digests than the header has algorithms, or more data
    /// than an event has.
    Damaged(usize),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::NotALog => f.write_str("this is not a TCG 2.0 event log"),
            Error::CutShort(at) => {
                write!(f, "the event log ends inside the event at byte {at}")
            }
            Error::Damaged(at) => write!(f, "the event log is damaged at byte {at}"),
        }
    }
}

impl core::error::Error for Error {}

/// The digest size of each algorithm a log's header names, which is what it
/// takes to find where an event ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sizes {
    list: [(u16, u16); MAX_ALGORITHMS],
    count: usize,
}

/// Where the parts of one event lie.
struct Spans {
    /// The first digest's algorithm.
    digests: usize,
    count: usize,
    data: usize,
    end: usize,
}

impl Sizes {
    /// The sizes of the log's header, and the header's length.
    ///
    /// # Errors
    ///
    /// [`Error::NotALog`] when `log` does not start with a whole header.
    pub fn of(log: &[u8]) -> Result<(Sizes, usize), Error> {
        let not = Error::NotALog;
        let (kind, size) = (u32_at(log, 4).ok_or(not)?, u32_at(log, 28).ok_or(not)? as usize);
        let end = HEADER_EVENT_SIZE.checked_add(size).ok_or(not)?;
        let data = log.get(HEADER_EVENT_SIZE..end).ok_or(not)?;
        if kind != EV_NO_ACTION || !data.starts_with(SPEC_ID) {
            return Err(not);
        }
        let count = u32_at(data, 24).ok_or(not)? as usize;
        if count == 0 || count > MAX_ALGORITHMS {
            return Err(not);
        }
        let mut list = [(0, 0); MAX_ALGORITHMS];
        for (index, entry) in list[..count].iter_mut().enumerate() {
            let at = SPEC_ID_FIXED_SIZE + index * 4;
            *entry = (u16_at(data, at).ok_or(not)?, u16_at(data, at + 2).ok_or(not)?);
        }
        if list[..count].iter().any(|&(id, size)| id == ALG_SHA256 && size != 32) {
            return Err(not);
        }
        Ok((Sizes { list, count }, end))
    }

    /// The digest size of the algorithm `id`.
    fn size_of(&self, id: u16) -> Option<usize> {
        self.list[..self.count]
            .iter()
            .find(|(named, _)| *named == id)
            .map(|&(_, size)| usize::from(size))
    }

    /// The length of the event that `first` gives the first bytes of:
    /// `first(n)` is the event's first `n` bytes, or fewer where there are no
    /// more. It is asked only for bytes that belong to the event, so that the
    /// event may lie in memory whose end is not known, as in the firmware's
    /// final events table. None for an event that is not whole or damaged.
    pub fn event_len<'m>(&self, first: impl Fn(usize) -> &'m [u8]) -> Option<usize> {
        self.spans(first).ok().map(|spans| spans.end)
    }

    fn spans<'m>(&self, first: impl Fn(usize) -> &'m [u8]) -> Result<Spans, Fault> {
        let word = |at: usize| u32_at(first(at + 4), at).ok_or(Fault::Short);
        let count = word(8)? as usize;
        if count > self.count {
            return Err(Fault::Bad);
        }
        let digests = 12;
        let mut at = digests;
        for _ in 0..count {
            let id = u16_at(first(at + 2), at).ok_or(Fault::Short)?;
            at += 2 + self.size_of(id).ok_or(Fault::Bad)?;
        }
        let size = word(at)? as usize;
        if size > MAX_EVENT_DATA {
            return Err(Fault::Bad);
        }
        let data = at + 4;
        let end = data + size;
        if first(end).len() < end {
            return Err(Fault::Short);
        }
        Ok(Spans { digests, count, data, end })
    }

    /// The event that `bytes` starts with, and its length.
    fn event<'a>(&self, bytes: &'a [u8]) -> Result<(Event<'a>, usize), Fault> {
        let spans = self.spans(|n| &bytes[..n.min(bytes.len())])?;
        let (Some(pcr), Some(kind)) = (u32_at(bytes, 0), u32_at(bytes, 4)) else {
            return Err(Fault::Short);
        };
        let mut digests = Vec::new();
        let mut at = spans.digests;
        for _ in 0..spans.count {
            let id = u16_at(bytes, at).ok_or(Fault::Short)?;
            let size = self.size_of(id).ok_or(Fault::Bad)?;
            if id == ALG_SHA256 {
                digests.push((Algorithm::Sha256, &bytes[at + 2..at + 2 + size]));
            }
            at += 2 + size;
        }
        let event = Event { pcr, kind, digests, data: &bytes[spans.data..spans.end] };
        Ok((event, spans.end))
    }
}

/// What keeps an event from being read.
#[derive(Clone, Copy)]
enum Fault {
    Short,
    Bad,
}

/// A log read whole.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Log<'a> {
    events: Vec<Event<'a>>,
}

impl<'a> Log<'a> {
    /// Reads `bytes`: the header, then events to the last byte.
    ///
    /// # Errors
    ///
    /// [`Error`] for the first thing that does not hold together.
    pub fn parse(bytes: &'a [u8]) -> Result<Log<'a>, Error> {
        let (sizes, mut at) = Sizes::of(bytes)?;
        let mut events = Vec::new();
        while at < bytes.len() {
            let (event, length) = sizes.event(&bytes[at..]).map_err(|fault| match fault {
                Fault::Short => Error::CutShort(at),
                Fault::Bad => Error::Damaged(at),
            })?;
            events.push(event);
            at += length;
        }
        Ok(Log { events })
    }

    /// The events after the header, in the order they were measured.
    pub fn events(&self) -> core::slice::Iter<'_, Event<'a>> {
        self.events.iter()
    }

    /// The value the register `pcr` has in the bank `algorithm` if the TPM
    /// was extended with what the log says and nothing else. `substitute`
    /// may give another digest to extend in place of one of the log's, which
    /// is how a register is predicted for a file that is about to change.
    pub fn replay(
        &self,
        pcr: u32,
        algorithm: Algorithm,
        substitute: &dyn Fn(&[u8; 32]) -> Option<[u8; 32]>,
    ) -> [u8; 32] {
        let mut value = [0; 32];
        // A TPM started from locality 3 or 4 starts PCR 0 at that number
        // (PC Client Platform Firmware Profile, 2.2.2).
        if pcr == 0
            && let Some(locality @ (3 | 4)) = self.events().find_map(Event::startup_locality)
        {
            value[31] = locality;
        }
        for event in self.events().filter(|event| event.pcr == pcr && event.kind != EV_NO_ACTION) {
            if let Some(digest) = event.digest(algorithm) {
                value = extend(&value, &substitute(digest).unwrap_or(*digest));
            }
        }
        value
    }
}

/// A register's value after it is extended with `digest`.
pub fn extend(value: &[u8; 32], digest: &[u8; 32]) -> [u8; 32] {
    let mut sha256 = Sha256::default();
    sha256.update(value);
    sha256.update(digest);
    sha256.finish()
}

/// Appends to the log in `room[..filled]` the events of the firmware's final
/// events table that are not in it yet: `entries` are the table's events,
/// one each, and the first `skip` of them were in the table when the log was
/// copied. Returns the log's new length. An event that does not fit ends the
/// copy, so that the log never has a gap.
pub fn after<'t>(
    room: &mut [u8],
    mut filled: usize,
    entries: impl Iterator<Item = &'t [u8]>,
    skip: usize,
) -> usize {
    for entry in entries.skip(skip) {
        let Some(into) = room.get_mut(filled..filled + entry.len()) else {
            break;
        };
        into.copy_from_slice(entry);
        filled += entry.len();
    }
    filled
}

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    bytes.get(at..at + 2)?.try_into().ok().map(u16::from_le_bytes)
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    bytes.get(at..at + 4)?.try_into().ok().map(u32::from_le_bytes)
}

#[cfg(test)]
mod tests;
