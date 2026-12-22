// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The handles kept open to follow the files a person handed over. A
//! program has only so many descriptors, and a person may choose thousands
//! of files at once, so the process keeps [`MOST`] of them, and the one
//! used longest ago is closed for another. The `FileRef` of a handle that
//! was closed goes on by its path and its file's identity.

use std::fs::File;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// The most handles kept, a small part of the 1024 descriptors a program
/// has unless it asks for more.
const MOST: usize = 64;

static TABLE: Mutex<Table> = Mutex::new(Table(Vec::new()));

fn table() -> MutexGuard<'static, Table> {
    // Each change under the lock leaves the table whole.
    TABLE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The handles by their numbers, the one used last at the end.
struct Table(Vec<(u64, Arc<File>)>);

impl Table {
    /// Keeps `file` as `number`, and returns the handle given up for it.
    fn keep(&mut self, number: u64, file: File) -> Option<Arc<File>> {
        let oldest = (self.0.len() >= MOST).then(|| self.0.remove(0).1);
        self.0.push((number, Arc::new(file)));
        oldest
    }

    fn take(&mut self, number: u64) -> Option<Arc<File>> {
        let place = self.0.iter().position(|(kept, _)| *kept == number)?;
        Some(self.0.remove(place).1)
    }

    /// The handle `number`, unless it was given up, as the one used last.
    fn get(&mut self, number: u64) -> Option<Arc<File>> {
        let file = self.take(number)?;
        self.0.push((number, Arc::clone(&file)));
        Some(file)
    }
}

/// A handle kept for one `FileRef`, and closed with it.
pub(super) struct Held(u64);

impl Held {
    pub(super) fn new(file: File) -> Held {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        // Closing a file may wait for its disk, so it is done without the
        // lock, here and below.
        let oldest = table().keep(number, file);
        drop(oldest);
        Held(number)
    }

    /// The handle, or none once it was closed for another.
    pub(super) fn file(&self) -> Option<Arc<File>> {
        table().get(self.0)
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        let file = table().take(self.0);
        drop(file);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_handle_used_longest_ago_is_closed_for_another() {
        let file = || File::open("/dev/null").expect("the null device opens");
        let mut table = Table(Vec::new());
        for number in 0..MOST as u64 {
            assert!(table.keep(number, file()).is_none());
        }
        assert!(table.get(0).is_some());
        assert!(table.keep(1000, file()).is_some());
        assert_eq!(table.0.len(), MOST);
        assert!(table.get(1).is_none(), "the second was used longest ago");
        assert!(table.get(0).is_some() && table.get(1000).is_some());
        assert!(table.take(0).is_some() && table.get(0).is_none());
    }
}
