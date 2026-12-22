// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The tests a disk runs of itself (ADR 0671): [`scsi`] starts, follows and
//! aborts those of a SCSI or SAS disk, with SEND DIAGNOSTIC, and [`ata`]
//! those of a SATA disk, with SMART EXECUTE OFF-LINE IMMEDIATE. Both run in
//! the background, while the disk is used, and end in a log the disk keeps.
//!
//! As in [`crate::health`], nothing here sends a command: each is given a
//! function that does, so a SATA port, a SCSI layer and a RAID controller's
//! pass-through frames use the same code.

use crate::health::{Failed, Fetch, Query, SELF_TEST_RESULTS, SMART_READ_DATA, ask, log_page};
use crate::mode_page;

/// SEND DIAGNOSTIC's self-test code for a short test in the background.
pub const SHORT: u8 = 0b001;
/// The same for an extended test, which reads every block.
pub const EXTENDED: u8 = 0b010;
/// The same to abort the test that runs in the background.
pub const ABORT: u8 = 0b100;

/// SMART EXECUTE OFF-LINE IMMEDIATE's feature code: starts or aborts the
/// routine named in the LBA low register, and has no data.
pub const SMART_EXECUTE_OFFLINE: u8 = 0xd4;
/// SMART READ LOG's feature code: 512 bytes of the log named in the LBA
/// low register.
pub const SMART_READ_LOG: u8 = 0xd5;
/// The SMART self-test log's address.
pub const SMART_SELF_TEST_LOG: u8 = 0x06;

/// The bytes of a log: what `SELF_TEST` hands to a program
/// (radix-block(2)).
pub const LOG: usize = 512;

/// The control mode page, whose bytes 10 and 11 are the seconds an extended
/// test takes (SPC-6, 7.5.10).
const CONTROL_PAGE: u8 = 0x0a;
/// The extended INQUIRY data page, whose bytes 10 and 11 are the minutes it
/// takes, for a disk that needs more seconds than the mode page can say
/// (SPC-6, 7.7.7).
const EXTENDED_INQUIRY: u8 = 0x86;
/// The most minutes a SCSI disk's short test takes (SPC-6, 5.14.2).
const SCSI_SHORT_MINUTES: u16 = 2;

/// What to do before saying how a disk's self-test goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Test {
    /// Nothing.
    Status,
    /// Start the short test.
    Short,
    /// Start the extended test.
    Extended,
    /// Abort the test that runs.
    Abort,
}

/// How a disk's self-test goes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct State {
    /// Whether one runs now.
    pub running: bool,
    /// How much of it is left, in percent; 0 when none runs.
    pub percent_left: u8,
    /// How long the disk says the short and the extended take, in minutes;
    /// 0 where it does not say.
    pub minutes: (u16, u16),
}

/// Why a disk was not asked, or did not do, what was wanted of its
/// self-test.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// It runs none.
    None,
    /// One runs, and it takes no second one.
    Busy,
    /// It refused, or did not answer.
    Failed,
}

/// Does what `test` says to a SCSI disk reached by `fetch`, and reads how
/// it goes, with the disk's log page 0x10 in `log`: a 4-byte header and up
/// to 20 results of 20 bytes, the newest first (SPC-6, 7.3.19).
///
/// A disk that keeps no such log is taken to run no test, and is not asked
/// to start one: nobody would hear how it ended. What the disk would refuse
/// is not sent: a second test while one runs, and an abort while none does.
#[inline(never)]
pub fn scsi(fetch: &mut Fetch<'_>, test: Test, log: &mut [u8; LOG]) -> Result<State, Error> {
    let mut buffer = [0u8; 64];
    // How much is left of the test that runs, if one does. The log says so
    // with a result of 0xF, and the sense data with how far it is; a disk
    // may be late with one of the two when a test has just begun.
    let mut left = |fetch: &mut Fetch<'_>| -> Result<Option<u8>, Error> {
        let got = ask(fetch, log, Query::LogSense(SELF_TEST_RESULTS)).ok_or(Error::None)?;
        let page = log_page(&log[..got], SELF_TEST_RESULTS).ok_or(Error::None)?;
        let listed = page.get(8).is_some_and(|result| result & 0xf == 0xf);
        let left = ask(fetch, &mut buffer[..18], Query::RequestSense)
            .and_then(|got| percent_left(&buffer[..got]));
        Ok(left.or(listed.then_some(100)))
    };
    let mut now = left(fetch)?;
    let code = match test {
        Test::Short | Test::Extended if now.is_some() => return Err(Error::Busy),
        Test::Short => Some(SHORT),
        Test::Extended => Some(EXTENDED),
        Test::Abort => now.is_some().then_some(ABORT),
        Test::Status => None,
    };
    if let Some(code) = code {
        fetch(Query::Diagnose(code), &mut []).map_err(|Failed| Error::Failed)?;
        now = left(fetch)?;
    }
    Ok(State {
        running: now.is_some(),
        percent_left: now.unwrap_or(0),
        minutes: (SCSI_SHORT_MINUTES, extended_minutes(fetch, &mut buffer).unwrap_or(0)),
    })
}

