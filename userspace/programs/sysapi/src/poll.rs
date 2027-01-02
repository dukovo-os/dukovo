// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Waiting for descriptors, as poll(2) does: for any of several to be
//! ready, or for one to be readable within a time. [`poll_until`] waits to
//! a deadline to the nanosecond, as ppoll(2) does, for a loop whose timers
//! must not wake up to a millisecond late.

use std::io;
use std::marker::PhantomData;
use std::os::fd::{AsFd, AsRawFd, BorrowedFd};
use std::ptr;
use std::time::{Duration, Instant};

use crate::checked;

// SAFETY: this is the C library's function as poll.h declares it, in
// glibc and in mlibc alike; the libc crate names it only for Linux.
unsafe extern "C" {
    fn ppoll(
        fds: *mut libc::pollfd,
        count: libc::nfds_t,
        timeout: *const libc::timespec,
        mask: *const libc::sigset_t,
    ) -> libc::c_int;
}

/// A descriptor to wait for, and what it is waited for: `libc::pollfd`,
/// holding a borrow of the descriptor so that it stays open while it is
/// waited for.
#[repr(transparent)]
pub struct PollFd<'fd> {
    raw: libc::pollfd,
    fd: PhantomData<BorrowedFd<'fd>>,
}

impl<'fd> PollFd<'fd> {
    /// Waits for `fd` to have `events` (`POLLIN`, `POLLOUT` or both).
    #[must_use]
    pub fn new(fd: BorrowedFd<'fd>, events: i16) -> Self {
        PollFd { raw: libc::pollfd { fd: fd.as_raw_fd(), events, revents: 0 }, fd: PhantomData }
    }

    /// Waits for `fd`, if there is one, to have `events`; with none, keeps
    /// its place in the list, which poll passes over, its
    /// [`revents`](PollFd::revents) left 0.
    #[must_use]
    pub fn optional(fd: Option<BorrowedFd<'fd>>, events: i16) -> Self {
        let raw = fd.map_or(-1, |fd| fd.as_raw_fd());
        PollFd { raw: libc::pollfd { fd: raw, events, revents: 0 }, fd: PhantomData }
    }

    /// What the descriptor had when [`poll`] returned: the events it was
    /// waited for that came, and `POLLHUP`, `POLLERR` or `POLLNVAL`,
    /// which come unasked.
    #[must_use]
    pub fn revents(&self) -> i16 {
        self.raw.revents
    }
}

