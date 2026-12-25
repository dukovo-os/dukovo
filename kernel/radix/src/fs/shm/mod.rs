// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `shm`: the memory filesystem on `/devices/shm` (ADR 0490), where
//! POSIX's `shm_open` and `sem_open` keep their files, and where System V
//! IPC's segments and semaphore sets live.
//!
//! A tmpfs file's pages are a page cache's, which no program maps: a
//! shared mapping of one cannot be made. A memory file's pages are a
//! [`SharedPages`] instead, the pages of a shared anonymous mapping, so
//! `mmap(MAP_SHARED)` of it maps the very pages every other process maps,
//! and `read` and `write` reach them by their frames. A page is made the
//! first time a program touches it, or `write` writes it, and reads of
//! one not made yet are zeros. The file's size is where its pages end: a
//! fault past it is SIGBUS, and cutting it short lets go of the pages
//! past the end and unmaps them from every space that maps them.
//!
//! One directory holds the files, flat, as `shm_open`'s names are: no
//! directory, link or device is made in it. Its root has mode 1777, as
//! Linux's `/dev/shm`, so that anyone makes files and only their owners
//! remove them. Its files' and segments' pages together may fill half of
//! memory, as a tmpfs may ([`Room`]), and it may hold a file for every
//! two pages of memory.
//!
//! Of extended attributes it keeps one, a node's owner record (ADR 0632,
//! [`RecordCell`]), so that what a container makes in its `/dev/shm` or
//! another memory filesystem of its own shows the owner and mode it was
//! made with, as on the container's disk.
//!
//! Memory files (`memfd`, radix-process(2)'s `memory_file`) are files of a
//! second filesystem of this kind, which no directory of any tree holds
//! ([`memory_file`]): a program with no `/devices/shm` in its sandbox has
//! them all the same. A memory file has no name in a directory, goes when
//! its last description and mapping go, and may be sealed ([`seal`]): its
//! [`SharedPages`] keep the seals, so that the mapping paths see them. Its
//! pages take from the room every memory file shares, and are charged to
//! its maker's domain too, so that what a container writes to one counts
//! against the container's memory limit, whoever holds the file later.
//!
//! The filesystem keeps System V IPC's objects too ([`ipc`]): a C library
//! names them through the directory capability of `/devices/shm`, so a
//! sandbox that has no `/devices/shm` has no System V IPC, and the
//! permissions of each object are checked against the name of the
//! capability it comes through (ADR 0214).
//!
//! A memory file with no name is no filesystem's (ADR 0851): each open
//! of `/devices/memory/new` ([`New`]) makes one, which its maker alone
//! holds, and hands on as it likes. Nothing looks it up, so a program
//! that has only that file of `/devices`, as a sandboxed app has, shares
//! memory with the programs it means to and reaches no other's. Its
//! pages are charged to the domain of the program that made it alone,
//! and take from no room.

pub mod ipc;

use core::any::Any;
use core::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use radix_abi::Status;
use radix_abi::address_space::PAGE_SIZE;
use radix_abi::errors::Kernel;
use radix_abi::file::Seals;
use radix_abi::process::MemoryFileFlags;
use radix_cap::{ObjectKind, Rights, SlotRef};
use radix_hal::UserMode;
use radix_mm::FRAMES;
use radix_sync::{Mutex, Once};
use radix_vfs::mount::{Location, MountRef};
use radix_vfs::owners::{self, OwnerRecord, RECORD_MAX};
use radix_vfs::path::check_name;
use radix_vfs::synthetic::device_stat;
use radix_vfs::{
    APPEND, Access, AccessChange, Error, FileSystem, FsInfo, FsKind, In, KArc, KVec, Kind, ListFn,
    Node, NodeRef, Out, Result, Setting, Stat, mem, next_id, now,
};

pub use ipc::{Attachment, SegmentRef};

use super::{FileObject, Opened};
use crate::Arch;
use crate::domains::DomainRef;
use crate::sched;
use crate::user::memory::{
    Lack, Room, RoomRef, SharedPages, SharedRef, has_writable_mapping, unmap_past, unshare_page,
};

/// The mode of the root: everyone makes files, and only a file's owner
/// removes it.
const ROOT_MODE: u16 = 0o1777;

/// The mode of a file with no name: its maker's alone.
const NAMELESS_MODE: u16 = 0o600;

/// The largest a file may be, as Linux's MAX_LFS_FILESIZE.
const MAX_SIZE: u64 = i64::MAX as u64;

/// The bytes a read or write copies at a time, through the stack.
const STEP: usize = 256;

/// The longest name `memory_file` takes, as Linux's: its NAME_MAX of 255
/// less the `memfd:` its path starts with.
const NAME_MAX: usize = 249;

/// The seals that forbid writing a file.
const WRITE_SEALS: Seals = Seals::WRITE.union(Seals::FUTURE_WRITE);

/// What every node of one memory filesystem shares.
struct Shared {
    /// The pages its files may hold together, and its segments too unless
    /// they have a room of their own.
    room: RoomRef,
    /// The most files it may hold, and the names of files past their
    /// first.
    max_files: u64,
    files: AtomicU64,
    next_id: AtomicU64,
    /// Its System V objects.
    ipc: ipc::IpcRef,
}

