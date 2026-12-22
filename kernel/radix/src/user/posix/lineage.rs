// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Lineages (Phase 23b, ADR 1097): who a process is and who started it,
//! as they were when it connected to a Unix socket whose listener asked
//! for them (radix-file(2)'s `keep_lineage` and `socket_lineage`).
//!
//! A lineage has an entry for the connecting process and one for each of
//! its parents, nearest first: whom it acts for, the terminal it is on and
//! whether it is in the foreground there, the file it runs, and how many
//! programs it has run. It is copied whole with the process tree locked,
//! so it shows one moment: a parent that ends, or a process that runs
//! another program, right after the connection was made changes nothing
//! in it.
//!
//! The kernel reports; it judges nothing. What a program file says of the
//! process that runs it is little: whoever made the process may hold every
//! right to it, and may have it run any file. A service that names its
//! clients therefore goes by who started a process, and takes a file's
//! word only for a process whose maker it trusts. The count of programs
//! run is part of that: a process that ran one program since it was made
//! runs what its maker chose, and one that ran more has been something
//! else before, whose helpers may still hold rights to it.
//!
//! A connection to a listener that did not ask costs one look at a flag.

use alloc::vec::Vec;

use radix_abi::errors::Kernel;
use radix_abi::file::{LINEAGE_MAX, LINEAGE_PATH_MAX, LineageEntry};
use radix_mm::Kmalloc;
use radix_vfs::{KArc, mem};

use super::{join, kmalloc, with_tree};
use crate::fs::{MapName, Opened};
use crate::net::firewall::Program;
use crate::user::account::{Account, AccountRef, Charge};
use crate::user::logins::Login;
use crate::user::process::{ProcessObject, ProcessRef};
use crate::user::{Result, error};

/// What a process runs, as its lineage tells it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ran {
    /// The file whose code its last `exec` ran: the interpreter, for a
    /// script. A child has its parent's until it runs its own.
    pub file: Program,
    /// How many programs it has run itself since it was made: 0 for a
    /// child that still runs its parent's.
    pub count: u32,
}

impl Ran {
    /// Of a process that has run no program by `exec`.
    pub const NONE: Ran = Ran { file: Program::NONE, count: 0 };

    /// Of a process a restore made (ADR 0957), whose record names no
    /// file: whoever restored it chose its memory, so it counts as one
    /// that has been another program before.
    pub const RESTORED: Ran = Ran { file: Program::NONE, count: 2 };

    /// It after an `exec` of `file`.
    pub fn next(self, file: Program) -> Ran {
        Ran { file, count: self.count.saturating_add(1) }
    }
}

/// One process of a lineage.
struct Entry {
    process: u64,
    user: u32,
    login: Login,
    /// The node number of its controlling terminal, 0 for none, and
    /// whether its process group is the terminal's foreground one.
    terminal: u64,
    foreground: bool,
    ran: Ran,
    /// The path the file was opened by; none if the kernel had no memory
    /// to keep it.
    path: Option<MapName>,
}

/// A process and its parents, as they were at one moment.
pub struct Lineage {
    /// The process, then its parent, and so on.
    entries: Vec<Entry, Kmalloc>,
    /// Whether there were more than [`LINEAGE_MAX`].
    cut: bool,
    /// What the entries and the paths they name take, charged to whoever
    /// asked last to keep the listener's lineages. A path is charged whole
    /// in each lineage that names it: any of them may be the last to.
    _charges: [Charge; 2],
}

/// An entry as programs read it: radix-file(2)'s LineageEntry.
pub type Record = [u8; LineageEntry::SIZE];

/// The most entries a lineage has.
const MOST: usize = LINEAGE_MAX as usize;

