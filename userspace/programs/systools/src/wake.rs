// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A daemon's wait for its signals: a pipe the signal handler writes to,
//! so that a daemon with nothing to do waits in poll(2) for as long as it
//! takes, in place of a short sleep between looks at a flag (ADR 0820).
//!
//! A flag alone cannot be waited for: a signal that comes between the
//! look at the flag and the wait is lost until the wait ends, which is
//! why a daemon that only has flags sleeps a short time, again and again.
//! A byte in a pipe stays there, so the wait that follows ends at once.
//! The order that loses nothing is the one [`Wake::wait`] keeps: wait,
//! then empty the pipe, then look at the flags. A wait that a signal
//! interrupts fails once the handler has written its byte, so the pipe is
//! emptied after that wait too: a byte left there would end the next wait
//! with nothing to do.
//!
//! Another thread wakes the waiter the same way, through a [`Poke`].

use std::io;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::time::{Duration, Instant};

use sysapi::fd;
use sysapi::poll::{self, PollFd};
use sysapi::signal::Caught;

/// The byte a [`Poke`] writes: no signal's number, which is what the
/// handler writes.
const POKED: u8 = 0;

/// The pipe a daemon's signals, and its other threads, wake it through.
pub struct Wake {
    read: OwnedFd,
    write: OwnedFd,
}

/// The other end of a [`Wake`], for a thread that has something for the
/// waiter.
pub struct Poke {
    write: OwnedFd,
}

impl Wake {
    /// A pipe that nothing wakes through yet.
    ///
    /// # Errors
    ///
    /// When the process may hold no more descriptors.
    pub fn new() -> io::Result<Self> {
        let (read, write) = fd::pipe()?;
        // A full pipe wakes the waiter already, so neither the handler nor
        // a poke waits for room; and the waiter empties the pipe until it
        // would block.
        fd::set_nonblocking(&read, true)?;
        fd::set_nonblocking(&write, true)?;
        Ok(Wake { read, write })
    }

    /// A pipe each of `signals` wakes through.
    ///
    /// # Errors
    ///
    /// As [`Wake::new`] and [`Wake::on`].
    pub fn on_each(signals: &[&'static Caught]) -> io::Result<Self> {
        let wake = Wake::new()?;
        for caught in signals {
            wake.on(caught)?;
        }
        Ok(wake)
    }

    /// Has the arrival of `caught`'s signal end the wait.
    ///
    /// # Errors
    ///
    /// `ErrorKind::AlreadyExists` when the signal wakes through a pipe
    /// already, and when the process may hold no more descriptors.
    pub fn on(&self, caught: &'static Caught) -> io::Result<()> {
        caught.wake_through(self.write.try_clone()?)
    }

    /// A way for another thread to end the wait.
    ///
    /// # Errors
    ///
    /// When the process may hold no more descriptors.
    pub fn poke(&self) -> io::Result<Poke> {
        Ok(Poke { write: self.write.try_clone()? })
    }

    /// The end to wait on, for a loop that waits for other descriptors
    /// too; it calls [`Wake::after`] with what its wait gave.
    pub fn fd(&self) -> BorrowedFd<'_> {
        self.read.as_fd()
    }

    /// What follows a wait of the caller's own on [`Wake::fd`], which gave
    /// `polled` and found `events` on the pipe: empties the pipe if it was
    /// readable, and if a signal interrupted the wait, as its handler
    /// wrote its byte before the wait failed, which would end the next
    /// wait for nothing. Whether the pipe held a byte. The caller looks at
    /// its flags after this, never before: a signal that comes once the
    /// pipe is empty ends the next wait, and one that came before has set
    /// its flag.
    pub fn after(&self, polled: &io::Result<usize>, events: i16) -> bool {
        (events != 0 || interrupted(polled)) && self.clear()
    }

    /// Empties the pipe; whether it held a byte.
    fn clear(&self) -> bool {
        let mut bytes = [0u8; 64];
        let mut held = false;
        while fd::read(&self.read, &mut bytes).is_ok_and(|read| read > 0) {
            held = true;
        }
        held
    }