impl Shared {
    /// Counts one more file, or name, against the limit.
    fn count_file(&self) -> Result<()> {
        self.files
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |files| {
                (files < self.max_files).then_some(files + 1)
            })
            .map(drop)
            .map_err(|_| Error::NoSpace)
    }
}

/// A memory filesystem.
pub struct ShmFs {
    root: KArc<ShmDir>,
}

impl ShmFs {
    /// An empty memory filesystem whose files and segments may hold
    /// `max_pages` pages together, and which may hold `max_files` files.
    pub fn new(max_pages: u64, max_files: u64) -> Result<KArc<ShmFs>> {
        let room = Room::new(max_pages).map_err(|_| Error::NoMemory)?;
        ShmFs::in_room(room.clone(), room, max_files, None)
    }

    /// An empty memory filesystem whose files take their pages from `room`
    /// and whose segments take theirs from `segments`, and which may hold
    /// `max_files` files; `ipc_id` is its System V objects' id
    /// ([`ipc::Ipc::id`]).
    fn in_room(
        room: RoomRef,
        segments: RoomRef,
        max_files: u64,
        ipc_id: Option<u64>,
    ) -> Result<KArc<ShmFs>> {
        let ipc = ipc::Ipc::new(segments, ipc_id).map_err(|_| Error::NoMemory)?;
        let shared = mem::arc(Shared {
            room,
            max_files,
            files: AtomicU64::new(0),
            next_id: AtomicU64::new(2),
            ipc,
        })?;
        let created = now();
        let root = mem::arc(ShmDir {
            id: 1,
            created,
            accessed: AtomicU64::new(created),
            changed: AtomicU64::new(created),
            access: Mutex::new(Access { owner: 0, group: 0, mode: ROOT_MODE }),
            record: RecordCell::new(),
            entries: Mutex::new(Entries::new(created)),
            shared,
        })?;
        Ok(mem::arc(ShmFs { root })?)
    }
}

impl FileSystem for ShmFs {
    fn kind(&self) -> FsKind {
        FsKind::Shm
    }

    fn root(&self) -> NodeRef {
        self.root.clone()
    }

    fn info(&self) -> FsInfo {
        let shared = &self.root.shared;
        FsInfo {
            block_size: PAGE_SIZE as u32,
            blocks: shared.room.max(),
            free: shared.room.free(),
            files: shared.max_files,
            free_files: shared.max_files.saturating_sub(shared.files.load(Ordering::Relaxed)),
        }
    }

    // A file's last reference frees its pages, which takes only the frame
    // allocator's lock.
    fn light_drops(&self) -> bool {
        true
    }
}

/// The System V objects of the memory filesystem whose root is `node`;
/// `None` if `node` is no memory filesystem's root.
pub fn ipc_of(node: &NodeRef) -> Option<ipc::IpcRef> {
    radix_vfs::downcast::<ShmDir>(&**node).map(|dir| dir.shared.ipc.clone())
}

/// The shared pages of `node`, if it is a memory file: what a shared
/// mapping of it maps.
pub fn pages_of(node: &NodeRef) -> Option<SharedRef> {
    radix_vfs::downcast::<ShmFile>(&**node).map(|file| file.pages.clone())
}

/// A name in the directory, and its file.
struct Entry {
    /// When it was made, in the directory: a listing goes in this order.
    seq: u64,
    name: KVec<u8>,
    file: KArc<ShmFile>,
}

/// The directory's names: in the order they were made, which listings
/// follow (so that a name removed while a program lists the directory
/// makes it skip no other), with an index sorted by name.
struct Entries {
    list: KVec<Entry>,
    /// Indexes into `list`, sorted by the entries' names.
    by_name: KVec<u32>,
    next_seq: u64,
    modified: u64,
}

impl Entries {
    fn new(modified: u64) -> Entries {
        Entries { list: mem::vec(), by_name: mem::vec(), next_seq: 1, modified }
    }

    /// Where `name` is in `by_name`, or would go.
    fn find(&self, name: &str) -> core::result::Result<usize, usize> {
        self.by_name
            .binary_search_by(|&i| self.list[i as usize].name.as_slice().cmp(name.as_bytes()))
    }

    fn at(&self, at: usize) -> &Entry {
        &self.list[self.by_name[at] as usize]
    }

    /// Adds `file` as `name`, which [`Entries::find`] said goes at `at`.
    fn insert(&mut self, at: usize, name: &str, file: KArc<ShmFile>) -> Result<()> {
        let index = u32::try_from(self.list.len()).map_err(|_| Error::NoSpace)?;
        let name = mem::copy(name.as_bytes())?;
        // Room in both first, so that a failure changes nothing.
        self.by_name.try_reserve(1).map_err(|_| Error::NoMemory)?;
        mem::push(&mut self.list, Entry { seq: self.next_seq, name, file })?;
        self.next_seq += 1;
        mem::insert(&mut self.by_name, at, index)?;
        Ok(())
    }

    /// Takes out the entry at `at` in `by_name`.
    fn remove(&mut self, at: usize) -> Entry {
        let index = self.by_name.remove(at);
        for i in &mut self.by_name {
            if *i > index {
                *i -= 1;
            }
        }
        self.list.remove(index as usize)
    }
}

