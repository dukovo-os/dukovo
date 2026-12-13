// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Linux's POSIX timers: the clocks `timer_create` takes, its `struct
//! sigevent`, and the rules Linux checks them by, which the Linux table
//! applies before it calls the native methods (`radix_abi::process`'s
//! `timer_create`, `timer_set`, `timer_get` and `timer_delete`). The
//! `struct itimerspec` of `timer_settime` and `timer_gettime` is
//! `timerfd`'s ([`crate::kernel_files::itimerspec`]).
//!
//! A timer's signal needs no translation: the native SignalInfo holds the
//! timer's number, its overrun and its value where Linux's `siginfo_t` has
//! `si_timerid`, `si_overrun` and `si_value`.

use radix_abi::process::{ClockKind, TimerNotify};
use radix_abi::signal::SIGNALS;

use crate::errno::{EINVAL, EOPNOTSUPP, EPERM};
use crate::kernel_files::{
    CLOCK_BOOTTIME, CLOCK_BOOTTIME_ALARM, CLOCK_MONOTONIC, CLOCK_REALTIME, CLOCK_REALTIME_ALARM,
};
use crate::sockets::get;

/// The size of `struct sigevent`, which Linux reads whole.
pub const SIGEVENT_SIZE: usize = 64;

/// `SIGEV_SIGNAL`: the timer signals the process.
pub const SIGEV_SIGNAL: i32 = 0;
/// `SIGEV_NONE`: the timer is only read.
pub const SIGEV_NONE: i32 = 1;
/// `SIGEV_THREAD`, which a C library serves with a thread of its own: to
/// the kernel it is `SIGEV_SIGNAL`.
pub const SIGEV_THREAD: i32 = 2;
/// `SIGEV_THREAD_ID`: the timer signals one thread of the process.
pub const SIGEV_THREAD_ID: i32 = 4;

/// `CLOCK_PROCESS_CPUTIME_ID`: the caller's process's CPU time.
const CLOCK_PROCESS_CPUTIME_ID: i32 = 2;
/// The scheduler's CPU-time clock of the caller's own process, as a C
/// library passes `CLOCK_PROCESS_CPUTIME_ID` to `timer_create`: process
/// number 0, inverted, above Linux's `CPUCLOCK_SCHED` (2).
const PROCESS_CLOCK: i32 = (!0 << 3) | 2;

/// What a timer does when it expires, as its `struct sigevent` asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Event {
    /// Whom it signals, if anyone.
    pub notify: TimerNotify,
    /// Its signal, 0 for one that sends none.
    pub signal: u32,
    /// What its signal carries (`sigev_value`).
    pub value: u64,
    /// The thread it signals, as the caller numbers it, for
    /// `TimerNotify::Thread`; 0 otherwise.
    pub thread: u64,
}

