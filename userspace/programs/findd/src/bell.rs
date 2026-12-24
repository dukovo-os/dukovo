// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Telling a thread something while it waits for the kernel.

use std::io::{self, Read, Write};
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::net::UnixStream;
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};

/// The end that tells.
#[derive(Debug)]
pub struct Tells<T> {
    to: Sender<T>,
    bell: UnixStream,
}

/// The end that is told.
#[derive(Debug)]
pub struct Told<T> {
    from: Receiver<T>,
    bell: UnixStream,
}

/// The two ends.
///
/// # Errors
///
/// When no descriptor is free.
pub fn line<T>() -> io::Result<(Tells<T>, Told<T>)> {
    let (rings, bell) = UnixStream::pair()?;
    rings.set_nonblocking(true)?;
    bell.set_nonblocking(true)?;
    let (to, from) = mpsc::channel();
    Ok((Tells { to, bell: rings }, Told { from, bell }))
}

impl<T> Tells<T> {
    /// Tells it. One that is not there any more hears nothing.
    pub fn tell(&self, what: T) {
        if self.to.send(what).is_ok() {
            // A bell with no more room rings already.
            let _ = (&self.bell).write(&[0]);
        }
    }

    /// Another end that tells the same one.
    ///
    /// # Errors
    ///
    /// When no descriptor is free.
    pub fn another(&self) -> io::Result<Tells<T>> {
        Ok(Tells { to: self.to.clone(), bell: self.bell.try_clone()? })
    }
}

impl<T> Told<T> {
    /// What was told next, without waiting; an error once nobody is left who
    /// tells.
    ///
    /// # Errors
    ///
    /// `TryRecvError::Disconnected`, once nobody is.
    pub fn hear(&mut self) -> Result<Option<T>, TryRecvError> {
        // Emptied first: what is told after this rings again.
        while matches!(self.bell.read(&mut [0; 64]), Ok(1..)) {}
        match self.from.try_recv() {
            Ok(what) => Ok(Some(what)),
            Err(TryRecvError::Empty) => Ok(None),
            Err(over) => Err(over),
        }
    }

    /// What to wait on.
    #[must_use]
    pub fn waited_on(&self) -> BorrowedFd<'_> {
        self.bell.as_fd()
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use sysapi::poll::wait_readable;

    use super::line;

    #[test]
    fn a_bell_rings_until_all_was_heard() {
        let (tells, mut told) = line().unwrap();
        let rings =
            |told: &super::Told<i32>| wait_readable(told.waited_on(), Duration::ZERO).unwrap();
        assert!(!rings(&told));
        tells.tell(1);
        tells.another().unwrap().tell(2);
        assert!(rings(&told));
        assert_eq!(told.hear(), Ok(Some(1)));
        assert_eq!(told.hear(), Ok(Some(2)));
        assert_eq!(told.hear(), Ok(None));
        assert!(!rings(&told));
        drop(tells);
        assert!(told.hear().is_err());
        assert!(rings(&told), "nobody tells any more");
    }
}