/// A node's owner record (ADR 0632): the attribute [`owners::RECORD`]
/// as it was set, which a capability with a user map shows in place of
/// the node's real owner, group and mode, and which a node made through
/// one is given. It is the only attribute a memory filesystem keeps, of
/// [`RECORD_MAX`] bytes at most, which a node holds as it holds its
/// access, charged to nothing. Any other name is [`Error::NotSupported`],
/// as `user.` attributes are on Linux's tmpfs before 6.6.
pub(super) struct RecordCell {
    value: Mutex<Option<Record>>,
}

/// The bytes of a record, as they were set.
#[derive(Clone, Copy)]
struct Record {
    bytes: [u8; RECORD_MAX],
    len: usize,
}

impl Record {
    fn bytes(&self) -> &[u8] {
        &self.bytes[..self.len]
    }
}

impl RecordCell {
    pub(super) fn new() -> RecordCell {
        RecordCell { value: Mutex::new(None) }
    }

    /// The record, if `name` is its name: [`Error::NoAttribute`] if the
    /// node has none.
    fn get(&self, name: &[u8]) -> Result<KVec<u8>> {
        only_record(name)?;
        let record = (*self.value.lock()).ok_or(Error::NoAttribute)?;
        Ok(mem::copy(record.bytes())?)
    }

    /// Sets the record to `value` as `how` says: [`Error::NoSpace`] for a
    /// value longer than any record.
    pub(super) fn set(&self, name: &[u8], value: &[u8], how: Setting) -> Result<()> {
        only_record(name)?;
        if value.len() > RECORD_MAX {
            return Err(Error::NoSpace);
        }
        let mut record = self.value.lock();
        match (record.is_some(), how) {
            (true, Setting::Create) => return Err(Error::Exists),
            (false, Setting::Replace) => return Err(Error::NoAttribute),
            _ => {}
        }
        let mut bytes = [0; RECORD_MAX];
        bytes[..value.len()].copy_from_slice(value);
        *record = Some(Record { bytes, len: value.len() });
        Ok(())
    }

    /// The record's name with a NUL after it, if the node has one.
    fn list(&self) -> Result<KVec<u8>> {
        let mut names = mem::vec();
        if self.value.lock().is_some() {
            mem::extend(&mut names, owners::RECORD)?;
            mem::extend(&mut names, &[0])?;
        }
        Ok(names)
    }

    fn remove(&self, name: &[u8]) -> Result<()> {
        only_record(name)?;
        self.value.lock().take().map(drop).ok_or(Error::NoAttribute)
    }

    /// What the record says, if it parses; read in place, as the mapped
    /// gate asks for it on every call through a map.
    pub(super) fn shown(&self) -> Option<OwnerRecord> {
        let record = (*self.value.lock())?;
        OwnerRecord::parse(record.bytes())
    }
}

/// Fails with [`Error::NotSupported`] for any name but the record's.
fn only_record(name: &[u8]) -> Result<()> {
    if name == owners::RECORD { Ok(()) } else { Err(Error::NotSupported) }
}

/// The directory of a memory filesystem: its root, and its only one.
pub struct ShmDir {
    id: u64,
    created: u64,
    accessed: AtomicU64,
    changed: AtomicU64,
    access: Mutex<Access>,
    record: RecordCell,
    entries: Mutex<Entries>,
    shared: KArc<Shared>,
}

impl ShmDir {
    /// Adds the name `name` for `file`: a new file, or with `again` one
    /// more name of one, which counts against the limit as a file does.
    fn add(&self, name: &str, file: KArc<ShmFile>, again: bool) -> Result<NodeRef> {
        check_name(name)?;
        let mut entries = self.entries.lock();
        let Err(at) = entries.find(name) else {
            return Err(Error::Exists);
        };
        if again {
            // A file whose names are all gone stays gone, as on Linux.
            if file.links.load(Ordering::Relaxed) == 0 {
                return Err(Error::NotFound);
            }
            self.shared.count_file()?;
        }
        if let Err(err) = entries.insert(at, name, file.clone()) {
            if again {
                self.shared.files.fetch_sub(1, Ordering::Relaxed);
            }
            return Err(err);
        }
        let time = now();
        entries.modified = time;
        file.links.fetch_add(1, Ordering::Relaxed);
        file.changed.store(time, Ordering::Relaxed);
        Ok(file)
    }
}

impl Node for ShmDir {
    fn stat(&self) -> Stat {
        let modified = self.entries.lock().modified;
        Stat {
            kind: Kind::Directory,
            size: 0,
            allocated: 0,
            id: self.id,
            created: self.created,
            modified,
            accessed: self.accessed.load(Ordering::Relaxed),
            changed: self.changed.load(Ordering::Relaxed).max(modified),
            links: 1,
            device: 0,
        }
    }

    fn kind(&self) -> Kind {
        Kind::Directory
    }

    fn lookup(&self, name: &str) -> Result<NodeRef> {
        let entries = self.entries.lock();
        let at = entries.find(name).map_err(|_| Error::NotFound)?;
        Ok(entries.at(at).file.clone())
    }

    fn access(&self) -> Access {
        *self.access.lock()
    }

    fn set_access(&self, change: &AccessChange) -> Result<()> {
        let mut access = self.access.lock();
        *access = change.apply(*access);
        self.changed.store(now(), Ordering::Relaxed);
        Ok(())
    }

