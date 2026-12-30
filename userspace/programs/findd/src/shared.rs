// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the threads of findd share: the one that keeps the index, and one
//! for each program that asks.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{
    Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError, RwLock, RwLockReadGuard, Weak,
};
use std::time::{Duration, Instant};

use finding::ask::Status;
use finding::order::Opened;
use sysapi::memory;

use crate::bell::Tells;
use crate::inside::Reads;
use crate::rules::Rules;
use crate::shelf::Shelf;
use crate::store::{Result, Store};
use crate::take::Change;

/// Gives the files that the person opened, by their paths.
pub type Recent = dyn Fn() -> Vec<(String, Opened)> + Send + Sync;

/// Who is told when the index is in another state.
pub trait Hears: Send + Sync {
    /// It is.
    fn status_changed(&self);
}

/// What the threads share.
pub struct Shared {
    /// Where the database is.
    pub file: PathBuf,
    /// Reads the text of files.
    pub reads: Box<dyn Reads>,
    recent: Box<Recent>,
    rules: Mutex<Arc<Rules>>,
    status: Mutex<Status>,
    hears: Mutex<Vec<Weak<dyn Hears>>>,
    /// Which database it is, counted from 1; 0 while there is none.
    database: AtomicU64,
    /// Whether the keeper looked for the index since findd was started, and
    /// who is told once it did.
    is_looked_for: Mutex<bool>,
    looked: Condvar,
    /// How often the words of the index changed.
    words: AtomicU64,
    shelf: RwLock<Option<Shelf>>,
    asked: Mutex<Asked>,
    /// Who lets the names go.
    lets_go: OnceLock<Tells<()>>,
}

/// The questions so far.
#[derive(Default)]
struct Asked {
    /// When the last one was asked.
    last: Option<Instant>,
    /// Whether the one who lets the names go knows that they may be there.
    is_told: bool,
}

