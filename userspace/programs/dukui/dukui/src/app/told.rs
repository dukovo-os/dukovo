// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What `dukovo run --watch` tells an app that runs, by the signals it has
//! sent: SIGTERM, that its next version comes, and SIGHUP, that its words
//! and pictures are others. Both wake the app's loop, which asks here
//! ([`Told::take`]). An app nobody develops leaves the signals as they are.

use std::io::{self, Read as _, pipe};
use std::os::fd::{AsFd as _, OwnedFd};
use std::thread;

use dukui_platform::Waker;
use sysapi::signal::{Caught, catch};

static ENDS: Caught = Caught::new();
static READS: Caught = Caught::new();

/// What the app was told since it last asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Told {
    /// It is to end.
    End,
    /// Its words and pictures are to be read again.
    Reread,
}

impl Told {
    /// Has the loop that `waker` wakes be told from now on.
    ///
    /// # Errors
    ///
    /// When the signals cannot be heard. The app is then ended by the first
    /// of them, as any program is.
    pub(super) fn hear(waker: Waker) -> io::Result<()> {
        let (mut woken, wakes) = pipe()?;
        let wakes = OwnedFd::from(wakes);
        sysapi::fd::set_nonblocking(wakes.as_fd(), true)?;
        for (signal, caught) in [(libc::SIGTERM, &ENDS), (libc::SIGHUP, &READS)] {
            caught.wake_through(wakes.try_clone()?)?;
            catch(signal, caught, libc::SA_RESTART)?;
        }
        thread::Builder::new().name("told".into()).spawn(move || {
            let mut signals = [0; 8];
            while woken.read(&mut signals).is_ok_and(|count| count > 0) {
                waker.wake();
            }
        })?;
        Ok(())
    }

    /// What was told, the end first.
    pub(super) fn take() -> Option<Told> {
        if ENDS.take() {
            return Some(Told::End);
        }
        READS.take().then_some(Told::Reread)
    }
}

#[cfg(test)]
mod tests {

    use std::time::{Duration, Instant};

    use dukui_platform::EventLoop;

    use super::*;

    #[test]
    fn a_signal_wakes_the_loop_and_is_told_once() {
        let mut wakes = EventLoop::new().unwrap();
        Told::hear(wakes.waker()).unwrap();
        assert_eq!(Told::take(), None);
        let own = i32::try_from(std::process::id()).unwrap();
        for (signal, told) in [(libc::SIGHUP, Told::Reread), (libc::SIGTERM, Told::End)] {
            sysapi::process::kill(own, signal).unwrap();
            let soon = Instant::now() + Duration::from_secs(20);
            assert!(wakes.wait(&mut [], Some(soon)).unwrap().woken);
            assert_eq!(Told::take(), Some(told));
            assert_eq!(Told::take(), None);
        }
    }
}