/// The native clock and timer that `timer_create(clockid, sevp)` asks
/// for, `sigevent` the record at `sevp` (`None` for a null one, which asks
/// for SIGALRM to the process with the timer's number as its value).
///
/// The clocks are `CLOCK_REALTIME`, `CLOCK_MONOTONIC`, `CLOCK_BOOTTIME`,
/// and the CPU time of the caller's process, by `CLOCK_PROCESS_CPUTIME_ID`
/// or as a C library passes it; the native timers count no thread's CPU
/// time and no other process's (docs/deferred.md).
///
/// # Errors
///
/// In Linux's order: EINVAL for a clock Linux lacks or the native timers
/// do not count (a thread's CPU time, another process's, `CLOCK_TAI`),
/// EOPNOTSUPP for the raw and coarse clocks, which have no timers; EINVAL
/// for a notification other than `SIGEV_SIGNAL`,
/// `SIGEV_NONE`, `SIGEV_THREAD` and `SIGEV_THREAD_ID`, a signal of 0 or
/// past `SIGRTMAX` for one that signals, or a thread number below 1; then
/// EPERM for the two alarm clocks, which need the capability to wake the
/// machine that no process has.
pub fn timer_create(
    clockid: i32,
    sigevent: Option<&[u8; SIGEVENT_SIZE]>,
) -> Result<(ClockKind, Event), i32> {
    let clock = match clockid {
        CLOCK_REALTIME | CLOCK_REALTIME_ALARM => ClockKind::Realtime,
        CLOCK_MONOTONIC => ClockKind::Monotonic,
        CLOCK_BOOTTIME | CLOCK_BOOTTIME_ALARM => ClockKind::Boottime,
        CLOCK_PROCESS_CPUTIME_ID | PROCESS_CLOCK => ClockKind::Process,
        // CLOCK_MONOTONIC_RAW, CLOCK_REALTIME_COARSE, CLOCK_MONOTONIC_COARSE.
        4..=6 => return Err(EOPNOTSUPP),
        _ => return Err(EINVAL),
    };
    let event = match sigevent {
        Some(bytes) => read_sigevent(bytes)?,
        None => Event { notify: TimerNotify::Alarm, signal: 0, value: 0, thread: 0 },
    };
    if matches!(clockid, CLOCK_REALTIME_ALARM | CLOCK_BOOTTIME_ALARM) {
        return Err(EPERM);
    }
    Ok((clock, event))
}

/// What a `struct sigevent` asks for: `sigev_value` at 0, `sigev_signo` at
/// 8, `sigev_notify` at 12 and the thread's number at 16, as Linux's
/// `good_sigevent` checks them.
fn read_sigevent(bytes: &[u8; SIGEVENT_SIZE]) -> Result<Event, i32> {
    let value = u64::from_le_bytes(get(bytes, 0));
    let signo = i32::from_le_bytes(get(bytes, 8));
    let notify = i32::from_le_bytes(get(bytes, 12));
    let tid = i32::from_le_bytes(get(bytes, 16));
    let signal = || u32::try_from(signo).ok().filter(|signal| (1..=SIGNALS).contains(signal));
    let (notify, signal, thread) = match notify {
        SIGEV_NONE => (TimerNotify::None, 0, 0),
        SIGEV_SIGNAL | SIGEV_THREAD => (TimerNotify::Signal, signal().ok_or(EINVAL)?, 0),
        SIGEV_THREAD_ID => {
            let thread = u64::try_from(tid).ok().filter(|&tid| tid > 0).ok_or(EINVAL)?;
            (TimerNotify::Thread, signal().ok_or(EINVAL)?, thread)
        }
        _ => return Err(EINVAL),
    };
    Ok(Event { notify, signal, value, thread })
}

