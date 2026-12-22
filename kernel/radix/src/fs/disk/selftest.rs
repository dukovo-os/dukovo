// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The self-tests of the disks behind the block queue (ADR 0671): what
//! their controllers' [`Controller::self_test`](super::queue::Controller)
//! do. A SATA disk takes SMART commands, on a port of its own or behind a
//! SCSI layer; any other disk SEND DIAGNOSTIC. Which commands, and what the
//! answers mean, is `radix_scsi::selftest`'s; each goes through the queue,
//! by way of the page's last 2 KiB, and the disk's log is left in the
//! page's first 512 bytes.

use radix_block::{Error, Health, Page, SelfTest, SelfTestState};
use radix_scsi::health::{Failed, Query};
use radix_scsi::selftest::{self, LOG, State, Test};

use super::queue::{Controller, Disk, Op, Request};

/// Where the answers land in the page: its last 2 KiB.
const ANSWER: usize = 2048;

/// What `radix_scsi` calls `test`.
pub fn test_of(test: SelfTest) -> Test {
    match test {
        SelfTest::Status => Test::Status,
        SelfTest::Short => Test::Short,
        SelfTest::Extended => Test::Extended,
        SelfTest::Abort => Test::Abort,
    }
}

/// Runs `op` on `disk` and copies its answer to `out` from `answer`, which
/// is at `base` for the device. An empty `out` is a command with no data.
fn ask<C: Controller>(
    disk: &Disk<C>,
    op: Op,
    (base, answer): (u64, &mut [u8]),
    out: &mut [u8],
) -> Result<usize, Error> {
    let length = out.len().min(answer.len());
    let whole = [(base, length as u32)];
    let data = if length == 0 { &[][..] } else { &whole[..] };
    // A disk that refuses a question leaves the zeros.
    answer[..length].fill(0);
    radix_hw::device_barrier();
    disk.request(&Request { op, target: 0, sector: 0, data, unit: 1 })?;
    radix_hw::device_wrote(&mut answer[..length]);
    out[..length].copy_from_slice(&answer[..length]);
    Ok(length)
}

/// Does what `test` says to `disk`, a SCSI disk, or a SATA disk behind a
/// SCSI layer (`ata`), and reads how it goes, its log into `page`.
pub fn scsi<C: Controller>(
    disk: &Disk<C>,
    ata: bool,
    test: SelfTest,
    page: &mut Page,
) -> Result<SelfTestState, Error> {
    if ata {
        // Nobody read its IDENTIFY data.
        return sata(disk, false, test, page);
    }
    let base = page.phys() + ANSWER as u64;
    let (log, answer) = split(page)?;
    let mut failure = None;
    let mut fetch = |query: Query, out: &mut [u8]| {
        ask(disk, Op::Query(query), (base, &mut *answer), out).map_err(|err| {
            failure = Some(err);
            Failed
        })
    };
    let state = selftest::scsi(&mut fetch, test_of(test), log);
    finish(Health::Scsi, state, failure)
}

/// The same for `disk`, a SATA disk. `known` is whether its IDENTIFY data
/// says that it runs self-tests.
pub fn sata<C: Controller>(
    disk: &Disk<C>,
    known: bool,
    test: SelfTest,
    page: &mut Page,
) -> Result<SelfTestState, Error> {
    let base = page.phys() + ANSWER as u64;
    let (log, answer) = split(page)?;
    let mut failure = None;
    let mut smart = |feature, low, out: &mut [u8]| {
        ask(disk, Op::Smart(feature, low), (base, &mut *answer), out).map(drop).map_err(|err| {
            failure = Some(err);
            Failed
        })
    };
    let state = selftest::ata(&mut smart, known, test_of(test), log);
    finish(Health::Ata, state, failure)
}

/// The page's part for the disk's log, zeroed, and its part for answers.
fn split(page: &mut Page) -> Result<(&mut [u8; LOG], &mut [u8]), Error> {
    let (log, answer) = page.bytes_mut().split_at_mut(ANSWER);
    let log: &mut [u8; LOG] = (&mut log[..LOG]).try_into().map_err(|_| Error::Io)?;
    log.fill(0);
    Ok((log, answer))
}

/// How the disk's test goes, for the block layer; or why it cannot be told,
/// with the queue's own reason if it had one.
fn finish(
    kind: Health,
    state: Result<State, selftest::Error>,
    failure: Option<Error>,
) -> Result<SelfTestState, Error> {
    match state {
        Ok(State { running, percent_left, minutes }) => {
            Ok(SelfTestState { kind, running, percent_left, minutes })
        }
        Err(selftest::Error::None) => Err(failure.unwrap_or(Error::Unsupported)),
        Err(selftest::Error::Busy | selftest::Error::Failed) => Err(failure.unwrap_or(Error::Io)),
    }
}