    // Only files: `shm_open`'s names have no directories.
    fn create(&self, name: &str, kind: Kind, access: Access) -> Result<NodeRef> {
        if kind != Kind::File {
            return Err(Error::NotSupported);
        }
        check_name(name)?;
        self.shared.count_file()?;
        let file = match ShmFile::new(&self.shared, self.shared.room.clone(), access, false) {
            Ok(file) => file,
            Err(err) => {
                self.shared.files.fetch_sub(1, Ordering::Relaxed);
                return Err(err);
            }
        };
        // A file that could not be named goes, uncounting itself.
        self.add(name, file, false)
    }

    // A second name: `sem_open` publishes a semaphore's file with `link`.
    fn link(&self, name: &str, node: &NodeRef) -> Result<()> {
        let file = radix_vfs::downcast::<ShmFile>(&**node).ok_or(Error::CrossMount)?;
        // A file with no name is no filesystem's, and is given none.
        if !file.shared.as_ref().is_some_and(|shared| KArc::ptr_eq(shared, &self.shared)) {
            return Err(Error::CrossMount);
        }
        let file = file.me.get().and_then(alloc::sync::Weak::upgrade).ok_or(Error::NotFound)?;
        self.add(name, file, true).map(drop)
    }

    fn remove(&self, name: &str) -> Result<()> {
        check_name(name)?;
        let mut entries = self.entries.lock();
        let at = entries.find(name).map_err(|_| Error::NotFound)?;
        let entry = entries.remove(at);
        let time = now();
        entries.modified = time;
        drop(entries);
        entry.file.unnamed(time);
        Ok(())
    }

    fn move_entry(&self, from: &str, to_dir: &dyn Node, to: &str, replace: bool) -> Result<()> {
        check_name(from)?;
        check_name(to)?;
        let target = radix_vfs::downcast::<ShmDir>(to_dir).ok_or(Error::CrossMount)?;
        if !core::ptr::eq(self, target) {
            return Err(Error::CrossMount);
        }
        let mut entries = self.entries.lock();
        let at = entries.find(from).map_err(|_| Error::NotFound)?;
        if from == to {
            return if replace { Ok(()) } else { Err(Error::Exists) };
        }
        let moving = entries.at(at).file.clone();
        let time = now();
        let replaced = match entries.find(to) {
            Ok(_) if !replace => return Err(Error::Exists),
            Ok(old) => {
                // Two names of one file: nothing happens, as POSIX has it.
                if KArc::ptr_eq(&entries.at(old).file, &moving) {
                    return Ok(());
                }
                moving.changed.store(time, Ordering::Relaxed);
                let index = entries.by_name[old] as usize;
                let old_file = core::mem::replace(&mut entries.list[index].file, moving);
                let at = entries.find(from).map_err(|_| Error::NotFound)?;
                entries.remove(at);
                Some(old_file)
            }
            Err(to_at) => {
                // The entry keeps its place in listings; its name and its
                // place in the index change. The index loses one entry and
                // gains one, so it has room.
                let mut name = mem::copy(to.as_bytes())?;
                let index = entries.by_name.remove(at);
                let to_at = if to_at > at { to_at - 1 } else { to_at };
                mem::insert(&mut entries.by_name, to_at, index)?;
                core::mem::swap(&mut entries.list[index as usize].name, &mut name);
                moving.changed.store(time, Ordering::Relaxed);
                None
            }
        };
        entries.modified = time;
        drop(entries);
        if let Some(old) = replaced {
            old.unnamed(time);
        }
        Ok(())
    }

    fn list(&self, cursor: u64, f: ListFn<'_>) -> Result<()> {
        let entries = self.entries.lock();
        let from = entries.list.partition_point(|entry| entry.seq < cursor);
        for entry in &entries.list[from..] {
            let name = core::str::from_utf8(&entry.name).unwrap_or("");
            if !f(entry.seq + 1, name, Kind::File) {
                break;
            }
        }
        Ok(())
    }

    fn set_times(&self, accessed: Option<u64>, modified: Option<u64>) -> Result<()> {
        if let Some(accessed) = accessed {
            self.accessed.store(accessed, Ordering::Relaxed);
        }
        if let Some(modified) = modified {
            self.entries.lock().modified = modified;
        }
        self.changed.store(now(), Ordering::Relaxed);
        Ok(())
    }

    fn get_attribute(&self, name: &[u8]) -> Result<KVec<u8>> {
        self.record.get(name)
    }

    fn set_attribute(&self, name: &[u8], value: &[u8], how: Setting) -> Result<()> {
        self.record.set(name, value, how)?;
        self.changed.store(now(), Ordering::Relaxed);
        Ok(())
    }

    fn list_attributes(&self) -> Result<KVec<u8>> {
        self.record.list()
    }

    fn remove_attribute(&self, name: &[u8]) -> Result<()> {
        self.record.remove(name)?;
        self.changed.store(now(), Ordering::Relaxed);
        Ok(())
    }