/// The native number of the timer a `timer_t` names, which Linux takes as
/// an `int`.
///
/// # Errors
///
/// EINVAL for a negative one, which no timer has.
pub fn timer_number(id: u64) -> Result<u32, i32> {
    u32::try_from(id as i32).map_err(|_| EINVAL)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A `struct sigevent` of `notify`, `signo`, `value` and thread `tid`.
    fn sigevent(notify: i32, signo: i32, value: u64, tid: i32) -> [u8; SIGEVENT_SIZE] {
        let mut bytes = [0u8; SIGEVENT_SIZE];
        bytes[0..8].copy_from_slice(&value.to_le_bytes());
        bytes[8..12].copy_from_slice(&signo.to_le_bytes());
        bytes[12..16].copy_from_slice(&notify.to_le_bytes());
        bytes[16..20].copy_from_slice(&tid.to_le_bytes());
        bytes
    }

    #[test]
    fn a_sigevent_is_read_at_linuxs_offsets() {
        let signal = sigevent(SIGEV_SIGNAL, 34, 0xabc, 0);
        assert_eq!(
            timer_create(CLOCK_MONOTONIC, Some(&signal)),
            Ok((
                ClockKind::Monotonic,
                Event { notify: TimerNotify::Signal, signal: 34, value: 0xabc, thread: 0 }
            ))
        );
        let thread = sigevent(SIGEV_THREAD_ID, 10, 7, 42);
        let (_, event) = timer_create(CLOCK_REALTIME, Some(&thread)).unwrap();
        assert_eq!((event.notify, event.signal, event.thread), (TimerNotify::Thread, 10, 42));
        let quiet = sigevent(SIGEV_NONE, 0, 0, 0);
        let (_, event) = timer_create(CLOCK_BOOTTIME, Some(&quiet)).unwrap();
        assert_eq!((event.notify, event.signal), (TimerNotify::None, 0));
        // To the kernel SIGEV_THREAD is SIGEV_SIGNAL.
        let helper = sigevent(SIGEV_THREAD, 64, 0, 0);
        let (_, event) = timer_create(CLOCK_REALTIME, Some(&helper)).unwrap();
        assert_eq!((event.notify, event.signal), (TimerNotify::Signal, 64));
    }

    #[test]
    fn a_null_sigevent_asks_for_sigalrm_with_the_timers_number() {
        let (clock, event) = timer_create(CLOCK_REALTIME, None).unwrap();
        assert_eq!((clock, event.notify), (ClockKind::Realtime, TimerNotify::Alarm));
    }

    #[test]
    fn the_process_cpu_clock_is_taken_by_either_name_and_the_raw_ones_have_no_timers() {
        assert_eq!(timer_create(2, None).map(|(clock, _)| clock), Ok(ClockKind::Process));
        assert_eq!(timer_create(-6, None).map(|(clock, _)| clock), Ok(ClockKind::Process));
        for raw in 4..=6 {
            assert_eq!(timer_create(raw, None), Err(EOPNOTSUPP), "{raw}");
        }
        // A thread's CPU time, by its name and as a C library passes it,
        // another process's, a kind other than the scheduler's, CLOCK_TAI
        // and a clock Linux lacks.
        for clock in [3, -2, (!5 << 3) | 2, !0 << 3, 11, 10, 12, -1] {
            assert_eq!(timer_create(clock, None), Err(EINVAL), "{clock}");
        }
    }

    #[test]
    fn a_sigevent_linux_refuses_is_einval_and_after_the_clocks() {
        for bad in [
            sigevent(SIGEV_SIGNAL, 0, 0, 0),
            sigevent(SIGEV_SIGNAL, 65, 0, 0),
            sigevent(SIGEV_SIGNAL, -1, 0, 0),
            sigevent(SIGEV_THREAD_ID, 10, 0, 0),
            sigevent(SIGEV_THREAD_ID, 10, 0, -3),
            sigevent(SIGEV_THREAD_ID, 0, 0, 42),
            sigevent(3, 10, 0, 0),
            sigevent(SIGEV_SIGNAL | 8, 10, 0, 0),
        ] {
            assert_eq!(timer_create(CLOCK_MONOTONIC, Some(&bad)), Err(EINVAL));
            assert_eq!(timer_create(5, Some(&bad)), Err(EOPNOTSUPP));
            assert_eq!(timer_create(CLOCK_BOOTTIME_ALARM, Some(&bad)), Err(EINVAL));
        }
    }

    #[test]
    fn the_alarm_clocks_are_eperm_once_the_sigevent_is_good() {
        let good = sigevent(SIGEV_SIGNAL, 14, 0, 0);
        assert_eq!(timer_create(CLOCK_REALTIME_ALARM, Some(&good)), Err(EPERM));
        assert_eq!(timer_create(CLOCK_BOOTTIME_ALARM, None), Err(EPERM));
    }

    #[test]
    fn a_timer_t_is_an_int() {
        assert_eq!(timer_number(0), Ok(0));
        assert_eq!(timer_number(255), Ok(255));
        assert_eq!(timer_number(u64::MAX), Err(EINVAL));
        assert_eq!(timer_number(0x8000_0000), Err(EINVAL));
        assert_eq!(timer_number(0x1_0000_0003), Ok(3));
    }
}
