// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The entries of items in the plan's ledger ([`file_work::ledger`]). One is
//! due once its item has its name at its place. It is added, many at a time,
//! after what is there was written out and before a move takes the old files
//! away.

use std::collections::HashMap;
use std::io;
use std::sync::Arc;

use file_work::plan::Item;
use file_work::split;

use super::{At, Done, Job};
use crate::files::{Files, reach};
use crate::talk::Talk;

/// How many entries are due, or bytes of the files they are of, before they
/// are added.
const DUE: (usize, u64) = if cfg!(test) { (3, 64) } else { (1000, 64 << 20) };

/// What is to be added.
pub(super) struct Ledger<F: Files> {
    /// The entries that were not added yet, by the old paths of their items
    /// as numbers.
    entries: HashMap<u64, String>,
    /// Those of them whose items are at their place, and the bytes of these.
    due: Vec<u64>,
    bytes: u64,
    /// The drives they went to, by their numbers, which are to be written
    /// out before.
    drives: HashMap<u64, At<F>>,
    /// Whether nothing can be added, and nothing more is due.
    is_closed: bool,
}

impl<F: Files> Default for Ledger<F> {
    fn default() -> Ledger<F> {
        let (entries, drives) = (HashMap::new(), HashMap::new());
        Ledger { entries, due: Vec::new(), bytes: 0, drives, is_closed: false }
    }
}

impl<F: Files> Ledger<F> {
    pub(super) fn is_empty(&self) -> bool {
        self.due.is_empty()
    }

    pub(super) fn is_full(&self) -> bool {
        self.due.len() >= DUE.0 || self.bytes >= DUE.1
    }

    /// The entry of the item with the number `path`, if it was not added.
    pub(super) fn entry(&self, path: u64) -> Option<&String> {
        self.entries.get(&path)
    }

    /// Takes that the drive with this number was written out.
    pub(super) fn is_out(&mut self, dev: u64) {
        self.drives.remove(&dev);
    }

    fn close(&mut self) {
        *self = Ledger { is_closed: true, ..Ledger::default() };
    }

    /// Forgets what is due: it is done over.
    pub(super) fn start_over(&mut self) {
        self.due.clear();
        self.bytes = 0;
        self.drives.clear();
    }
}

impl<F: Files, T: Talk> Job<'_, F, T> {
    /// Takes what the items have to say in the ledger, if there is one.
    pub(super) fn open_ledger(&mut self, items: &[Item]) {
        if self.plan.ledger.is_none() || self.as_root() {
            return;
        }
        let entry = |item: &Item| Some((self.hash(&item.path), item.entry.clone()?));
        self.ledger.entries = items.iter().filter_map(entry).collect();
    }

    /// Takes that the file of so many bytes that was at `path` has its name
    /// in `into`.
    pub(super) fn came(&mut self, path: &str, size: u64, into: &At<F>) {
        let path = self.hash(path);
        if !self.ledger.entries.contains_key(&path) {
            return;
        }
        self.ledger.due.push(path);
        self.ledger.bytes += size;
        self.ledger.drives.entry(into.id.0).or_insert_with(|| Arc::clone(into));
    }

    /// Adds the entries that are due. False when nothing can be added, which
    /// is said among what was left out, once: then no old file goes either.
    pub(super) fn enter_due(&mut self) -> Done<bool> {
        let Some(path) = &self.plan.ledger else { return Ok(true) };
        if self.ledger.is_empty() {
            return Ok(!self.ledger.is_closed);
        }
        for at in Vec::from_iter(self.ledger.drives.values().cloned()) {
            if self.tried(&at.path, None, |files| files.write_out(&at.folder))?.is_none() {
                self.ledger.close();
                return Ok(false);
            }
            self.ledger.is_out(at.id.0);
        }
        let lines = self.due_lines();
        if self.tried(path, None, |files| add(files, path, &lines))?.is_none() {
            self.ledger.close();
            return Ok(false);
        }
        self.has_entered();
        Ok(true)
    }

    /// The same at the end of a job that was stopped, when nothing waits for
    /// anybody any more. What cannot be added then is only offered again.
    pub(super) fn enter_last(&mut self) {
        let Some(path) = &self.plan.ledger else { return };
        let mut drives = self.ledger.drives.values();
        if !self.ledger.is_empty()
            && drives.all(|at| self.files.write_out(&at.folder).is_ok())
            && add(self.files, path, &self.due_lines()).is_ok()
        {
            self.has_entered();
        }
    }

    fn due_lines(&self) -> String {
        let entries = self.ledger.due.iter().filter_map(|path| self.ledger.entry(*path));
        entries.flat_map(|entry| [entry, "\n"]).collect()
    }

    fn has_entered(&mut self) {
        for path in std::mem::take(&mut self.ledger.due) {
            self.ledger.entries.remove(&path);
        }
        self.ledger.start_over();
    }
}

/// Adds `lines` to the ledger at `path`, whose folder is made if this is the
/// first.
fn add<F: Files>(files: &F, path: &str, lines: &str) -> io::Result<()> {
    let wrong = || io::Error::from_raw_os_error(libc::EINVAL);
    let (folder, name) = split(path).ok_or_else(wrong)?;
    let (above, last) = split(folder).ok_or_else(wrong)?;
    // A person may keep what programs write down elsewhere, by a link.
    let above = reach(files, &files.real(above)?)?;
    if files.facts(&above, last)?.is_none()
        && let Err(e) = files.make_folder(&above, last, 0o700)
        && e.raw_os_error() != Some(libc::EEXIST)
    {
        return Err(e);
    }
    files.append(&files.enter(&above, last)?, name, lines.as_bytes())
}
