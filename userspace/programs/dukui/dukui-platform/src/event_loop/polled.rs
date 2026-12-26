// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The loop's wait on Dukovo and Linux: one poll(2) of the platform's
//! descriptor, the other sources and the pipe a [`Waker`] writes one byte
//! to.
//!
//! The pipe never blocks a writer: a full pipe already means the UI
//! thread will wake, so a write that finds it full is dropped. A deadline
//! is counted to the nanosecond (`sysapi::poll::poll_until`).

use std::fmt;
use std::io;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::sync::Arc;
use std::time::Instant;

use sysapi::poll::{PollFd, poll_until};

use super::Source;
use crate::Interest;

/// What the loop waits on: a descriptor.
pub type Descriptor<'fd> = BorrowedFd<'fd>;

/// Wakes the UI thread's loop from any thread.
#[derive(Clone, Debug)]
pub struct Waker {
    end: Arc<OwnedFd>,
}

impl Waker {
    /// Wakes the loop: its next wait, or the one going on, ends with
    /// [`Woke::woken`]. Never blocks, and never fails where it matters:
    /// a pipe that is full or gone has a loop that wakes or is gone.
    pub fn wake(&self) {
        loop {
            match sysapi::fd::write(self.end.as_fd(), &[1]) {
                // A signal came before the byte went in: nothing woke
                // the loop yet.
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                // A full pipe (EAGAIN) holds bytes the loop has yet to
                // read, so it wakes anyway; a pipe with no reader (EPIPE)
                // has no loop to wake.
                Ok(_) | Err(_) => return,
            }
        }
    }
}

/// `fds` with nothing in it and no borrow, in the room it had. Collecting
/// through an iterator that takes nothing reuses the list's memory, as
/// the standard library does for a source and a result of one size.
fn emptied(fds: Vec<PollFd<'_>>) -> Vec<PollFd<'static>> {
    fds.into_iter().map_while(|_| None).collect()
}

/// The loop's wake-up pipe, and the room its waits use.
pub(super) struct Bell {
    /// The pipe's end the loop reads.
    woken: OwnedFd,
    waker: Waker,
    /// The list of descriptors each wait hands to poll, kept empty
    /// between waits for its room.
    fds: Vec<PollFd<'static>>,
}

impl fmt::Debug for Bell {
    /// Leaves out the list of descriptors, which is empty between waits
    /// and has no `Debug` of its own.
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("Bell")
            .field("woken", &self.woken)
            .field("waker", &self.waker)
            .finish_non_exhaustive()
    }
}

impl Bell {
    pub(super) fn new() -> io::Result<Bell> {
        let (woken, end) = sysapi::fd::pipe()?;
        sysapi::fd::set_nonblocking(&woken, true)?;
        sysapi::fd::set_nonblocking(&end, true)?;
        Ok(Bell { woken, waker: Waker { end: Arc::new(end) }, fds: Vec::new() })
    }

    pub(super) fn waker(&self) -> Waker {
        self.waker.clone()
    }