/// The value of `mutex`. What is in it is whole after any single change, so
/// it is used after a fault on another thread, too.
fn lock<T: ?Sized>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Shared {
    /// For an index in `file`, of the files that `rules` say. There is none
    /// until [`Shared::set_database`].
    #[must_use]
    pub fn new(file: PathBuf, rules: Rules, reads: Box<dyn Reads>, recent: Box<Recent>) -> Shared {
        Shared {
            file,
            reads,
            recent,
            rules: Mutex::new(Arc::new(rules)),
            status: Mutex::default(),
            hears: Mutex::default(),
            database: AtomicU64::new(0),
            is_looked_for: Mutex::default(),
            looked: Condvar::new(),
            words: AtomicU64::new(0),
            shelf: RwLock::default(),
            asked: Mutex::default(),
            lets_go: OnceLock::new(),
        }
    }

    /// Which folders are in the index.
    #[must_use]
    pub fn rules(&self) -> Arc<Rules> {
        lock(&self.rules).clone()
    }

    /// Has these be the rules.
    pub fn set_rules(&self, rules: Rules) {
        *lock(&self.rules) = Arc::new(rules);
    }

    /// The number of the database, which is another one after it was made
    /// anew; none while there is no index.
    #[must_use]
    pub fn database(&self) -> Option<u64> {
        Some(self.database.load(Ordering::Acquire)).filter(|number| *number != 0)
    }

    /// Notes that there is a new database, the one of this number, or with
    /// 0 that there is none.
    pub fn set_database(&self, number: u64) {
        self.words.fetch_add(1, Ordering::AcqRel);
        self.database.store(number, Ordering::Release);
        // Last: from here on none of an older one is kept.
        self.drop_shelf();
    }

    /// Notes that the keeper opened the index, or knows that there is none.
    pub fn looked_for(&self) {
        *lock(&self.is_looked_for) = true;
        self.looked.notify_all();
    }

    /// Waits until [`Shared::looked_for`], for `most` at the most.
    pub fn wait_for_index(&self, most: Duration) {
        let is_looked_for = lock(&self.is_looked_for);
        // Past that time the answer is one without an index.
        let _ = self.looked.wait_timeout_while(is_looked_for, most, |is| !*is);
    }

    /// How often the words of the index changed so far.
    #[must_use]
    pub fn words(&self) -> u64 {
        self.words.load(Ordering::Acquire)
    }

    /// How the index is.
    #[must_use]
    pub fn status(&self) -> Status {
        lock(&self.status).clone()
    }

    /// Has this be how it is, and tells those who want to know.
    pub fn set_status(&self, status: &Status) {
        let is_other = std::mem::replace(&mut *lock(&self.status), status.clone()) != *status;
        if is_other {
            lock(&self.hears).retain(|one| {
                let one = one.upgrade();
                one.inspect(|one| one.status_changed()).is_some()
            });
        }
    }

    /// Has `one` be told of each new state from now on, as long as it is
    /// there.
    pub fn tell(&self, one: Weak<dyn Hears>) {
        lock(&self.hears).push(one);
    }

    /// Has `one` be told when the names may be in memory again, which is to
    /// call [`Shared::let_go`] then. The first one given stays.
    pub fn tell_of_names(&self, one: Tells<()>) {
        let _ = self.lets_go.set(one);
    }

    /// Notes that a question is asked, for which the names are loaded.
    pub fn note_asked(&self) {
        let mut asked = lock(&self.asked);
        asked.last = Some(Instant::now());
        if !std::mem::replace(&mut asked.is_told, true)
            && let Some(lets_go) = self.lets_go.get()
        {
            lets_go.tell(());
        }
    }

    /// Lets the names go once no question was asked for as long as `stay`.
    /// Gives when to call this again; none once they are gone, until it is
    /// told that they may be there again.
    pub fn let_go(&self, stay: Duration) -> Option<Instant> {
        let mut asked = lock(&self.asked);
        let until = asked.last? + stay;
        if until > Instant::now() {
            return Some(until);
        }
        asked.is_told = false;
        drop(asked);
        self.drop_shelf();
        memory::give_back_freed();
        None
    }

    /// When a question was asked last.
    #[must_use]
    pub fn asked(&self) -> Option<Instant> {
        lock(&self.asked).last
    }

    fn shelf(&self) -> RwLockReadGuard<'_, Option<Shelf>> {
        self.shelf.read().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether the names are in memory.
    #[must_use]
    pub fn has_names(&self) -> bool {
        self.shelf().is_some()
    }

    /// Loads the names from `store`, the database `number`, if they are not
    /// in memory, and gives them to `asks`.
    ///
    /// # Errors
    ///
    /// What reading them fails with.
    pub fn with_shelf<T>(
        &self,
        (number, store): (u64, &Store),
        asks: impl FnOnce(&Shelf) -> T,
    ) -> Result<T> {
        loop {
            if let Some(shelf) = &*self.shelf() {
                return Ok(asks(shelf));
            }
            // Asked for before the names are held, since the answer comes
            // from another program.
            let recent = (self.recent)();
            let mut shelf = self.shelf.write().unwrap_or_else(PoisonError::into_inner);
            // A change that is written down after this is loaded waits until
            // it is there.
            if shelf.is_none() {
                let loaded = Shelf::load(store, &recent)?;
                if self.database() != Some(number) {
                    // It is thrown away already, and good for this answer
                    // alone.
                    return Ok(asks(&loaded));
                }
                *shelf = Some(loaded);
                // A slow drive may take longer for them than they stay.
                self.note_asked();
            }
        }
    }

    /// Gives the memory of the names back.
    pub fn drop_shelf(&self) {
        *self.shelf.write().unwrap_or_else(PoisonError::into_inner) = None;
    }

    /// Notes what was changed in the database.
    pub fn changed(&self, changes: Vec<Change>, has_new_words: bool) {
        if has_new_words {
            self.words.fetch_add(1, Ordering::AcqRel);
        }
        if changes.is_empty() {
            return;
        }
        let mut held = self.shelf.write().unwrap_or_else(PoisonError::into_inner);
        let Some(shelf) = &mut *held else { return };
        for change in changes {
            match change {
                Change::Put(thing) => shelf.put(&thing),
                Change::Gone(id) => shelf.remove(id),
            }
        }
        if shelf.is_worn() {
            *held = None;
        }
    }
}
