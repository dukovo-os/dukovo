// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What wakes a thread that waits for descriptors: a pipe with at most one
//! byte in it, so that ringing twice costs nothing and never waits.

use std::io::{self, PipeReader, PipeWriter, Read, Write};
use std::os::fd::{AsFd, BorrowedFd};
use std::sync::atomic::{AtomicBool, Ordering};

/// A bell for one thread, which whoever holds it may ring.
#[derive(Debug)]
pub(crate) struct Bell {
    rung: AtomicBool,
    reader: PipeReader,
    writer: PipeWriter,
}

impl Bell {
    pub(crate) fn new() -> io::Result<Bell> {
        let (reader, writer) = io::pipe()?;
        Ok(Bell { rung: AtomicBool::new(false), reader, writer })
    }

    /// Wakes the thread. What it is to see is written before.
    pub(crate) fn ring(&self) {
        if !self.rung.swap(true, Ordering::AcqRel) {
            // The pipe is empty, and both its ends are open.
            let _ = (&self.writer).write(&[0]);
        }
    }

    /// Ready to read once it was rung.
    pub(crate) fn fd(&self) -> BorrowedFd<'_> {
        self.reader.as_fd()
    }

    /// Takes the byte out of the pipe, once `fd` is ready. The thread looks
    /// at what it is to see after this, or it would miss a change.
    pub(crate) fn heard(&self) {
        let _ = (&self.reader).read(&mut [0]);
        self.rung.store(false, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::Bell;

    #[test]
    fn a_bell_wakes_once_however_often_it_was_rung() {
        let bell = Bell::new().unwrap();
        let is_rung = || sysapi::poll::wait_readable(bell.fd(), Duration::ZERO).unwrap();
        assert!(!is_rung());
        (0..100_000).for_each(|_| bell.ring());
        assert!(is_rung());
        bell.heard();
        assert!(!is_rung());
        bell.ring();
        assert!(is_rung());
    }
}
