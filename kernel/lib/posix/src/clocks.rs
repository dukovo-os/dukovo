// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A number space's clocks (ADR 0956), as Linux's time namespaces give
//! them (time_namespaces(7)): CLOCK_MONOTONIC and CLOCK_BOOTTIME, with
//! their raw and coarse forms, may read a fixed distance either way from
//! the machine's, so that a container restored on another machine, or
//! after the machine started again, reads them on from where they were.
//! CLOCK_REALTIME and the CPU-time clocks are the machine's.
//!
//! [`ClockOffsets::to_process`] turns a reading of the machine's clock
//! into the process's, for every reading a process makes (a call or the
//! vDSO, which adds the same offsets from its page); and
//! [`ClockOffsets::from_process`] turns a time on the process's clock
//! into the machine's, for every deadline it gives (an absolute sleep,
//! timer or futex wait). Neither reads below 0 or past `u64::MAX`: an
//! offset that would take a clock below the machine's start reads 0, and
//! a deadline before it has passed.

use radix_abi::process::ClockKind;

/// How far a number space's clocks are from the machine's, in
/// nanoseconds: 0 and 0 for the machine's own space.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ClockOffsets {
    /// What the space adds to CLOCK_MONOTONIC, CLOCK_MONOTONIC_RAW and
    /// CLOCK_MONOTONIC_COARSE.
    pub monotonic_ns: i64,
    /// What it adds to CLOCK_BOOTTIME.
    pub boottime_ns: i64,
}

impl ClockOffsets {
    /// No offsets: the machine's clocks.
    pub const NONE: ClockOffsets = ClockOffsets { monotonic_ns: 0, boottime_ns: 0 };

    /// What the space adds to `clock`.
    pub fn of(&self, clock: ClockKind) -> i64 {
        match clock {
            ClockKind::Monotonic | ClockKind::MonotonicRaw | ClockKind::MonotonicCoarse => {
                self.monotonic_ns
            }
            ClockKind::Boottime => self.boottime_ns,
            ClockKind::Realtime
            | ClockKind::RealtimeCoarse
            | ClockKind::Process
            | ClockKind::Thread => 0,
        }
    }

    /// The reading of `clock` a process of the space makes when the
    /// machine's reads `machine_ns`.
    pub fn to_process(&self, clock: ClockKind, machine_ns: u64) -> u64 {
        moved(machine_ns, i128::from(self.of(clock)))
    }

    /// The time on the machine's `clock` when the process's reads
    /// `process_ns`: where a deadline the process gives ends.
    pub fn from_process(&self, clock: ClockKind, process_ns: u64) -> u64 {
        moved(process_ns, -i128::from(self.of(clock)))
    }
}

/// `ns` moved by `by`, held between 0 and `u64::MAX`.
fn moved(ns: u64, by: i128) -> u64 {
    let at = i128::from(ns) + by;
    u64::try_from(at.max(0)).unwrap_or(u64::MAX)
}
