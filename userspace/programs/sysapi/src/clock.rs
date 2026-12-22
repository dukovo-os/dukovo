// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Waiting for a moment of the wall clock, as a descriptor to poll
//! (timerfd(2)). A wait that counts time from now misses what this one
//! hears of: the clock being set, and the time the machine slept.

use std::io;
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, FromRawFd, OwnedFd};
use std::ptr;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::checked;
use crate::fd::read;

/// The C library's `struct itimerspec`.
#[repr(C)]
struct Timed {
    interval: libc::timespec,
    value: libc::timespec,
}

// SAFETY: these are the C library's functions as sys/timerfd.h declares
// them, in glibc and in mlibc alike; the libc crate names them only for
// Linux.
unsafe extern "C" {
    fn timerfd_create(clock: libc::c_int, flags: libc::c_int) -> libc::c_int;
    fn timerfd_settime(
        fd: libc::c_int,
        flags: libc::c_int,
        new: *const Timed,
        old: *mut Timed,
    ) -> libc::c_int;
}

/// sys/timerfd.h's flags: the time is a time of day, and setting the
/// clock ends the wait.
const TFD_TIMER_ABSTIME: libc::c_int = 1;
const TFD_TIMER_CANCEL_ON_SET: libc::c_int = 2;

/// A moment of the wall clock to wait for: readable once it has come, or
/// once the clock was set.
#[derive(Debug)]
pub struct Alarm {
    fd: OwnedFd,
}

/// What an [`Alarm`] has to say.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rang {
    /// Nothing yet.
    No,
    /// Its moment came.
    Due,
    /// The clock was set since [`Alarm::set`]. The alarm needs its moment
    /// again.
    ClockSet,
}

impl Alarm {
    /// An alarm with no moment yet.
    ///
    /// # Errors
    ///
    /// When no descriptor is free, or the system has no timer files.
    pub fn new() -> io::Result<Alarm> {
        let flags = libc::O_CLOEXEC | libc::O_NONBLOCK;
        // SAFETY: timerfd_create takes numbers. Its TFD_CLOEXEC and
        // TFD_NONBLOCK are the flags of open(2).
        let fd = checked(unsafe { timerfd_create(libc::CLOCK_REALTIME, flags) })?;
        // SAFETY: the descriptor is new, and nothing else holds it.
        Ok(Alarm { fd: unsafe { OwnedFd::from_raw_fd(fd) } })
    }

    /// Waits for `moment`, in place of the one before. Returns whether
    /// the clock was set since that one, which the next
    /// [`Alarm::heard`] then does not say again.
    ///
    /// # Errors
    ///
    /// What timerfd_settime(2) fails with.
    pub fn set(&self, moment: SystemTime) -> io::Result<bool> {
        // A moment before 1970, or at its first instant, has passed; a
        // value of zero would turn the timer off.
        let since = moment.duration_since(UNIX_EPOCH).unwrap_or_default();
        let value = libc::timespec {
            tv_sec: libc::time_t::try_from(since.as_secs()).unwrap_or(libc::time_t::MAX),
            tv_nsec: libc::c_long::from(
                since.subsec_nanos().max(u32::from(since.is_zero())).cast_signed(),
            ),
        };
        let timed = Timed { interval: libc::timespec { tv_sec: 0, tv_nsec: 0 }, value };
        let flags = TFD_TIMER_ABSTIME | TFD_TIMER_CANCEL_ON_SET;
        // SAFETY: `timed` is valid for the call, which reads it, and a null
        // old time is not written.
        let done = unsafe {
            timerfd_settime(self.fd.as_raw_fd(), flags, &raw const timed, ptr::null_mut())
        };
        match checked(done) {
            Ok(_) => Ok(false),
            // Set all the same.
            Err(error) if error.raw_os_error() == Some(libc::ECANCELED) => Ok(true),
            Err(error) => Err(error),
        }
    }

    /// What the alarm has to say since it was last asked. Never waits.
    ///
    /// # Errors
    ///
    /// What read(2) fails with.
    pub fn heard(&self) -> io::Result<Rang> {
        let mut count = [0; 8];
        match read(self.fd.as_fd(), &mut count) {
            Ok(_) => Ok(Rang::Due),
            Err(error) if error.raw_os_error() == Some(libc::ECANCELED) => Ok(Rang::ClockSet),
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                ) =>
            {
                Ok(Rang::No)
            }
            Err(error) => Err(error),
        }
    }
}

impl AsFd for Alarm {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.fd.as_fd()
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::poll::wait_readable;

    #[test]
    fn an_alarm_rings_once_at_its_moment() {
        let alarm = Alarm::new().unwrap();
        assert_eq!(alarm.heard().unwrap(), Rang::No);
        let moment = SystemTime::now() + Duration::from_millis(30);
        assert!(!alarm.set(moment).unwrap());
        assert_eq!(alarm.heard().unwrap(), Rang::No);
        assert!(wait_readable(&alarm, Duration::from_secs(10)).unwrap());
        assert_eq!(alarm.heard().unwrap(), Rang::Due);
        assert!(SystemTime::now() >= moment);
        assert_eq!(alarm.heard().unwrap(), Rang::No);
    }

    #[test]
    fn a_moment_that_has_passed_rings_at_once() {
        let alarm = Alarm::new().unwrap();
        for moment in [UNIX_EPOCH, UNIX_EPOCH - Duration::from_secs(9), SystemTime::now()] {
            alarm.set(moment).unwrap();
            assert!(wait_readable(&alarm, Duration::from_secs(10)).unwrap(), "{moment:?}");
            assert_eq!(alarm.heard().unwrap(), Rang::Due, "{moment:?}");
        }
    }

    #[test]
    fn another_moment_takes_the_place_of_the_last() {
        let alarm = Alarm::new().unwrap();
        alarm.set(SystemTime::now()).unwrap();
        alarm.set(SystemTime::now() + Duration::from_secs(3600)).unwrap();
        assert_eq!(alarm.heard().unwrap(), Rang::No);
    }
}