    /// Waits until a signal comes, a thread pokes, or `time` passes (none
    /// waits for as long as it takes); whether it was woken. The caller
    /// looks at its flags afterwards either way.
    pub fn wait(&self, time: Option<Duration>) -> bool {
        // A time past the clock's end is none.
        let until = time.and_then(|time| Instant::now().checked_add(time));
        loop {
            let left = until.map(|until| until.saturating_duration_since(Instant::now()));
            let mut fds = [PollFd::new(self.fd(), libc::POLLIN)];
            let polled = poll::poll(&mut fds, left);
            if self.after(&polled, fds[0].revents()) {
                return true;
            }
            // A signal that wakes through no pipe interrupted the wait,
            // which goes on for the time that is left; any other failure
            // is as a time that passed.
            if !interrupted(&polled) {
                return false;
            }
        }
    }
}

/// Whether a signal interrupted the wait that gave `polled`.
fn interrupted(polled: &io::Result<usize>) -> bool {
    polled.as_ref().is_err_and(|error| error.kind() == io::ErrorKind::Interrupted)
}

impl Poke {
    /// Ends the waiter's wait, or the next one if it is not waiting.
    pub fn wake(&self) {
        // A full pipe wakes the waiter already, and a waiter that is gone
        // needs no waking.
        let _ = fd::write(&self.write, &[POKED]);
    }
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::thread;
    use std::time::{Duration, Instant};

    use sysapi::signal::{self, Caught};

    use super::Wake;

    /// Long enough that a wait which ends early was woken, not timed out.
    const LONG: Duration = Duration::from_secs(30);

    #[test]
    fn a_wait_with_nothing_to_wake_it_lasts_its_time() {
        let wake = Wake::new().unwrap();
        let started = Instant::now();
        assert!(!wake.wait(Some(Duration::from_millis(20))));
        assert!(started.elapsed() >= Duration::from_millis(20));
    }

    #[test]
    fn a_poke_before_the_wait_ends_it_at_once() {
        let wake = Wake::new().unwrap();
        wake.poke().unwrap().wake();
        let started = Instant::now();
        assert!(wake.wait(Some(LONG)));
        assert!(started.elapsed() < LONG);
    }

    #[test]
    fn a_poke_from_another_thread_ends_a_wait_with_no_time() {
        let wake = Wake::new().unwrap();
        let poke = wake.poke().unwrap();
        let poker = thread::spawn(move || {
            thread::sleep(Duration::from_millis(20));
            poke.wake();
        });
        assert!(wake.wait(None));
        poker.join().unwrap();
    }

    #[test]
    fn many_pokes_are_one_wake() {
        let wake = Wake::new().unwrap();
        let poke = wake.poke().unwrap();
        for _ in 0..1000 {
            poke.wake();
        }
        assert!(wake.wait(Some(LONG)));
        assert!(!wake.wait(Some(Duration::from_millis(1))));
    }

    #[test]
    fn more_pokes_than_the_pipe_holds_neither_block_nor_are_lost() {
        let wake = Wake::new().unwrap();
        let poke = wake.poke().unwrap();
        // A pipe holds 64 KiB at most.
        for _ in 0..100_000 {
            poke.wake();
        }
        assert!(wake.wait(Some(LONG)));
        assert!(!wake.wait(Some(Duration::from_millis(1))));
    }

    #[test]
    fn a_signal_that_came_before_the_wait_ends_it_with_its_flag_set() {
        static CAUGHT: Caught = Caught::new();
        let wake = Wake::on_each(&[&CAUGHT]).unwrap();
        signal::catch(libc::SIGUSR2, &CAUGHT, 0).unwrap();
        signal::raise(libc::SIGUSR2).unwrap();
        assert!(wake.wait(Some(LONG)));
        assert!(CAUGHT.take());
    }

    #[test]
    fn a_wait_a_signal_interrupted_leaves_no_byte_for_the_next() {
        let wake = Wake::new().unwrap();
        // The handler writes its byte, then the wait it interrupted fails.
        wake.poke().unwrap().wake();
        let polled = Err(io::ErrorKind::Interrupted.into());
        assert!(wake.after(&polled, 0));
        assert!(!wake.wait(Some(Duration::from_millis(1))));
        // A signal that wakes through no pipe wrote nothing.
        assert!(!wake.after(&polled, 0));
    }

    #[test]
    fn a_wait_whose_time_passed_reads_nothing_from_the_pipe() {
        let wake = Wake::new().unwrap();
        wake.poke().unwrap().wake();
        assert!(!wake.after(&Ok(0), 0));
        assert!(wake.wait(Some(LONG)));
    }
}
