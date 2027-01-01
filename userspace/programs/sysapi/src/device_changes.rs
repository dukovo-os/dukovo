// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The kernel's count of the changes to its devices,
//! `/kernel/device_changes` (radix-sysfs(5), ADR 0821), which a service
//! that keeps up with the devices waits on, in place of looking at them
//! every second or two.
//!
//! The file is readable while its count is not the one this open of it
//! read last. So a service takes [`DeviceChanges::note`] of the count,
//! looks at its devices, and waits: a change at any moment after the
//! note ends the wait, and the look that follows finds it. The count
//! says that something changed, not what: the look is what it was when a
//! timer started it.
//!
//! On a kernel without the file, a service looks every [`WITHOUT`], as
//! services did before there was one.
//!
//! The kernel counts what its power supplies do in a file of its own,
//! which [`DeviceChanges::supplies`] waits on in the same way.

use std::fs::File;
use std::io::{self, Read};
use std::os::fd::{AsFd, BorrowedFd};
use std::thread;
use std::time::{Duration, Instant};

use crate::poll::{self, PollFd};
use crate::strip_os_error;
use crate::wake::Wake;

/// The kernel's file.
pub const PATH: &str = "/kernel/device_changes";
/// The one that counts what the power supplies do.
const SUPPLIES: &str = "/kernel/supply_changes";

/// How often a service looks at its devices when the kernel has no
/// [`PATH`].
const WITHOUT: Duration = Duration::from_secs(2);

/// How often a service looks at the power supplies when the kernel has no
/// count of their changes.
const WITHOUT_SUPPLIES: Duration = Duration::from_secs(60);

/// An open of the kernel's count of device changes.
pub struct DeviceChanges {
    /// None on a kernel without it, and once a read of it has failed.
    file: Option<File>,
    /// How often to look without it.
    without: Duration,
}

impl DeviceChanges {
    /// Opens the kernel's file. If it cannot, the service looks every
    /// [`WITHOUT`], and `say` is given a line for its log that says so.
    pub fn open(say: impl FnOnce(&str)) -> DeviceChanges {
        DeviceChanges::of(PATH, "devices", WITHOUT, say)
    }

    /// Opens the kernel's count of the changes to the power supplies, as
    /// [`open`](DeviceChanges::open) does that of the devices.
    pub fn supplies(say: impl FnOnce(&str)) -> DeviceChanges {
        DeviceChanges::of(SUPPLIES, "power supplies", WITHOUT_SUPPLIES, say)
    }

    /// Opens the count at `path`, of the changes to `what`, which is looked
    /// at every `without` if there is none.
    fn of(path: &str, what: &str, without: Duration, say: impl FnOnce(&str)) -> DeviceChanges {
        let file = File::open(path)
            .map_err(|error| {
                say(&format!(
                    "cannot open {path}: {}; looking at the {what} every {} seconds",
                    strip_os_error(&error),
                    without.as_secs()
                ));
            })
            .ok();
        DeviceChanges { file, without }
    }