    /// Waits until `deadline` for `first`, a platform's descriptor and
    /// what it is waited for, for `sources`, which it tells what it found,
    /// and for a wake. Returns whether one came, and whether `first` was
    /// readable and writable.
    pub(super) fn wait(
        &mut self,
        first: Option<(BorrowedFd<'_>, Interest)>,
        sources: &mut [Source<'_>],
        deadline: Option<Instant>,
    ) -> io::Result<(bool, (bool, bool))> {
        let events = |read: bool, write: bool| {
            (if read { libc::POLLIN } else { 0 }) | (if write { libc::POLLOUT } else { 0 })
        };
        let mut fds = std::mem::take(&mut self.fds);
        fds.reserve(sources.len() + 2);
        fds.push(PollFd::new(self.woken.as_fd(), libc::POLLIN));
        let platform = first.map(|(fd, interest)| (fd, interest == Interest::ReadWrite));
        fds.push(PollFd::optional(
            platform.map(|(fd, _)| fd),
            events(true, platform.is_some_and(|(_, write)| write)),
        ));
        let wanted = |source: &Source<'_>| events(source.read, source.write);
        fds.extend(sources.iter().map(|source| PollFd::new(source.fd, wanted(source))));
        let polled = match poll_until(&mut fds, deadline) {
            Err(error) if error.kind() == io::ErrorKind::Interrupted => false,
            Err(error) => return Err(error),
            Ok(_) => true,
        };
        // What poll found, where it found something. Hanging up or an
        // error is readable: the read says which.
        let found = |fd: &PollFd<'_>| {
            let revents = if polled { fd.revents() } else { 0 };
            let readable = revents & (libc::POLLIN | libc::POLLHUP | libc::POLLERR) != 0;
            (readable, revents & libc::POLLOUT != 0)
        };
        for (source, fd) in sources.iter_mut().zip(&fds[2..]) {
            (source.readable, source.writable) = found(fd);
        }
        let first = found(&fds[1]);
        let woken = found(&fds[0]).0;
        self.fds = emptied(fds);
        if woken {
            self.drain();
        }
        Ok((woken, first))
    }

    /// Reads the wake-up pipe empty: one wait answers every wake that
    /// came before it.
    fn drain(&self) {
        const MOST: usize = 64;
        let mut bytes = [0; MOST];
        // A read that leaves room took all there was, which nearly every one
        // does. A wake after it ends the next wait.
        while sysapi::fd::read(self.woken.as_fd(), &mut bytes).is_ok_and(|read| read == MOST) {}
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::{EventLoop, Platform, PlatformError, Wait};

    #[test]
    fn the_list_of_descriptors_keeps_its_room_between_waits() {
        let mut waits = EventLoop::new().unwrap();
        let (read, write) = sysapi::fd::pipe().unwrap();
        let soon = || Some(Instant::now() + Duration::from_millis(1));
        let mut sources = [Source::read(read.as_fd()), Source::read_write(write.as_fd())];
        waits.wait(&mut sources, soon()).unwrap();
        let room = waits.bell.fds.capacity();
        assert!(room >= 4 && waits.bell.fds.is_empty());
        waits.wait(&mut sources, soon()).unwrap();
        assert_eq!(waits.bell.fds.capacity(), room);
    }

    #[test]
    fn a_source_says_whether_it_can_be_read_or_written() {
        let mut waits = EventLoop::new().unwrap();
        let (read, write) = sysapi::fd::pipe().unwrap();
        let soon = Some(Instant::now() + Duration::from_millis(5));
        let mut sources = [Source::read(read.as_fd()), Source::read_write(write.as_fd())];
        waits.wait(&mut sources, soon).unwrap();
        assert!(!sources[0].readable() && sources[1].writable());
        sysapi::fd::write(&write, b"x").unwrap();
        let mut sources = [Source::read(read.as_fd())];
        waits.wait(&mut sources, None).unwrap();
        assert!(sources[0].readable());
        // One that is waited for to be written is not one to read.
        let (near, mut far) = std::os::unix::net::UnixStream::pair().unwrap();
        std::io::Write::write_all(&mut far, b"x").unwrap();
        let mut sources = [Source::write(near.as_fd())];
        waits.wait(&mut sources, None).unwrap();
        assert!(sources[0].writable() && !sources[0].readable());
        // An end that closed is readable: the read says so.
        drop(write);
        let mut bytes = [0; 1];
        sysapi::fd::read(&read, &mut bytes).unwrap();
        let mut sources = [Source::read(read.as_fd())];
        waits.wait(&mut sources, None).unwrap();
        assert!(sources[0].readable());
        assert_eq!(sysapi::fd::read(&read, &mut bytes).unwrap(), 0);
    }

    /// A platform whose descriptor is a pipe's end, and which holds
    /// events while `holds`.
    struct Piped {
        read: OwnedFd,
        holds: bool,
        readies: Vec<(bool, bool)>,
    }

    impl Platform for Piped {
        fn prepare(&mut self) -> Result<Interest, PlatformError> {
            Ok(if self.holds { Interest::Nothing } else { Interest::Read })
        }
        fn wait(&self) -> Wait<'_> {
            Wait::For(self.read.as_fd())
        }
        fn deadline(&self) -> Option<Instant> {
            None
        }
        fn ready(&mut self, readable: bool, writable: bool) -> Result<(), PlatformError> {
            self.readies.push((readable, writable));
            Ok(())
        }
        fn events(&mut self) -> Vec<crate::Event> {
            Vec::new()
        }
        fn open(&mut self, _: &crate::WindowOptions) -> Result<crate::WindowId, PlatformError> {
            Err(PlatformError::Gone)
        }
        fn close(&mut self, _: crate::WindowId) {}
        fn set_title(&mut self, _: crate::WindowId, _: &str) -> Result<(), PlatformError> {
            Ok(())
        }
        fn set_cursor(
            &mut self,
            _: crate::WindowId,
            _: crate::CursorShape,
        ) -> Result<(), PlatformError> {
            Ok(())
        }
        fn present(
            &mut self,
            _: crate::WindowId,
            _: &crate::Frame<'_>,
        ) -> Result<bool, PlatformError> {
            Ok(false)
        }
        fn access(
            &mut self,
            _: crate::WindowId,
            _: accesskit::TreeUpdate,
        ) -> Result<(), PlatformError> {
            Ok(())
        }
        fn presenter(&mut self) -> Result<Box<dyn crate::Presenter>, PlatformError> {
            Err(PlatformError::PresenterTaken)
        }
    }

    #[test]
    fn a_platform_that_does_not_implement_resize_lacks_a_request_for_a_size() {
        let (read, _write) = sysapi::fd::pipe().unwrap();
        let mut platform = Piped { read, holds: false, readies: Vec::new() };
        let asked = platform.resize(crate::WindowId(1), crate::Size { width: 10, height: 10 });
        let Err(PlatformError::Lacks(what)) = asked else { panic!("{asked:?}") };
        assert_eq!(what, "a request for a window's size");
    }

    #[test]
    fn a_platform_is_waited_for_unless_it_holds_events_already() {
        let mut waits = EventLoop::new().unwrap();
        let (read, write) = sysapi::fd::pipe().unwrap();
        let mut platform = Piped { read, holds: true, readies: Vec::new() };
        // It holds events: the loop does not sleep, though nothing comes.
        let started = Instant::now();
        waits.wait_with(&mut platform, &mut []).unwrap();
        assert!(started.elapsed() < Duration::from_secs(5));
        assert_eq!(platform.readies, [(false, false)]);
        // It holds none: the loop sleeps until its descriptor is ready.
        platform.holds = false;
        let thread = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(20));
            sysapi::fd::write(&write, b"x").unwrap();
            write
        });
        waits.wait_with(&mut platform, &mut []).unwrap();
        drop(thread.join().unwrap());
        assert_eq!(platform.readies[1], (true, false));
    }
}
