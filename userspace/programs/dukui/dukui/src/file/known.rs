// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Which `FileRef`s name one file. A save puts a new file, of another
//! identity, in the place of the old one, so an identity alone would make a
//! document another one at each save. A file is [`Known`] to the app for as
//! long as a `FileRef` of it lives, under the identity it has now: a new
//! `FileRef` finds it there and is equal to the first.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use super::Identity;

/// The known files by the identity each has now.
static FILES: Mutex<BTreeMap<Identity, Weak<Entry>>> = Mutex::new(BTreeMap::new());

fn files() -> MutexGuard<'static, BTreeMap<Identity, Weak<Entry>>> {
    // Each change under the lock leaves the map whole.
    FILES.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One file, which is equal to itself alone.
pub(super) struct Known(Arc<Entry>);

struct Entry {
    /// What it is under in [`FILES`], changed only with that locked.
    identity: Mutex<Identity>,
}

impl Known {
    /// The file that has `identity` now.
    pub(super) fn of(identity: Identity) -> Known {
        let mut files = files();
        if let Some(entry) = files.get(&identity).and_then(Weak::upgrade) {
            return Known(entry);
        }
        let entry = Arc::new(Entry { identity: Mutex::new(identity) });
        files.insert(identity, Arc::downgrade(&entry));
        Known(entry)
    }

    /// What tells it from the other known files.
    pub(super) fn number(&self) -> usize {
        Arc::as_ptr(&self.0).addr()
    }
}

/// The file of the identity `old` has the identity `new` from here on.
pub(super) fn replaced(old: Identity, new: Identity) {
    let mut files = files();
    let Some(entry) = files.remove(&old).and_then(|entry| entry.upgrade()) else { return };
    // A `FileRef` made of the new file before this was seen stays the one
    // that names it, since what it is equal to does not change.
    if files.get(&new).is_none_or(|other| other.strong_count() == 0) {
        *entry.identity.lock().unwrap_or_else(PoisonError::into_inner) = new;
        files.insert(new, Arc::downgrade(&entry));
    }
    // An entry's end takes the lock.
    drop(files);
    drop(entry);
}

impl Drop for Entry {
    fn drop(&mut self) {
        let identity = *self.identity.get_mut().unwrap_or_else(PoisonError::into_inner);
        let mut files = files();
        if files.get(&identity).is_some_and(|entry| entry.strong_count() == 0) {
            files.remove(&identity);
        }
    }
}