impl Lineage {
    /// `process`'s lineage as it is now, charged to `account`. Its own
    /// frame, so that what it is made of is off the stack of the connection
    /// it is made for.
    #[inline(never)]
    pub fn of(process: &ProcessRef, account: &AccountRef) -> Result<KArc<Lineage>> {
        let room = Account::charge(account, (MOST * size_of::<Entry>()) as u64)?;
        let mut entries = Vec::new_in(kmalloc());
        entries.try_reserve_exact(MOST).map_err(|_| error(Kernel::NoMemory))?;
        let cut = with_tree(|tree| -> Result<bool> {
            join(tree, process)?;
            let mut number = process.number();
            while let Some(member) = tree.get(number) {
                let entry = Entry::of(&member.handle, member.group, member.session);
                if entries.push_within_capacity(entry).is_err() {
                    return Ok(true);
                }
                // 0, a process with no parent, is no member's number.
                number = member.parent;
            }
            Ok(false)
        })?;
        let named = entries.iter().filter(|entry| entry.path.is_some()).count();
        let paths = Account::charge(account, (named * size_of::<Opened>()) as u64)?;
        mem::arc(Lineage { entries, cut, _charges: [room, paths] })
            .map_err(|_| error(Kernel::NoMemory))
    }

    /// How many entries it has.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether it stops short of the process's first ancestor.
    pub fn is_cut(&self) -> bool {
        self.cut
    }

    /// Its entries from number `first` on, as `socket_lineage` writes
    /// them.
    pub fn records(&self, first: usize) -> impl Iterator<Item = Record> + '_ {
        self.entries.iter().skip(first).map(Entry::record)
    }
}

impl Entry {
    /// `process`'s, a member of the tree in process group `group` and
    /// session `session`. With the tree locked, before the process's POSIX
    /// state.
    fn of(process: &ProcessObject, group: u64, session: u64) -> Entry {
        let (process_number, user, login) = (process.number(), process.user(), process.login());
        let posix = process.posix.lock();
        // The terminal it last had is still its own while it controls the
        // process's session.
        let terminal = posix.terminal.as_ref().filter(|tty| tty.session() == session);
        Entry {
            process: process_number,
            user,
            login,
            terminal: terminal.map_or(0, |tty| tty.id()),
            foreground: terminal.is_some_and(|tty| tty.foreground() == group),
            ran: posix.ran,
            path: posix.image.clone(),
        }
    }

    /// It as radix-file(2)'s LineageEntry.
    fn record(&self) -> Record {
        let mut record: Record = [0; LineageEntry::SIZE];
        let mut put = |at: usize, bytes: &[u8]| record[at..at + bytes.len()].copy_from_slice(bytes);
        put(LineageEntry::OFFSET_PROCESS, &self.process.to_le_bytes());
        put(LineageEntry::OFFSET_LOGIN, &self.login.number.to_le_bytes());
        put(LineageEntry::OFFSET_TERMINAL, &self.terminal.to_le_bytes());
        put(LineageEntry::OFFSET_MOUNT, &self.ran.file.mount.to_le_bytes());
        put(LineageEntry::OFFSET_FILE, &self.ran.file.id.to_le_bytes());
        put(LineageEntry::OFFSET_USER, &self.user.to_le_bytes());
        put(LineageEntry::OFFSET_PROGRAMS, &self.ran.count.to_le_bytes());
        put(LineageEntry::OFFSET_LOGIN_KIND, &[self.login.kind.raw()]);
        put(LineageEntry::OFFSET_FOREGROUND, &[u8::from(self.foreground)]);
        if let Some((path, cut)) = self.path.as_ref().and_then(|path| path.path()) {
            put(LineageEntry::OFFSET_PATH_LEN, &[path.len() as u8]);
            put(LineageEntry::OFFSET_PATH_CUT, &[u8::from(cut)]);
            put(LineageEntry::OFFSET_PATH, path);
        }
        record
    }
}

// The path a file was opened by fits its place in the record.
const _: () = assert!(crate::fs::OPENED_MAX == LINEAGE_PATH_MAX as usize);