    fn owner_record(&self) -> Option<OwnerRecord> {
        self.record.shown()
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// A memory file.
pub struct ShmFile {
    id: u64,
    created: u64,
    accessed: AtomicU64,
    modified: AtomicU64,
    changed: AtomicU64,
    /// How many names it has.
    links: AtomicU32,
    access: Mutex<Access>,
    record: RecordCell,
    /// Its size in bytes, which its pages end at.
    size: AtomicU64,
    /// Held while its size changes, and while it is written, so that a
    /// write past the end and a cut do not cross.
    resize: Mutex<()>,
    pages: SharedRef,
    /// The filesystem it is a file of, which counts it; none for a file
    /// with no name ([`New`]), which no directory names.
    shared: Option<KArc<Shared>>,
    /// Whether it takes seals: a memory file and one with no name do,
    /// one of `/devices/shm` does not.
    memfd: bool,
    /// Itself, so that `link` can name it again.
    me: radix_sync::Once<alloc::sync::Weak<ShmFile, radix_vfs::mem::Alloc>>,
}

impl ShmFile {
    /// An empty file of `shared`'s filesystem, counted there already, whose
    /// pages take from `room`; a memory file if `memfd`.
    fn new(
        shared: &KArc<Shared>,
        room: RoomRef,
        access: Access,
        memfd: bool,
    ) -> Result<KArc<ShmFile>> {
        let pages = SharedPages::in_room(room, 0).map_err(|_| Error::NoMemory)?;
        let id = shared.next_id.fetch_add(1, Ordering::Relaxed);
        Self::make(id, access, pages, Some(shared.clone()), memfd)
    }

    /// An empty file with no name, whose pages are charged to `maker`
    /// (ADR 0851), and which takes seals as a memory file does, so that
    /// its maker can seal it against the processes it hands it to
    /// (ADR 1079).
    fn nameless(maker: DomainRef, access: Access) -> Result<KArc<ShmFile>> {
        let pages = SharedPages::of_maker(maker).map_err(|_| Error::NoMemory)?;
        Self::make(next_id(), access, pages, None, true)
    }

    /// An empty file numbered `id`, whose pages are `pages`, of the
    /// filesystem `shared` or of none; a memory file, which takes seals, if
    /// `memfd`.
    fn make(
        id: u64,
        access: Access,
        pages: SharedRef,
        shared: Option<KArc<Shared>>,
        memfd: bool,
    ) -> Result<KArc<ShmFile>> {
        let created = now();
        let file = mem::arc(ShmFile {
            id,
            created,
            accessed: AtomicU64::new(created),
            modified: AtomicU64::new(created),
            changed: AtomicU64::new(created),
            links: AtomicU32::new(0),
            access: Mutex::new(access),
            record: RecordCell::new(),
            size: AtomicU64::new(0),
            resize: Mutex::new(()),
            pages,
            shared,
            memfd,
            me: radix_sync::Once::new(),
        })?;
        let _ = file.me.set(KArc::downgrade(&file));
        Ok(file)
    }

    /// It has lost a name at `time`. A name past its first gives back what
    /// it counted.
    fn unnamed(&self, time: u64) {
        if self.links.fetch_sub(1, Ordering::Relaxed) > 1
            && let Some(shared) = &self.shared
        {
            shared.files.fetch_sub(1, Ordering::Relaxed);
        }
        self.changed.store(time, Ordering::Relaxed);
    }

    /// Its contents changed at `time`.
    fn touched(&self, time: u64) {
        self.modified.store(time, Ordering::Relaxed);
        self.changed.store(time, Ordering::Relaxed);
    }

    /// Where a write from `offset` to `end` of a file of `size` bytes may
    /// end, its seals taken into account. Linux checks each page it
    /// writes: a file sealed with write or future_write takes no write,
    /// and one sealed with grow takes the pages that end inside it, then
    /// fails the one that would pass its end.
    ///
    /// # Errors
    ///
    /// [`Error::NotPermitted`] if the seals let it write nothing.
    fn writable_end(&self, offset: u64, end: u64, size: u64) -> Result<u64> {
        let seals = self.pages.seals();
        if seals.intersection(WRITE_SEALS) != Seals::NONE {
            return Err(Error::NotPermitted);
        }
        if !seals.contains(Seals::GROW) || end <= size {
            return Ok(end);
        }
        let whole_pages = size / PAGE_SIZE * PAGE_SIZE;
        if whole_pages <= offset { Err(Error::NotPermitted) } else { Ok(whole_pages) }
    }

    /// Adds the seals `add` and gives the file's seals; the contract of
    /// [`seal`].
    fn add_seals(&self, add: Seals) -> core::result::Result<Seals, Status> {
        // Held so that no write, resize or other seal runs meanwhile. The
        // lock order is this one, then the spaces' list and each space's
        // regions (in `has_writable_mapping`), as in `set_size`.
        let _resize = self.resize.lock();
        let seals = self.pages.seals();
        if add == Seals::NONE {
            return Ok(seals);
        }
        if seals.contains(Seals::SEAL) {
            return Err(Kernel::NotPermitted.status(0));
        }
        if add.contains(Seals::WRITE) && !seals.contains(Seals::WRITE) {
            // The seal is set before the look for mappings, and taken
            // back if one is found. A mapping made meanwhile reads the
            // seal with its space's regions locked and is refused or made
            // read-only, so none is made between the look and the seal; one
            // made before is in its space's regions when the look locks
            // them. A mapping refused for a seal that is taken back is
            // refused all the same, as when two programs race for it.
            self.pages.set_seals(seals.union(Seals::WRITE));
            if has_writable_mapping(&self.pages) {
                self.pages.set_seals(seals);
                return Err(Kernel::Busy.status(0));
            }
        }
        let seals = seals.union(add);
        self.pages.set_seals(seals);
        Ok(seals)
    }
}

impl Drop for ShmFile {
    fn drop(&mut self) {
        // Its pages go with the last of its mappings, uncharged then.
        if let Some(shared) = &self.shared {
            shared.files.fetch_sub(1, Ordering::Relaxed);
        }
    }
}

/// `/devices/memory/new`: opening it makes a memory file with no name
/// (ADR 0851), as Linux's `memfd_create` does with `MFD_ALLOW_SEALING`:
/// it takes seals (ADR 1079). The handle the open
/// returns is the one way to the file: it is a file as any of
/// `/devices/shm` is, sized, mapped shared, read and written, and gone
/// with the last handle and mapping of it.
///
/// The file belongs to the name the program that opened it acts for, with
/// mode 0600, and its pages are charged to that program's domain, so the
/// limit of a sandbox bounds what its program keeps in such files, and
/// what one program fills takes no room from another's.
pub struct New(pub u64);

impl Node for New {
    fn stat(&self) -> Stat {
        device_stat(self.0, Kind::CharDevice, 0)
    }

    fn kind(&self) -> Kind {
        Kind::CharDevice
    }

    fn open(&self, _want: u16) -> Result<Option<NodeRef>> {
        // Only a program opens it: the kernel's own opens make none.
        let thread = sched::running().ok_or(Error::NoDevice)?;
        let user = thread.user().ok_or(Error::NoDevice)?;
        let name = user.process.identity();
        let access = Access { owner: name.user, group: name.group, mode: NAMELESS_MODE };
        let maker = user.process.account().domain().clone();
        let file: NodeRef = ShmFile::nameless(maker, access)?;
        Ok(Some(file))
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// How many pages hold `size` bytes.
fn pages_for(size: u64) -> u64 {
    size.div_ceil(PAGE_SIZE)
}

impl Node for ShmFile {
    fn stat(&self) -> Stat {
        let modified = self.modified.load(Ordering::Relaxed);
        Stat {
            kind: Kind::File,
            size: self.size.load(Ordering::Acquire),
            allocated: self.pages.made() * PAGE_SIZE,
            id: self.id,
            created: self.created,
            modified,
            accessed: self.accessed.load(Ordering::Relaxed),
            changed: self.changed.load(Ordering::Relaxed).max(modified),
            links: self.links.load(Ordering::Relaxed),
            device: 0,
        }
    }

    fn kind(&self) -> Kind {
        Kind::File
    }

    fn access(&self) -> Access {
        *self.access.lock()
    }

    // As Linux's shmem_setattr: a file sealed with exec keeps its execute
    // bits.
    fn set_access(&self, change: &AccessChange) -> Result<()> {
        let mut access = self.access.lock();
        let changed = change.apply(*access);
        if self.pages.seals().contains(Seals::EXEC) && (changed.mode ^ access.mode) & 0o111 != 0 {
            return Err(Error::NotPermitted);
        }
        *access = changed;
        self.changed.store(now(), Ordering::Relaxed);
        Ok(())
    }

    fn read(&self, offset: u64, out: &mut dyn Out) -> Result<usize> {
        let size = self.size.load(Ordering::Acquire);
        if offset >= size {
            return Ok(0);
        }
        let len = (size - offset).min(out.len() as u64) as usize;
        let mut done = 0;
        while done < len {
            let at = offset + done as u64;
            let within = (at % PAGE_SIZE) as usize;
            let n = (PAGE_SIZE as usize - within).min(len - done);
            // A page not made reads as zeros, and is not made by reading.
            match self.pages.peek(at / PAGE_SIZE) {
                None => out.zero(done, n)?,
                Some(phys) => {
                    // The share taken keeps the page while it is copied;
                    // no lock is held, so the copy may fault.
                    let copied = copy_out(phys + within as u64, out, done, n);
                    unshare_page(phys);
                    copied?;
                }
            }
            done += n;
        }
        Ok(len)
    }

    fn write(&self, offset: u64, data: &dyn In) -> Result<usize> {
        let _resize = self.resize.lock();
        let size = self.size.load(Ordering::Acquire);
        let offset = if offset == APPEND { size } else { offset };
        let len = data.len() as u64;
        let end = offset.checked_add(len).filter(|&end| end <= MAX_SIZE).ok_or(Error::TooBig)?;
        if len == 0 {
            return Ok(0);
        }
        let end = self.writable_end(offset, end, size)?;
        let len = end - offset;
        self.pages.grow(pages_for(end));
        let mut done = 0u64;
        let mut failed = None;
        while done < len {
            let at = offset + done;
            let within = at % PAGE_SIZE;
            let n = (PAGE_SIZE - within).min(len - done);
            let phys = match self.pages.make(at / PAGE_SIZE) {
                Ok(phys) => phys,
                Err(Lack::NoMemory) => {
                    failed = Some(Error::NoMemory);
                    break;
                }
                Err(Lack::NoRoom | Lack::Past) => {
                    failed = Some(Error::NoSpace);
                    break;
                }
            };
            let copied = copy_in(data, done as usize, phys + within, n as usize);
            unshare_page(phys);
            if let Err(err) = copied {
                failed = Some(err);
                break;
            }
            done += n;
        }
        let written = offset + done;
        if written > size {
            self.size.store(written, Ordering::Release);
        }
        // Pages past what was written, which the growth above allowed,
        // are not the file's.
        let kept = size.max(written);
        if pages_for(kept) < pages_for(end) {
            self.pages.cut(pages_for(kept), kept);
        }
        match failed {
            Some(err) if done == 0 => Err(err),
            _ => {
                self.touched(now());
                Ok(done as usize)
            }
        }
    }

    fn set_size(&self, size: u64) -> Result<()> {
        if size > MAX_SIZE {
            return Err(Error::TooBig);
        }
        let _resize = self.resize.lock();
        let old = self.size.load(Ordering::Acquire);
        let seals = self.pages.seals();
        if (size < old && seals.contains(Seals::SHRINK))
            || (size > old && seals.contains(Seals::GROW))
        {
            return Err(Error::NotPermitted);
        }
        if size >= old {
            self.pages.grow(pages_for(size));
            self.size.store(size, Ordering::Release);
        } else {
            self.size.store(size, Ordering::Release);
            self.pages.cut(pages_for(size), size);
            unmap_past(&self.pages, pages_for(size));
        }
        self.touched(now());
        Ok(())
    }

    fn set_times(&self, accessed: Option<u64>, modified: Option<u64>) -> Result<()> {
        if let Some(accessed) = accessed {
            self.accessed.store(accessed, Ordering::Relaxed);
        }
        if let Some(modified) = modified {
            self.modified.store(modified, Ordering::Relaxed);
        }
        self.changed.store(now(), Ordering::Relaxed);
        Ok(())
    }

    fn get_attribute(&self, name: &[u8]) -> Result<KVec<u8>> {
        self.record.get(name)
    }

    fn set_attribute(&self, name: &[u8], value: &[u8], how: Setting) -> Result<()> {
        self.record.set(name, value, how)?;
        self.changed.store(now(), Ordering::Relaxed);
        Ok(())
    }

    fn list_attributes(&self) -> Result<KVec<u8>> {
        self.record.list()
    }

    fn remove_attribute(&self, name: &[u8]) -> Result<()> {
        self.record.remove(name)?;
        self.changed.store(now(), Ordering::Relaxed);
        Ok(())
    }

    fn owner_record(&self) -> Option<OwnerRecord> {
        self.record.shown()
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// Copies `len` bytes of RAM from `phys` to `out`, from its byte `at`: in
/// one copy to a program's memory, through the stack to any other.
fn copy_out(phys: u64, out: &mut dyn Out, at: usize, len: usize) -> Result<()> {
    if let Some(copied) = out.put_frames(at, phys, len) {
        return copied;
    }
    let mut buffer = [0u8; STEP];
    let mut done = 0;
    while done < len {
        let n = (len - done).min(STEP);
        Arch::read_frames(phys + done as u64, &mut buffer[..n]);
        out.put(at + done, &buffer[..n])?;
        done += n;
    }
    Ok(())
}

/// Copies `len` bytes of `data`, from its byte `at`, to RAM at `phys`: in
/// one copy from a program's memory, through the stack from any other.
fn copy_in(data: &dyn In, at: usize, phys: u64, len: usize) -> Result<()> {
    if let Some(copied) = data.get_frames(at, phys, len) {
        return copied;
    }
    let mut buffer = [0u8; STEP];
    let mut done = 0;
    while done < len {
        let n = (len - done).min(STEP);
        data.get(at + done, &mut buffer[..n])?;
        Arch::write_frames(phys + done as u64, &buffer[..n]);
        done += n;
    }
    Ok(())
}

/// What the memory files live in: a memory filesystem of its own that no
/// tree mounts, sized as `/devices/shm`, and the mount their locations
/// name.
struct MemoryFiles {
    fs: KArc<ShmFs>,
    mount: MountRef,
}

/// The memory filesystem of memory files, made when first needed.
fn memory_files() -> Result<&'static MemoryFiles> {
    static MEMORY_FILES: Once<MemoryFiles> = Once::new();
    if let Some(memory) = MEMORY_FILES.get() {
        return Ok(memory);
    }
    // As a tmpfs, and as `/devices/shm`: half of memory, and a file for
    // every two pages.
    let pages = FRAMES.managed_pages() / 2;
    let fs = ShmFs::new(pages, pages)?;
    let mount = radix_vfs::mount::Mount::detached(fs.clone(), "memfd")?;
    match MEMORY_FILES.set(MemoryFiles { fs, mount }) {
        Ok(memory) => {
            // Never unmounted, and every memory file holds it: counted on
            // each CPU for good, as the pipes' mount is.
            MountRef::count_on_cpus(&memory.mount);
            Ok(memory)
        }
        // Another thread made it first; this one's is dropped.
        Err(_) => MEMORY_FILES.get().ok_or(Error::NoMemory),
    }
}

/// A memory filesystem of its own, on a mount in no tree that walks go
/// through, and its root, for a view to attach (radix-directory(2)'s
/// `memory_filesystem`): a Linux view's `/dev/shm`, as a container's on
/// Linux is a tmpfs of its own. Its files and segments take their pages
/// from the memory files' room, so that however many of them are made,
/// they and every memory file hold no more than half of memory together,
/// and are charged to `domain`; each may hold as many files as
/// `/devices/shm`, as each tmpfs may.
///
/// Its files hold no more than `size` bytes together, rounded up to a
/// page; a `size` of 0 sets no limit of its own. Segments do not count
/// towards it: Linux keeps them in a filesystem of its own, so the 64 MiB
/// a container's `/dev/shm` usually has bounds no `shmget`.
///
/// # Errors
///
/// [`Error::NoMemory`] if the kernel's memory for it runs out.
pub fn apart(size: u64, domain: DomainRef) -> Result<(NodeRef, MountRef)> {
    let memory = &memory_files()?.fs.root.shared.room;
    let no_memory = |_| Error::NoMemory;
    let whole = Room::part(memory, u64::MAX, Some(domain)).map_err(no_memory)?;
    let files = match size.div_ceil(PAGE_SIZE) {
        0 => whole.clone(),
        pages => Room::part(&whole, pages, None).map_err(no_memory)?,
    };
    let id = crate::user::memberships::next_id();
    let fs = ShmFs::in_room(files, whole, FRAMES.managed_pages() / 2, Some(id))?;
    let root = fs.root();
    let mount = radix_vfs::mount::Mount::apart(fs, "shm")?;
    Ok((root, mount))
}

/// Makes a memory file for `user`'s process in slot `to` (radix-process(2)'s
/// `memory_file`): empty, open for reading and writing, in no directory,
/// with the path `/memfd:NAME (deleted)`. It has the mode 0777 and the
/// owner and group of the process, or with `no_exec` the mode 0666 and the
/// seal exec, as Linux's MFD_NOEXEC_SEAL; without `allow_sealing` it
/// begins sealed with seal. Its pages are charged to `domain`.
///
/// # Errors
///
/// EINVAL's status for a name of more than [`NAME_MAX`] bytes or with a
/// NUL in it, EFAULT's if it cannot be read, ENOSPC's if the filesystem
/// holds as many files as it may, and the slot's if the file cannot go
/// there.
#[inline(never)]
pub fn memory_file(
    user: &crate::user::UserRef,
    name: radix_abi::UserBuffer,
    to: u32,
    flags: MemoryFileFlags,
    domain: DomainRef,
) -> core::result::Result<(), Status> {
    let Some(len) = usize::try_from(name.len).ok().filter(|&len| len <= NAME_MAX) else {
        return Err(Kernel::InvalidArgument.status(0));
    };
    if !radix_ipc::range::user_bytes(name.address, name.len) {
        return Err(Kernel::BadAddress.status(0));
    }
    let mut bytes = [0u8; NAME_MAX];
    if !Arch::copy_from_user(&mut bytes[..len], name.address) {
        return Err(Kernel::BadAddress.status(0));
    }
    let name = &bytes[..len];
    if name.contains(&0) {
        return Err(Kernel::InvalidArgument.status(0));
    }
    let memory = memory_files().map_err(super::status)?;
    let no_exec = flags.contains(MemoryFileFlags::NO_EXEC);
    let seals = if no_exec {
        Seals::EXEC
    } else if flags.contains(MemoryFileFlags::ALLOW_SEALING) {
        Seals::NONE
    } else {
        Seals::SEAL
    };
    let identity = user.process.identity();
    let mode = if no_exec { 0o666 } else { 0o777 };
    let access = Access { owner: identity.user, group: identity.group, mode };
    let shared = &memory.fs.root.shared;
    let room = Room::part(&shared.room, u64::MAX, Some(domain))?;
    shared.count_file().map_err(super::status)?;
    let file = match ShmFile::new(shared, room, access, true) {
        Ok(file) => file,
        Err(err) => {
            shared.files.fetch_sub(1, Ordering::Relaxed);
            return Err(super::status(err));
        }
    };
    file.pages.set_seals(seals);
    // From here, the file uncounts itself when it goes, made or not.
    let node: NodeRef = file;
    let mut object = FileObject::new(Location::new(memory.mount.clone(), node), identity)
        .ok_or(Kernel::NoMemory.status(0))?;
    // Nothing else refers to the object yet.
    let Some(made) = alloc::sync::Arc::get_mut(&mut object) else {
        return Err(Kernel::NoMemory.status(0));
    };
    made.opened = Opened::verbatim(&[b"/memfd:", name, b" (deleted)"]);
    let rights = Rights::COPY.union(Rights::TRANSFER).union(Rights::READ).union(Rights::WRITE);
    crate::user::files::install_file(
        user,
        SlotRef::new(user.process.cspace(), to),
        ObjectKind::File,
        rights,
        object,
        flags.contains(MemoryFileFlags::CLOSE_ON_EXEC),
    )
}

/// Adds the seals `add` to the memory file `node` is, and gives its seals
/// (radix-file(2)'s `seal`); no `add` only reads them.
///
/// Write is added only if no space maps the file shared in a way that
/// may write (EBUSY's status if one does), and nothing is added once the
/// file is sealed with seal (EPERM's).
///
/// # Errors
///
/// EINVAL's status if `node` is no memory file, and those above.
pub fn seal(node: &NodeRef, add: Seals) -> core::result::Result<Seals, Status> {
    let file = radix_vfs::downcast::<ShmFile>(&**node)
        .filter(|file| file.memfd)
        .ok_or(Kernel::InvalidArgument.status(0))?;
    file.add_seals(add)
}