/// How much of a self-test is left, from the sense data `bytes` in fixed
/// format: NOT READY, SELF-TEST IN PROGRESS (04h/09h) with a progress
/// indication, which counts up to 65,536. `None` if they say another thing.
fn percent_left(bytes: &[u8]) -> Option<u8> {
    let fixed = bytes.len() >= 18 && matches!(bytes[0] & 0x7f, 0x70 | 0x71);
    if !fixed || (bytes[12], bytes[13]) != (0x04, 0x09) || bytes[15] & 0x80 == 0 {
        return None;
    }
    let done = u32::from(u16::from_be_bytes([bytes[16], bytes[17]])) * 100 / 65_536;
    u8::try_from(100 - done).ok()
}

/// How many minutes the disk says its extended test takes, rounded up.
fn extended_minutes(fetch: &mut Fetch<'_>, buffer: &mut [u8; 64]) -> Option<u16> {
    let number =
        |page: &[u8]| page.get(10..12).map(|bytes| u16::from_be_bytes([bytes[0], bytes[1]]));
    let got = ask(fetch, buffer, Query::ModeSense(CONTROL_PAGE))?;
    let seconds = number(mode_page(&buffer[..got], CONTROL_PAGE)?)?;
    if seconds != u16::MAX {
        return Some(seconds.div_ceil(60));
    }
    // 65,535 seconds or more: the other page may say how many more.
    let got = ask(fetch, buffer, Query::ProductData(EXTENDED_INQUIRY));
    let page = &buffer[..got.unwrap_or(0)];
    let minutes = number(page).filter(|&n| n != 0 && page[1] == EXTENDED_INQUIRY);
    Some(minutes.unwrap_or(seconds.div_ceil(60)))
}

/// What sends a SATA disk the SMART command with a feature code and a value
/// for the LBA low register, for [`ata`]: 512 bytes into the buffer, or, if
/// it is empty, no data.
pub type Smart<'a> = dyn FnMut(u8, u8, &mut [u8]) -> Result<(), Failed> + 'a;

/// Does what `test` says to a SATA disk reached by `smart`, and reads how
/// it goes, with the disk's SMART self-test log in `log` (ATA/ATAPI-8,
/// A.12). A test started while another runs takes its place.
///
/// `known` is whether the disk is known to run self-tests, by its IDENTIFY
/// data. Its SMART data says so too, and of some disks only they do. One of
/// which neither does is not asked to start any.
#[inline(never)]
pub fn ata(
    smart: &mut Smart<'_>,
    known: bool,
    test: Test,
    log: &mut [u8; LOG],
) -> Result<State, Error> {
    /// The byte that says which off-line routines the disk has; its bits 0
    /// and 4 are EXECUTE OFF-LINE IMMEDIATE and the self-tests.
    const CAPABILITY: usize = 367;
    /// The status of the test that runs, or ran last: 0xF in the high
    /// nibble while one runs, with the tenths left in the low one.
    const STATUS: usize = 363;
    /// The minutes the short test takes, and the extended, whose byte is
    /// 0xFF if it needs the word after the next byte.
    const MINUTES: usize = 372;

    let routine = match test {
        Test::Status => None,
        Test::Short => Some(0x01),
        Test::Extended => Some(0x02),
        Test::Abort => Some(0x7f),
    };
    let mut smart = |feature, low, buffer: &mut [u8]| {
        smart(feature, low, buffer).map_err(|Failed| Error::Failed)
    };
    let mut data = [0u8; 512];
    smart(SMART_READ_DATA, 0, &mut data)?;
    if !known && data[CAPABILITY] & 0x11 != 0x11 {
        return Err(Error::None);
    }
    if let Some(routine) = routine {
        smart(SMART_EXECUTE_OFFLINE, routine, &mut [])?;
        smart(SMART_READ_DATA, 0, &mut data)?;
    }
    smart(SMART_READ_LOG, SMART_SELF_TEST_LOG, log)?;
    let (status, left) = (data[STATUS] >> 4, data[STATUS] & 0xf);
    let running = status == 0xf;
    let extended = match data[MINUTES + 1] {
        0xff => u16::from_le_bytes([data[MINUTES + 3], data[MINUTES + 4]]),
        minutes => u16::from(minutes),
    };
    Ok(State {
        running,
        percent_left: if running { left.min(10) * 10 } else { 0 },
        minutes: (u16::from(data[MINUTES]), extended),
    })
}
