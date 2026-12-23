// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where the machine may stop while an app's data is moved.
//!
//! What moves a person's data promises that nothing of it is lost wherever
//! the machine stops, or when its disk is full. So each change it makes on
//! the disk is asked for here first. That says yes to all of them but in a
//! test, which has one of them fail, or every one from there on, as after a
//! stop, or those that need room, as on a full disk, and then looks at what
//! is left ([`tests`]).

#[cfg(not(test))]
use std::io;

/// A change that takes no room worth the name: a rename, or a removal.
#[cfg(not(test))]
pub(crate) fn change() -> io::Result<()> {
    Ok(())
}

/// A change that needs room on the disk: a file or a folder that is made.
#[cfg(not(test))]
pub(crate) fn write() -> io::Result<()> {
    Ok(())
}

#[cfg(test)]
pub(crate) use tests::{change, write};

#[cfg(test)]
pub(crate) mod tests {
    use std::cell::Cell;
    use std::io;

    /// What goes wrong in this test's thread.
    #[derive(Clone, Copy)]
    enum Fault {
        /// This many changes are made still, and none after.
        Stop(usize),
        /// This many changes are made still, and the next one is not.
        Fail(usize),
        /// Nothing more has room.
        Full,
    }

    thread_local! {
        static FAULT: Cell<Option<Fault>> = const { Cell::new(None) };
    }

    pub(crate) fn change() -> io::Result<()> {
        match FAULT.get() {
            Some(Fault::Stop(0)) => Err(io::Error::other("the machine stopped")),
            Some(Fault::Stop(left)) => {
                FAULT.set(Some(Fault::Stop(left - 1)));
                Ok(())
            }
            Some(Fault::Fail(0)) => {
                FAULT.set(None);
                Err(io::Error::other("the disk failed"))
            }
            Some(Fault::Fail(left)) => {
                FAULT.set(Some(Fault::Fail(left - 1)));
                Ok(())
            }
            Some(Fault::Full) | None => Ok(()),
        }
    }

    pub(crate) fn write() -> io::Result<()> {
        match FAULT.get() {
            Some(Fault::Full) => Err(io::Error::from_raw_os_error(libc::ENOSPC)),
            _ => change(),
        }
    }

    fn with(fault: Fault, work: impl FnOnce()) -> Option<Fault> {
        FAULT.set(Some(fault));
        work();
        FAULT.take()
    }

    /// Does `work` on a machine that stops after `changes` changes: whether
    /// it did stop.
    pub(crate) fn stopped_after(changes: usize, work: impl FnOnce()) -> bool {
        matches!(with(Fault::Stop(changes), work), Some(Fault::Stop(0)))
    }

    /// Does `work` on a disk that fails once, after `changes` changes:
    /// whether it did fail.
    pub(crate) fn failed_after(changes: usize, work: impl FnOnce()) -> bool {
        with(Fault::Fail(changes), work).is_none()
    }

    /// Does `work` on a machine whose disk is full.
    pub(crate) fn on_a_full_disk(work: impl FnOnce()) {
        with(Fault::Full, work);
    }
}
