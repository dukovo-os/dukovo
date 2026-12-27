// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How much another computer may say of what is in one folder.

use std::time::{Duration, Instant};

use crate::Errno;

/// The longest that one listing takes, however many answers it is.
const TIME_MAX: Duration = Duration::from_secs(120);

/// The most names in a folder that is listed, and the most bytes that are
/// kept of them.
const NAMES_MAX: usize = 1 << 20;
const BYTES_MAX: usize = 64 << 20;

/// What was said so far of a folder that is being listed. A server that has
/// no end of names, or repeats one for good, neither fills the memory nor
/// holds up whoever else waits for the place.
#[derive(Debug)]
pub struct ListingBound {
    names: usize,
    bytes: usize,
    until: Instant,
}

impl Default for ListingBound {
    fn default() -> ListingBound {
        ListingBound { names: 0, bytes: 0, until: Instant::now() + TIME_MAX }
    }
}

impl ListingBound {
    /// Counts an answer with so many `names`, also those that are left out,
    /// of which `bytes` are kept.
    ///
    /// # Errors
    ///
    /// `EOVERFLOW` when that is too much, and `ETIMEDOUT` when it took too
    /// long.
    pub fn add(&mut self, names: usize, bytes: usize) -> Result<(), Errno> {
        self.names = self.names.saturating_add(names);
        self.bytes = self.bytes.saturating_add(bytes);
        if self.names > NAMES_MAX || self.bytes > BYTES_MAX {
            Err(libc::EOVERFLOW)
        } else if Instant::now() > self.until {
            Err(libc::ETIMEDOUT)
        } else {
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_without_end_is_not_listed() {
        let mut said = ListingBound::default();
        assert_eq!(said.add(NAMES_MAX, BYTES_MAX), Ok(()));
        assert_eq!(said.add(0, 1), Err(libc::EOVERFLOW));
        let mut said = ListingBound::default();
        assert_eq!(said.add(NAMES_MAX + 1, 0), Err(libc::EOVERFLOW));
        let mut said = ListingBound { until: Instant::now(), ..ListingBound::default() };
        std::thread::sleep(Duration::from_millis(1));
        assert_eq!(said.add(1, 1), Err(libc::ETIMEDOUT));
    }
}