    /// What can be read once the devices changed after the last
    /// [`note`](DeviceChanges::note), for a service that waits on more. None
    /// on a kernel without the file.
    pub fn changes(&self) -> Option<BorrowedFd<'_>> {
        self.file.as_ref().map(AsFd::as_fd)
    }

    /// Takes note of the count as it is: the waits that follow end for
    /// changes made from here on. Called before each look at the devices.
    pub fn note(&mut self) {
        let Some(mut file) = self.file.as_ref() else { return };
        match file.read(&mut [0u8; 32]) {
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
            // A count that cannot be read would leave the file readable,
            // and every wait would end at once.
            Err(_) => self.file = None,
        }
    }

    /// Waits until the devices change, `wake` is woken (a signal came, or
    /// a thread poked), or `time` passes; none waits for as long as the
    /// others take. Whether the devices may have changed, which without
    /// the kernel's file is whenever the wait ends.
    pub fn wait(&self, wake: Option<&Wake>, time: Option<Duration>) -> bool {
        let Some(file) = &self.file else {
            let time = time.map_or(self.without, |time| time.min(self.without));
            match wake {
                Some(wake) => drop(wake.wait(Some(time))),
                None => thread::sleep(time),
            }
            return true;
        };
        let mut fds = [
            PollFd::new(file.as_fd(), libc::POLLIN),
            PollFd::optional(wake.map(Wake::fd), libc::POLLIN),
        ];
        let polled = poll::poll(&mut fds, time);
        if let Some(wake) = wake {
            wake.after(&polled, fds[1].revents());
        }
        // A wait that a signal interrupted, or that failed, is as one
        // whose time passed: the caller looks at its flags and waits
        // again.
        polled.is_ok_and(|ready| ready > 0) && fds[0].revents() != 0
    }

    /// Waits until the devices change or `other`, which tells of something
    /// else the service keeps up with, can be read, for as long as that
    /// takes. Whether the devices may have changed, as
    /// [`wait`](DeviceChanges::wait) says it.
    pub fn wait_or(&self, other: Option<BorrowedFd<'_>>) -> bool {
        let mut fds = [
            PollFd::optional(self.file.as_ref().map(AsFd::as_fd), libc::POLLIN),
            PollFd::optional(other, libc::POLLIN),
        ];
        let polled = poll::poll(&mut fds, self.file.is_none().then_some(self.without));
        self.file.is_none() || (polled.is_ok_and(|ready| ready > 0) && fds[0].revents() != 0)
    }

    /// Waits until the devices have not changed for `quiet`, for `longest`
    /// at most, and takes note of the count: for a service that must see
    /// a change whole, as a disk with its partitions, which the kernel
    /// shows one after another. Without the kernel's file it does not
    /// wait: looking every [`WITHOUT`] meets the middle of a change as
    /// seldom as it always did.
    pub fn settle(&mut self, quiet: Duration, longest: Duration) {
        let give_up = Instant::now() + longest;
        loop {
            self.note();
            let left = give_up.saturating_duration_since(Instant::now());
            if self.file.is_none() || left.is_zero() || !self.wait(None, Some(quiet.min(left))) {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs::File;
    use std::os::fd::{AsFd, OwnedFd};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, mpsc};
    use std::thread;
    use std::time::{Duration, Instant};

    use super::DeviceChanges;
    use crate::fd;
    use crate::wake::Wake;

    /// Long enough that a wait which ends early was woken, not timed out.
    const LONG: Duration = Duration::from_secs(30);

    /// A stand-in for the kernel's file, and what changes it: a pipe is
    /// readable from a write until it is read, as the kernel's file is
    /// from a change until its count is read.
    fn stand_in() -> (DeviceChanges, OwnedFd) {
        let (read, write) = fd::pipe().unwrap();
        fd::set_nonblocking(&read, true).unwrap();
        let changes = DeviceChanges { file: Some(File::from(read)), without: LONG };
        (changes, write)
    }

    fn change(devices: &OwnedFd) {
        fd::write(devices, b"1\n").unwrap();
    }

    #[test]
    fn a_wait_ends_when_the_devices_change() {
        let (changes, devices) = stand_in();
        let changer = thread::spawn(move || {
            thread::sleep(Duration::from_millis(20));
            change(&devices);
            devices
        });
        assert!(changes.wait(None, None));
        drop(changer.join().unwrap());
    }

    #[test]
    fn a_change_before_the_wait_ends_it_at_once() {
        let (changes, devices) = stand_in();
        change(&devices);
        assert!(changes.wait(None, Some(LONG)));
    }

    #[test]
    fn a_change_that_was_noted_ends_no_wait() {
        let (mut changes, devices) = stand_in();
        change(&devices);
        changes.note();
        assert!(!changes.wait(None, Some(Duration::from_millis(10))));
    }

    #[test]
    fn a_change_after_the_note_ends_the_wait_that_follows_the_look() {
        let (mut changes, devices) = stand_in();
        changes.note();
        // The look, during which the devices change.
        change(&devices);
        assert!(changes.wait(None, Some(LONG)));
    }

    #[test]
    fn a_signal_ends_the_wait_and_says_the_devices_did_not_change() {
        let (changes, _devices) = stand_in();
        let wake = Wake::new().unwrap();
        wake.poke().unwrap().wake();
        assert!(!changes.wait(Some(&wake), Some(LONG)));
        // The wake was taken: it ends no second wait.
        assert!(!changes.wait(Some(&wake), Some(Duration::from_millis(10))));
    }

    #[test]
    fn a_wait_for_the_devices_or_another_ends_with_either_and_says_which() {
        let (changes, devices) = stand_in();
        let (other, says) = fd::pipe().unwrap();
        fd::write(&says, b"1").unwrap();
        assert!(!changes.wait_or(Some(other.as_fd())));
        change(&devices);
        assert!(changes.wait_or(Some(other.as_fd())), "both came: the devices are looked at");
        assert!(changes.wait_or(None));
    }

    #[test]
    fn without_the_kernels_file_another_still_ends_the_wait_and_the_devices_are_looked_at() {
        let changes = DeviceChanges { file: None, without: LONG };
        let (other, says) = fd::pipe().unwrap();
        fd::write(&says, b"1").unwrap();
        let started = Instant::now();
        assert!(changes.wait_or(Some(other.as_fd())));
        assert!(started.elapsed() < LONG);
        let changes = DeviceChanges { file: None, without: Duration::from_millis(20) };
        let started = Instant::now();
        assert!(changes.wait_or(None));
        assert!(started.elapsed() >= Duration::from_millis(20));
    }

    #[test]
    fn settling_lasts_until_the_changes_stop() {
        let (mut changes, devices) = stand_in();
        let stopped = Arc::new(AtomicBool::new(false));
        let (begun, begins) = mpsc::channel();
        let changer = {
            let stopped = Arc::clone(&stopped);
            thread::spawn(move || {
                begun.send(()).unwrap();
                for _ in 0..5 {
                    change(&devices);
                    thread::sleep(Duration::from_millis(20));
                }
                stopped.store(true, Ordering::SeqCst);
                devices
            })
        };
        begins.recv().unwrap();
        // Far longer than the changes are apart, so that a slow machine
        // does not end the settling between two of them.
        changes.settle(Duration::from_millis(500), LONG);
        assert!(stopped.load(Ordering::SeqCst));
        // Each was noted: none is left to end a wait.
        assert!(!changes.wait(None, Some(Duration::from_millis(10))));
        drop(changer.join().unwrap());
    }

    #[test]
    fn settling_gives_up_on_devices_that_never_stop_changing() {
        let (mut changes, devices) = stand_in();
        let done = Arc::new(AtomicBool::new(false));
        let changer = {
            let done = Arc::clone(&done);
            thread::spawn(move || {
                while !done.load(Ordering::SeqCst) {
                    change(&devices);
                    thread::sleep(Duration::from_millis(5));
                }
                devices
            })
        };
        let started = Instant::now();
        changes.settle(LONG, Duration::from_millis(100));
        assert!(started.elapsed() >= Duration::from_millis(100));
        assert!(started.elapsed() < LONG);
        done.store(true, Ordering::SeqCst);
        drop(changer.join().unwrap());
    }

    #[test]
    fn without_the_kernels_file_a_wait_lasts_the_time_between_looks() {
        let changes = DeviceChanges { file: None, without: Duration::from_millis(20) };
        let started = Instant::now();
        assert!(changes.wait(None, None));
        assert!(started.elapsed() >= Duration::from_millis(20));
        // A shorter time asked for is the time waited.
        let started = Instant::now();
        assert!(changes.wait(None, Some(Duration::from_millis(1))));
        assert!(started.elapsed() < Duration::from_millis(20));
    }

    #[test]
    fn without_the_kernels_file_a_signal_still_ends_the_wait() {
        let changes = DeviceChanges { file: None, without: LONG };
        let wake = Wake::new().unwrap();
        wake.poke().unwrap().wake();
        assert!(changes.wait(Some(&wake), None));
    }

    #[test]
    fn without_the_kernels_file_settling_does_not_wait() {
        let mut changes = DeviceChanges { file: None, without: LONG };
        let started = Instant::now();
        changes.settle(LONG, LONG);
        assert!(started.elapsed() < LONG);
    }
}
