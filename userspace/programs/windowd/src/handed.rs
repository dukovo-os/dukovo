// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The descriptors the desktop's programs hand one another as they start:
//! the keeper each window server, and a window server the screen reader,
//! desktopd and the service that answers AI clients.

use std::io;
use std::os::fd::{OwnedFd, RawFd};

use sysapi::numbered;

/// The descriptors a program is handed as it is started: numbers that stay
/// open across its start, which it takes as its own
/// ([`sysapi::fd::handed_down`]). They are closed here once it has started,
/// when this is dropped, so that nothing started afterwards has them.
#[derive(Debug, Default)]
pub struct Handed(Vec<RawFd>);

impl Handed {
    /// A copy of `number`, one of the table's, that stays open across a
    /// start.
    ///
    /// # Errors
    ///
    /// What fcntl(2) fails with.
    pub fn copy(&mut self, number: RawFd) -> io::Result<()> {
        self.0.push(numbered::duplicate_above(number, 3, false)?);
        Ok(())
    }

    /// `end` itself, which the table then holds.
    ///
    /// # Errors
    ///
    /// What fcntl(2) fails with.
    pub fn give(&mut self, end: OwnedFd) -> io::Result<()> {
        let number = numbered::keep(end);
        self.0.push(number);
        numbered::set_close_on_exec(number, false)
    }

    /// The numbers as the program reads them: `5,6,7`.
    pub fn argument(&self) -> String {
        let numbers: Vec<String> = self.0.iter().map(RawFd::to_string).collect();
        numbers.join(",")
    }
}

impl Drop for Handed {
    fn drop(&mut self) {
        for &number in &self.0 {
            let _ = numbered::close(number);
        }
    }
}
