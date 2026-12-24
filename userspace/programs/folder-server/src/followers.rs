// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Those who follow which places there are, each on a connection of its own.

use std::collections::BTreeMap;
use std::io;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use sysapi::fd;
use sysapi::poll::{PollFd, poll};

/// Those who follow something that changes. A clone has the same ones.
#[derive(Clone, Default)]
pub struct Followers {
    /// What wakes each, by its number.
    inner: Arc<Mutex<(u64, BTreeMap<u64, OwnedFd>)>>,
}

impl Followers {
    /// None yet.
    #[must_use]
    pub fn new() -> Followers {
        Followers::default()
    }

    fn lock(&self) -> MutexGuard<'_, (u64, BTreeMap<u64, OwnedFd>)> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Something changed: each looks again.
    pub fn changed(&self) {
        for end in self.lock().1.values() {
            // A full pipe wakes as well.
            let _ = fd::write(end, &[0]);
        }
    }

    /// Has `say` tell what `look` finds, now and each time it is something
    /// else, until the other end of `stream` closes or says anything.
    ///
    /// # Errors
    ///
    /// What `say` or waiting fails with.
    pub fn follow<T: PartialEq>(
        &self,
        stream: &UnixStream,
        look: impl Fn() -> T,
        mut say: impl FnMut(&T) -> io::Result<()>,
    ) -> io::Result<()> {
        let (read, write) = fd::pipe()?;
        fd::set_nonblocking(&read, true)?;
        fd::set_nonblocking(&write, true)?;
        let number = {
            let mut inner = self.lock();
            inner.0 += 1;
            let number = inner.0;
            inner.1.insert(number, write);
            number
        };
        let mut said: Option<T> = None;
        let done = loop {
            let there = look();
            if said.as_ref() != Some(&there) {
                if let Err(error) = say(&there) {
                    break Err(error);
                }
                said = Some(there);
            }
            let mut wanted = [
                PollFd::new(stream.as_fd(), libc::POLLIN),
                PollFd::new(read.as_fd(), libc::POLLIN),
            ];
            match poll(&mut wanted, None) {
                Err(error) if error.kind() != io::ErrorKind::Interrupted => break Err(error),
                _ => {}
            }
            if wanted[0].revents() != 0 {
                break Ok(());
            }
            let mut bytes = [0; 64];
            while fd::read(&read, &mut bytes).is_ok_and(|count| count == bytes.len()) {}
        };
        self.lock().1.remove(&number);
        done
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::mpsc;
    use std::thread;

    use super::*;

    #[test]
    fn a_follower_hears_of_each_change_until_it_leaves() {
        let followers = Followers::new();
        let there = Arc::new(AtomicU32::new(1));
        let (ours, theirs) = UnixStream::pair().unwrap();
        let (tell, told) = mpsc::channel();
        let follower = thread::spawn({
            let (followers, there) = (followers.clone(), there.clone());
            move || {
                let look = || there.load(Ordering::SeqCst);
                followers.follow(&theirs, look, |now| {
                    tell.send(*now).map_err(|_| io::ErrorKind::BrokenPipe.into())
                })
            }
        });
        assert_eq!(told.recv().unwrap(), 1);
        // What is as it was is not told again.
        followers.changed();
        there.store(2, Ordering::SeqCst);
        followers.changed();
        assert_eq!(told.recv().unwrap(), 2);
        drop(ours);
        follower.join().unwrap().unwrap();
        assert!(followers.lock().1.is_empty());
        assert!(told.recv().is_err());
    }
}