/// Waits until any of `fds` is ready or `timeout` passes (none waits for
/// as long as it takes), and returns how many are ready, each with its
/// [`PollFd::revents`] set. The timeout is rounded up to a whole
/// millisecond, so that a wait for less than one waits rather than
/// returning at once.
///
/// # Errors
///
/// EINTR when a signal came first, which a caller that waits for one
/// checks for; EINVAL for more descriptors than the process may hold.
pub fn poll(fds: &mut [PollFd<'_>], timeout: Option<Duration>) -> io::Result<usize> {
    let timeout = timeout.map_or(-1, |timeout| {
        let ms = timeout.as_nanos().div_ceil(1_000_000);
        libc::c_int::try_from(ms).unwrap_or(libc::c_int::MAX)
    });
    let count = libc::nfds_t::try_from(fds.len())
        .map_err(|_| io::Error::from_raw_os_error(libc::EINVAL))?;
    // SAFETY: PollFd is a transparent pollfd, so the slice is `count`
    // pollfds, whose `revents` poll writes; each descriptor is borrowed
    // for the slice's life, so it is open.
    let ready = checked(unsafe { libc::poll(fds.as_mut_ptr().cast(), count, timeout) })?;
    // The count of a call that did not fail is never negative.
    Ok(ready as usize)
}

/// Waits until any of `fds` is ready or `deadline` passes on the monotonic
/// clock (none waits for as long as it takes), and returns how many are
/// ready, as [`poll`] does. The time left is counted to the nanosecond,
/// which the kernel keeps, so a timer at the deadline is neither early nor
/// a millisecond late; a deadline that has passed only looks at what is
/// ready.
///
/// # Errors
///
/// As [`poll`].
pub fn poll_until(fds: &mut [PollFd<'_>], deadline: Option<Instant>) -> io::Result<usize> {
    let timeout = deadline.map(|deadline| {
        let left = deadline.saturating_duration_since(Instant::now());
        libc::timespec {
            tv_sec: libc::time_t::try_from(left.as_secs()).unwrap_or(libc::time_t::MAX),
            tv_nsec: i64::from(left.subsec_nanos()),
        }
    });
    let count = libc::nfds_t::try_from(fds.len())
        .map_err(|_| io::Error::from_raw_os_error(libc::EINVAL))?;
    let timeout = timeout.as_ref().map_or(ptr::null(), ptr::from_ref);
    // SAFETY: PollFd is a transparent pollfd, so the slice is `count`
    // pollfds, whose `revents` ppoll writes; each descriptor is borrowed
    // for the slice's life, so it is open. The timeout lives until the
    // call returns, and no mask leaves the thread's own in place.
    let ready = checked(unsafe { ppoll(fds.as_mut_ptr().cast(), count, timeout, ptr::null()) })?;
    // The count of a call that did not fail is never negative.
    Ok(ready as usize)
}

/// Waits as [`poll`] does, and lets `signal`, which the caller has blocked
/// ([`signal::block`](crate::signal::block)), in for as long as it waits: one
/// that came since it was blocked, or comes, ends the wait. So a caller that
/// looks at what the signal told of, and then waits, misses none that comes
/// between the two.
///
/// # Errors
///
/// As [`poll`]; EINVAL for a `signal` that is none.
pub fn poll_letting_in(
    fds: &mut [PollFd<'_>],
    timeout: Option<Duration>,
    signal: libc::c_int,
) -> io::Result<usize> {
    let mask = crate::signal::mask_without(signal)?;
    let timeout = timeout.map(|timeout| libc::timespec {
        tv_sec: libc::time_t::try_from(timeout.as_secs()).unwrap_or(libc::time_t::MAX),
        tv_nsec: i64::from(timeout.subsec_nanos()),
    });
    let count = libc::nfds_t::try_from(fds.len())
        .map_err(|_| io::Error::from_raw_os_error(libc::EINVAL))?;
    let timeout = timeout.as_ref().map_or(ptr::null(), ptr::from_ref);
    // SAFETY: PollFd is a transparent pollfd, so the slice is `count`
    // pollfds, whose `revents` ppoll writes; each descriptor is borrowed
    // for the slice's life, so it is open. The timeout and the mask live
    // until the call returns.
    let ready =
        checked(unsafe { ppoll(fds.as_mut_ptr().cast(), count, timeout, &raw const mask) })?;
    // The count of a call that did not fail is never negative.
    Ok(ready as usize)
}

/// Whether `fd` has something to read, or its other end closed, within
/// `timeout`. A signal that interrupts the wait does not end it early.
///
/// # Errors
///
/// What [`poll`] fails with, but EINTR.
pub fn wait_readable(fd: impl AsFd, timeout: Duration) -> io::Result<bool> {
    let deadline = std::time::Instant::now() + timeout;
    loop {
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        let mut fds = [PollFd::new(fd.as_fd(), libc::POLLIN)];
        match poll(&mut fds, Some(left)) {
            Ok(ready) => return Ok(ready > 0),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::os::fd::AsFd;
    use std::time::{Duration, Instant};

    use super::{PollFd, poll, poll_until, wait_readable};
    use crate::fd;

    #[test]
    fn a_signal_that_came_before_the_wait_ends_it() {
        static CAUGHT: crate::signal::Caught = crate::signal::Caught::new();
        // A signal that no other test uses.
        let signal = libc::SIGVTALRM;
        crate::signal::catch(signal, &CAUGHT, 0).unwrap();
        crate::signal::block(&[signal]).unwrap();
        crate::signal::raise(signal).unwrap();
        assert!(!CAUGHT.is_set());
        let ended = super::poll_letting_in(&mut [], Some(Duration::from_secs(20)), signal);
        assert_eq!(ended.unwrap_err().kind(), std::io::ErrorKind::Interrupted);
        assert!(CAUGHT.take());
        // With none, the time passes.
        let short = Some(Duration::from_millis(5));
        assert_eq!(super::poll_letting_in(&mut [], short, signal).unwrap(), 0);
        crate::signal::unblock(&[signal]).unwrap();
    }

    #[test]
    fn a_pipe_with_bytes_is_readable_and_an_empty_one_is_not() {
        let (from, to) = fd::pipe().unwrap();
        let started = Instant::now();
        assert!(!wait_readable(&from, Duration::from_millis(20)).unwrap());
        assert!(started.elapsed() >= Duration::from_millis(20));
        fd::write(&to, b"x").unwrap();
        assert!(wait_readable(&from, Duration::from_secs(5)).unwrap());
    }

    #[test]
    fn each_descriptor_says_what_it_had() {
        let (from, to) = fd::pipe().unwrap();
        let (quiet, _quiet_to) = fd::pipe().unwrap();
        drop(to);
        let mut fds = [
            PollFd::new(quiet.as_fd(), libc::POLLIN),
            PollFd::optional(None, libc::POLLIN),
            PollFd::optional(Some(from.as_fd()), libc::POLLIN),
        ];
        // Another test's fork can hold a copy of the write end until its
        // child execs or exits, so the hang-up is waited for, not taken
        // as already there; the quiet pipe never ends the wait.
        assert_eq!(poll(&mut fds, Some(Duration::from_secs(5))).unwrap(), 1);
        assert_eq!(fds[0].revents(), 0);
        assert_eq!(fds[1].revents(), 0, "an entry with no descriptor is passed over");
        assert_ne!(fds[2].revents() & libc::POLLHUP, 0, "the write end is closed");
    }

    #[test]
    fn a_wait_until_a_deadline_ends_at_it_to_less_than_a_millisecond() {
        let (quiet, _quiet_to) = fd::pipe().unwrap();
        let started = Instant::now();
        // Fifty waits of 50 microseconds each: counted in whole
        // milliseconds they would take at least 50 ms.
        for _ in 0..50 {
            let deadline = Instant::now() + Duration::from_micros(50);
            let mut fds = [PollFd::new(quiet.as_fd(), libc::POLLIN)];
            assert_eq!(poll_until(&mut fds, Some(deadline)).unwrap(), 0);
            assert!(Instant::now() >= deadline, "a wait never ends before its deadline");
        }
        assert!(started.elapsed() < Duration::from_millis(40), "took {:?}", started.elapsed());
    }

    #[test]
    fn a_deadline_that_passed_only_looks() {
        let (from, to) = fd::pipe().unwrap();
        let mut fds = [PollFd::new(from.as_fd(), libc::POLLIN)];
        assert_eq!(poll_until(&mut fds, Some(Instant::now())).unwrap(), 0);
        fd::write(&to, b"x").unwrap();
        let mut fds = [PollFd::new(from.as_fd(), libc::POLLIN)];
        let long_ago = Instant::now().checked_sub(Duration::from_secs(1));
        assert_eq!(poll_until(&mut fds, long_ago).unwrap(), 1);
        assert_ne!(fds[0].revents() & libc::POLLIN, 0);
    }
}
