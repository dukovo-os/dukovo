// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Pipes (Phase 8, radix-process(2)'s `pipe`): a buffer with a reading
//! end and a writing end. A pipe holds [`DEFAULT_CAPACITY`] bytes until
//! `pipe_size` (radix-file(2)) changes it.
//!
//! Each end is a node of its own on a filesystem that is mounted nowhere
//! (`pipefs`, [`radix_vfs::mount::Mount::detached`]), so a pipe's ends are file
//! descriptions like any other: capabilities to them are copied, passed
//! and inherited across `fork`, and the pipe learns that an end has gone
//! when the last description of it goes (the node's `Drop`). Reading takes
//! what is there, waiting while nothing is (unless the description is
//! non-blocking); once no writing end is left, an empty pipe reads as its
//! end. Writing waits for room: a write of up to [`ATOMIC`] bytes goes in
//! whole or not at all, so writers never mix their pieces, and a longer
//! one goes in as room comes. Writing to a pipe no end reads raises
//! SIGPIPE for the writing thread and fails with gone.
//!
//! The waits are the kernel's wait queue's, on the pipe's address; their
//! conditions read only the atomic counts kept beside the buffer. Copies
//! to and from the program's memory are made with the buffer's lock held:
//! it is a sleeping lock, so a page the copy needs may be made meanwhile.
//!
//! The pipes of a socket's connection carry files too (`socket`,
//! radix-file(2)'s `send_files`): a write may bring some, which ride on
//! its first byte. A read never goes past a byte that has files on it
//! unless it starts there, so the files come out with the bytes they were
//! sent with; a read that does not take them closes them. The pipe counts
//! the Unix sockets among them, which `socket`'s rule against sockets
//! that hold themselves open reads (ADR 0525).
//!
//! The pipes of a sequenced packet socket's connection keep the bounds
//! of the records written to them (ADR 0633): a write is one record, of 0
//! bytes or more, which goes in whole or waits, and a read takes one
//! record whole, losing what it has no room for. The files a write
//! brings ride on its record, by the record's number, as an empty one
//! has no byte to ride on.

use alloc::sync::Weak;
use alloc::vec::Vec;
use core::any::Any;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};

use radix_abi::Status;
use radix_abi::errors::{File as FileError, Kernel};
use radix_abi::file::{DATAGRAM_QUEUE_MAX, FILES_IN_FLIGHT_MAX, PIPE_SIZE_MAX};
use radix_abi::process::PipeFlags;
use radix_abi::signal::SIGPIPE;
use radix_cap::{ObjectKind, Rights, SlotRef};
use radix_mm::{Kmalloc, PAGE_SIZE};
use radix_sync::{Mutex, Once, SpinLock};
use radix_tty::Ring;
use radix_vfs::mount::{Location, MountRef};
use radix_vfs::synthetic::FixedDir;
use radix_vfs::{
    Access, FileSystem, FsInfo, FsKind, FsRef, In, KArc, Kind, Node, NodeRef, Out, Stat, mem,
    next_id,
};

use super::{Description, FileObject, FileRef};
use crate::sched::{self, wait::WaitCount};
use crate::user::Fifo;
use crate::user::names::Identity;
use crate::user::posix::poll::{self, Polled};
use crate::user::posix::signal::{Restart, interrupted};

/// How many bytes a new pipe holds, as on Linux.
pub const DEFAULT_CAPACITY: usize = 65536;

/// The most bytes a write puts in at once, unmixed with others: POSIX's
/// PIPE_BUF.
pub const ATOMIC: usize = 4096;

/// A file sent through a socket: a copy of a capability to it.
pub struct Passed {
    /// What the capability is to: a file or a directory.
    pub kind: ObjectKind,
    /// The rights it has.
    pub rights: Rights,
    /// The file or directory, private so that each copy is made by
    /// [`Passed::new`], which marks it sent.
    file: FileRef,
}

impl Passed {
    /// A copy of a capability to `file`, of `kind` with `rights`, on its
    /// way through a socket. `file` is marked sent first, before any
    /// receiver can hold it through an object of its own
    /// ([`FileObject::sent`]).
    pub fn new(kind: ObjectKind, rights: Rights, file: FileRef) -> Passed {
        file.note_sent();
        Passed { kind, rights, file }
    }

    /// The file or directory.
    pub fn file(&self) -> &FileRef {
        &self.file
    }
}

impl Drop for Passed {
    // The last reference to a Unix socket can be the one a queue holds,
    // and the socket's own queues can hold more sockets: dropping them in
    // place would go as deep as such a chain is long, on a kernel stack of
    // a few pages. The socket waits with the released objects instead,
    // which `fs::drop_deferred` drops one after another (ADR 0525).
    fn drop(&mut self) {
        if self.file.socket().is_some() {
            super::defer_drop(self.file.clone());
        }
    }
}

/// Files sent together.
pub type Files = alloc::vec::Vec<Passed, Kmalloc>;

/// How many of `files` are Unix sockets.
pub fn sockets_among(files: &Files) -> usize {
    files.iter().filter(|passed| passed.file.socket().is_some()).count()
}

/// Files riding on a byte of a pipe, or on a record of one that keeps
/// records' bounds.
struct Attachment {
    /// The byte's place in all that was ever written to the pipe, or the
    /// record's number among all written to it.
    at: u64,
    files: Files,
    /// How many of `files` are Unix sockets.
    sockets: usize,
}

/// A pipe's buffer, and the files riding on its bytes.
struct Buffer {
    ring: Ring<alloc::vec::Vec<u8, Kmalloc>>,
    /// How many bytes have been read from it in all: the place of the
    /// first byte in `ring`.
    taken: u64,
    /// The files riding on its bytes, in the order of their places.
    attachments: Fifo<Attachment>,
    /// The records it holds, if it keeps their bounds.
    records: Option<Records>,
}

impl Buffer {
    /// How many bytes a read may take, and whether files ride on the
    /// first: a read ends before the next byte files ride on.
    fn boundary(&self) -> (usize, bool) {
        let mut ahead = self.attachments.iter().map(|a| (a.at - self.taken) as usize);
        match ahead.next() {
            None => (usize::MAX, false),
            Some(0) => (ahead.next().unwrap_or(usize::MAX), true),
            Some(n) => (n, false),
        }
    }
}

/// The most records a pipe that keeps records' bounds holds at once: as
/// many as a Unix datagram socket's queue (DATAGRAM_QUEUE_MAX). Linux
/// bounds them by the memory each takes from the sender's buffer instead,
/// which holds a few hundred empty ones.
pub const RECORDS_MAX: usize = DATAGRAM_QUEUE_MAX as usize;

/// The lengths of the records a pipe holds, oldest first, for a socket
/// that keeps records' bounds (ADR 0633). It never grows: its room is
/// made with the pipe, so that a write allocates nothing for it under the
/// pipe's lock.
struct Records {
    /// A ring of [`RECORDS_MAX`] lengths.
    lengths: Vec<u32, Kmalloc>,
    /// Where the oldest is in `lengths`, and how many there are.
    first: usize,
    count: usize,
    /// How many records were read in all: the number of the oldest.
    taken: u64,
}

impl Records {
    fn new() -> Result<Records, Status> {
        let mut lengths = Vec::new_in(heap());
        lengths.try_reserve_exact(RECORDS_MAX).map_err(|_| Kernel::NoMemory.status(0))?;
        for _ in 0..RECORDS_MAX {
            // Room was reserved for every one.
            let _ = lengths.push_within_capacity(0);
        }
        Ok(Records { lengths, first: 0, count: 0, taken: 0 })
    }

    /// How many bytes the oldest holds, if there is one.
    fn front(&self) -> Option<usize> {
        (self.count > 0).then(|| self.lengths[self.first] as usize)
    }

    /// Takes the oldest.
    fn pop(&mut self) {
        if self.count > 0 {
            self.first = (self.first + 1) % RECORDS_MAX;
            self.count -= 1;
            self.taken += 1;
        }
    }

    /// Adds one of `len` bytes, there being fewer than [`RECORDS_MAX`],
    /// and returns its number.
    fn push(&mut self, len: usize) -> u64 {
        debug_assert!(self.count < RECORDS_MAX, "a record past the most a pipe holds");
        let at = (self.first + self.count) % RECORDS_MAX;
        self.lengths[at] = len as u32;
        self.count += 1;
        self.taken + self.count as u64 - 1
    }
}

/// Copies of `files`, which a peek gives while they stay riding on their
/// byte (or in a datagram, `socket`).
pub(super) fn copies(files: &Files) -> Result<Files, Status> {
    let mut copies = alloc::vec::Vec::new_in(heap());
    copies.try_reserve_exact(files.len()).map_err(|_| Kernel::NoMemory.status(0))?;
    for passed in files {
        let copy = Passed::new(passed.kind, passed.rights, passed.file.clone());
        // Room was reserved above.
        let _ = copies.push_within_capacity(copy);
    }
    Ok(copies)
}

/// The heap a pipe's memory comes from.
fn heap() -> Kmalloc {
    radix_mm::HEAP.with(radix_mm::Flags::MAY_SLEEP)
}

/// Zeroed storage for a buffer of `size` bytes.
pub(super) fn storage(size: usize) -> Result<Vec<u8, Kmalloc>, Status> {
    radix_mm::bytes::zeroed(size, heap()).map_err(|_| Kernel::NoMemory.status(0))
}

/// How many buffers of [`DEFAULT_CAPACITY`] bytes are kept once their
/// pipes are gone: sixteen Unix connections' worth, 2 MiB. Each
/// connection between Unix sockets is two pipes, and a FastCGI server
/// such as PHP-FPM takes a new connection for each request; with none
/// kept, each request had the heap make and zero 128 KiB (ADR 0655).
const SPARES: usize = 32;

/// The buffers kept, from pipes that are gone. A leaf lock, held only to
/// take a buffer or put one back, and never while the heap frees one.
static SPARE: SpinLock<[Option<Vec<u8, Kmalloc>>; SPARES]> =
    SpinLock::new([const { None }; SPARES]);

/// A buffer of [`DEFAULT_CAPACITY`] bytes for a new pipe: a spare one, or
/// one made from the heap, zeroed. What a spare held for the pipe it came
/// from stays out of reach: a ring reads only the bytes written to it
/// since it was made.
fn new_buffer() -> Result<Vec<u8, Kmalloc>, Status> {
    let spare = SPARE.lock().iter_mut().find_map(Option::take);
    spare.map_or_else(|| storage(DEFAULT_CAPACITY), Ok)
}

/// Keeps `buffer`, from a pipe that is gone or has a new buffer, if it is
/// of [`DEFAULT_CAPACITY`] bytes and there is room among the spares; else
/// it goes back to the heap.
fn keep(buffer: Vec<u8, Kmalloc>) {
    if buffer.len() != DEFAULT_CAPACITY {
        return;
    }
    let mut spare = SPARE.lock();
    if let Some(slot) = spare.iter_mut().find(|slot| slot.is_none()) {
        *slot = Some(buffer);
        return;
    }
    // Freed without the lock.
    drop(spare);
    drop(buffer);
}

/// A pipe.
// In the order written, so that what `poll` reads of it, its length,
// capacity and ends, shares a cache line.
#[repr(C)]
pub struct Pipe {
    /// How many bytes it holds, as the buffer says, for the waits.
    len: AtomicUsize,
    /// How many bytes its buffer holds, as the buffer says, for the waits:
    /// changed only with the buffer locked.
    capacity: AtomicUsize,
    /// How many reading and writing ends are open.
    readers: AtomicU32,
    writers: AtomicU32,
    /// How many records it holds, as the buffer says, for the waits: 0
    /// for a pipe that does not keep records' bounds.
    records: AtomicUsize,
    /// Its buffer.
    buffer: Mutex<Buffer>,
    /// How many files ride on its bytes.
    files: AtomicUsize,
    /// How many of those files are Unix sockets: changed only with the
    /// buffer locked, and raised only by a send that holds `socket`'s
    /// lock for sockets on their way (ADR 0525).
    sockets: AtomicUsize,
    /// Its number, which both ends' nodes show.
    id: u64,
    /// Its pollers.
    polled: Polled,
    /// Its waits: to read, to write, and a named pipe's open.
    waits: WaitCount,
    /// How many times an end was opened to read, and to write, one opened
    /// both ways counting in both: a named pipe's open that waits for the
    /// other kind waits for its count to change.
    opened: [AtomicU32; 2],
    /// For a named pipe, its node, kept while the pipe is open so that
    /// [`NAMED`] finds the pipe by the node's address.
    named: Option<NodeRef>,
    /// Whether it is a pipe of its own, plain or named, and not one of a
    /// Unix socket's pair: only then are the watches for reading among
    /// its pollers watches of its ends, which only what makes it readable
    /// makes ready ([`Pipe::emptied`]).
    own: bool,
    /// Whether it keeps the bounds of the records written to it: one of a
    /// sequenced packet socket's pair (ADR 0633).
    keeps_records: bool,
    /// Whether anything has been read from it or written to it, a
    /// restore's own bytes included: radix-file(2)'s `restore` changes
    /// only a pipe that is still as it was made.
    touched: AtomicBool,
}

/// A file riding on a pipe's bytes, as a checkpoint finds it (ADR 0957).
pub struct Riding {
    /// Its place: the byte, or for a pipe that keeps records' bounds the
    /// record, it rides on, counted from the first the pipe holds.
    pub place: u64,
    /// The file, and the rights it was sent with.
    pub file: FileRef,
    pub rights: Rights,
}

/// Pipes by the address of their node.
type ByNode = Vec<(usize, Weak<Pipe, Kmalloc>), Kmalloc>;

/// The named pipes open now, by the address of their node.
static NAMED: Mutex<Option<ByNode>> = Mutex::new(None);

impl Drop for Pipe {
    /// Its buffer is kept for a new pipe, if there is room among the
    /// spares.
    fn drop(&mut self) {
        let empty = Ring::new(Vec::new_in(heap()));
        let ring = core::mem::replace(&mut self.buffer.get_mut().ring, empty);
        keep(ring.into_inner());
    }
}

impl Pipe {
    /// A new, empty pipe, with one end reading it and one writing it.
    pub(super) fn new() -> Result<KArc<Pipe>, Status> {
        Pipe::with_ends(1, None, true, None)
    }

    /// A new, empty pipe for one way of a Unix socket's connection, with
    /// one end reading it and one writing it, which keeps the bounds of
    /// the records written to it if `records`.
    pub(super) fn of_socket(records: bool) -> Result<KArc<Pipe>, Status> {
        let records = if records { Some(Records::new()?) } else { None };
        Pipe::with_ends(1, None, false, records)
    }

    /// A new, empty pipe, with `ends` ends reading it and as many writing
    /// it, the pipe `named` is if any, whether it is a pipe of its `own`,
    /// and the `records` it keeps if it keeps their bounds.
    fn with_ends(
        ends: u32,
        named: Option<NodeRef>,
        own: bool,
        records: Option<Records>,
    ) -> Result<KArc<Pipe>, Status> {
        let keeps_records = records.is_some();
        let ring = Ring::new(new_buffer()?);
        let buffer = Buffer { ring, taken: 0, attachments: Fifo::new(), records };
        mem::arc(Pipe {
            buffer: Mutex::new(buffer),
            len: AtomicUsize::new(0),
            capacity: AtomicUsize::new(DEFAULT_CAPACITY),
            readers: AtomicU32::new(ends),
            writers: AtomicU32::new(ends),
            records: AtomicUsize::new(0),
            files: AtomicUsize::new(0),
            sockets: AtomicUsize::new(0),
            id: next_id(),
            polled: Polled::new(),
            waits: WaitCount::new(),
            opened: [AtomicU32::new(0), AtomicU32::new(0)],
            named,
            own,
            keeps_records,
            touched: AtomicBool::new(false),
        })
        .map_err(|_| Kernel::NoMemory.status(0))
    }

    fn key(&self) -> usize {
        core::ptr::from_ref::<Pipe>(self) as usize
    }

    /// How many bytes fit in a pipe that holds `len`. The length and the
    /// capacity are read apart, and a resize may shrink the buffer between
    /// the reads, but only to what it holds, so the true room is never
    /// negative.
    fn free_bytes(&self, len: usize) -> usize {
        self.capacity.load(Ordering::Acquire).saturating_sub(len)
    }

    /// Something changed: the waits look again, and so do its pollers.
    /// Each write calls it, and nobody waits on most: it takes the wait
    /// table's lock only when someone does.
    fn changed(&self) {
        self.waits.wake_all(self.key());
        // `wake_all` took the full barrier that `Polled::changed` would.
        self.polled.changed_by_rmw();
    }

    /// A read took bytes from it: the waits look again, and so do the
    /// watches and those of its pollers that ask for writing, for the
    /// room the read made. A poller that waits to read has nothing to
    /// find: a read makes no pipe readable, and ends neither side of a
    /// socket (ADR 0830).
    fn made_room(&self) {
        self.waits.wake_all(self.key());
        // `wake_all` took the full barrier that `Polled::changed` would.
        self.polled.made_room_by_rmw();
    }

    /// A read left it empty while some end still writes it: as
    /// [`Pipe::made_room`], but of the watches only those for writing
    /// look again. No watch for reading can be ready until something
    /// else changes it: a write, or the last writer's going (ADR 0777).
    fn emptied(&self) {
        self.waits.wake_all(self.key());
        // `wake_all` took the full barrier that `Polled::emptied_by_rmw`
        // would.
        self.polled.emptied_by_rmw();
    }

    /// A write put bytes in it: as [`Pipe::changed`]. A socket's writer
    /// has most often said what it had to and waits for the other end's
    /// answer, so the thread that this wakes to read may stay on the
    /// writer's CPU, where it runs as soon as the writer waits
    /// (`sched::maybe_handing_on`, ADR 0831). A pipe of its own is more
    /// often one stage of a pipeline feeding the next, which go on side
    /// by side: its reader is placed as any thread.
    fn wrote(&self) {
        if self.own {
            self.changed();
        } else {
            sched::maybe_handing_on(|| self.changed());
        }
    }

    /// Notes a read or a write: a load first, so that a pipe in use writes
    /// the shared word once.
    fn touch(&self) {
        if !self.touched.load(Ordering::Relaxed) {
            self.touched.store(true, Ordering::Relaxed);
        }
    }

    /// Whether anything has been read from it or written to it.
    pub fn touched(&self) -> bool {
        self.touched.load(Ordering::Relaxed)
    }

    /// What its pollers count themselves in.
    pub fn polled(&self) -> &Polled {
        &self.polled
    }

    /// The events `poll` finds on an end of it, as Linux's: a reading end
    /// is readable while it holds data, and hung up once no end writes it;
    /// a writing end is writable while [`ATOMIC`] bytes fit, and in error
    /// once no end reads it.
    pub fn events(&self, write: bool) -> u16 {
        let len = self.len.load(Ordering::Acquire);
        let mut events = 0;
        if write {
            if self.free_bytes(len) >= ATOMIC {
                events |= poll::WRITABLE;
            }
            if self.readers.load(Ordering::Acquire) == 0 {
                events |= poll::ERROR;
            }
        } else {
            if len > 0 {
                events |= poll::READABLE;
            }
            if self.writers.load(Ordering::Acquire) == 0 {
                events |= poll::HANG_UP;
            }
        }
        events
    }

    /// How many bytes it holds.
    pub fn len(&self) -> usize {
        self.len.load(Ordering::Acquire)
    }

    /// Whether a write of [`ATOMIC`] bytes would fit now. For a pipe that
    /// keeps records' bounds, whether it holds at most a quarter of what
    /// it can and room for another record, as Linux calls a sequenced
    /// packet socket writable while what it has sent is at most a quarter
    /// of its buffer: a write that such a poll lets through finds room
    /// for any record up to three quarters of the most, where room for an
    /// empty one alone would leave a bigger one to wait.
    pub fn has_room(&self) -> bool {
        let len = self.len.load(Ordering::Acquire);
        if self.keeps_records {
            return len <= self.capacity.load(Ordering::Acquire) / 4
                && self.records.load(Ordering::Acquire) < RECORDS_MAX;
        }
        self.free_bytes(len) >= ATOMIC
    }

    /// Whether a read would take something now: a byte, or for a pipe
    /// that keeps records' bounds a record, which may be empty.
    pub fn has_data(&self) -> bool {
        if self.keeps_records {
            self.records.load(Ordering::Acquire) > 0
        } else {
            self.len.load(Ordering::Acquire) > 0
        }
    }

    /// Whether it keeps the bounds of the records written to it.
    pub fn keeps_records(&self) -> bool {
        self.keeps_records
    }

    /// Its size: how many bytes it can hold, as F_GETPIPE_SZ gives it.
    pub fn size(&self) -> usize {
        self.capacity.load(Ordering::Acquire)
    }

    /// Changes its size to `size` bytes, rounded up to a power of two of at
    /// least a page, as Linux's F_SETPIPE_SZ does, and returns the size it
    /// has now. The bytes it holds stay in order, with the files riding on
    /// them. A pipe that grows can be written to at once, so its waiters
    /// and pollers look again.
    ///
    /// # Errors
    ///
    /// Fails with `invalid_argument` for a `size` past 2^31, with
    /// `not_permitted` for growing the pipe past [`PIPE_SIZE_MAX`] (Radix
    /// has no privilege that lifts it), with `busy` for a size smaller than
    /// what the pipe holds, and with `no_memory` if there is none for the
    /// new buffer.
    pub fn resize(&self, size: u64) -> Result<usize, Status> {
        if size > 1 << 31 {
            return Err(Kernel::InvalidArgument.status(0));
        }
        let wanted = (size as usize).max(PAGE_SIZE).next_power_of_two();
        // No pipe is ever larger than PIPE_SIZE_MAX, so a size past it
        // always grows the pipe. Refusing it here, before the new buffer is
        // made, keeps a request for 2 GiB from being allocated first.
        if wanted > PIPE_SIZE_MAX as usize {
            return Err(Kernel::NotPermitted.status(0));
        }
        // Made before the buffer is locked: the allocation may sleep.
        let fresh = storage(wanted)?;
        let mut buffer = self.buffer.lock();
        if buffer.ring.len() > wanted {
            return Err(Kernel::Busy.status(0));
        }
        if wanted == buffer.ring.capacity() {
            return Ok(wanted);
        }
        let mut ring = Ring::new(fresh);
        let held = buffer.ring.len();
        // The sink cannot fail, and the new ring has room for all of it.
        let _ = buffer.ring.read_with::<()>(held, &mut |run| {
            ring.push(run);
            Ok(())
        });
        let old = core::mem::replace(&mut buffer.ring, ring);
        self.capacity.store(wanted, Ordering::Release);
        drop(buffer);
        keep(old.into_inner());
        self.changed();
        Ok(wanted)
    }

    /// Its number, which both ends' nodes show.
    pub fn id(&self) -> u64 {
        self.id
    }

    /// Whether it is a named pipe.
    pub fn is_named(&self) -> bool {
        self.named.is_some()
    }

    /// The node of the filesystem a named pipe is, which says who may open
    /// it to write.
    pub fn named_node(&self) -> Option<&NodeRef> {
        self.named.as_ref()
    }

    /// How many files ride on its bytes.
    pub fn riding(&self) -> usize {
        self.files.load(Ordering::Acquire)
    }

    /// What a checkpoint keeps of what it holds (ADR 0957), oldest first:
    /// its bytes, copied to `bytes`, the lengths of its records, if it
    /// keeps their bounds, to `records`, and the files riding on them to
    /// `riding`. Each was given room for them all before, as nothing is
    /// allocated with the pipe locked: busy if one was not, as a pipe of a
    /// settled domain does not change.
    pub fn snapshot(
        &self,
        bytes: &mut Vec<u8, Kmalloc>,
        records: &mut Vec<u64, Kmalloc>,
        riding: &mut Vec<Riding, Kmalloc>,
    ) -> Result<(), Status> {
        let buffer = self.buffer.lock();
        let len = buffer.ring.len();
        let count = buffer.records.as_ref().map_or(0, |records| records.count);
        let files: usize = buffer.attachments.iter().map(|a| a.files.len()).sum();
        if bytes.capacity() - bytes.len() < len
            || records.capacity() - records.len() < count
            || riding.capacity() - riding.len() < files
        {
            return Err(Kernel::Busy.status(0));
        }
        // Room was made for them all above.
        let _ = buffer.ring.peek_with::<()>(len, &mut |run| {
            for &byte in run {
                let _ = bytes.push_within_capacity(byte);
            }
            Ok(())
        });
        let first = match &buffer.records {
            Some(kept) => {
                for at in 0..kept.count {
                    let length = kept.lengths[(kept.first + at) % RECORDS_MAX];
                    let _ = records.push_within_capacity(u64::from(length));
                }
                kept.taken
            }
            None => buffer.taken,
        };
        for attachment in buffer.attachments.iter() {
            for passed in &attachment.files {
                let place = attachment.at - first;
                let file = passed.file.clone();
                let _ = riding.push_within_capacity(Riding { place, file, rights: passed.rights });
            }
        }
        Ok(())
    }

    /// How many Unix sockets ride on its bytes.
    pub(super) fn sockets(&self) -> usize {
        self.sockets.load(Ordering::Acquire)
    }

    /// How many ends read it, and how many write it.
    pub fn readers(&self) -> u32 {
        self.readers.load(Ordering::Acquire)
    }

    pub fn writers(&self) -> u32 {
        self.writers.load(Ordering::Acquire)
    }

    /// Whether a read that finds nothing is at the end: no end writes it
    /// any more, or it is one way of a socket whose own end was shut for
    /// reading, perhaps while the read waited.
    fn read_is_over(&self) -> bool {
        self.writers() == 0 || (!self.own && self.readers() == 0)
    }

    /// Whether a write can never go in: no end reads it any more, or it is
    /// one way of a socket whose own end was shut for writing, perhaps
    /// while the write waited.
    fn write_is_over(&self) -> bool {
        self.readers() == 0 || (!self.own && self.writers() == 0)
    }

    /// A reading end has gone. Once none is left, the files riding on
    /// its bytes, which no one can read now, are closed.
    pub(super) fn close_reader(&self) {
        if self.readers.fetch_sub(1, Ordering::AcqRel) == 1 {
            let unread = {
                let mut buffer = self.buffer.lock();
                self.files.store(0, Ordering::Release);
                self.sockets.store(0, Ordering::Release);
                buffer.attachments.take()
            };
            drop(unread);
        }
        self.changed();
    }

    /// A writing end has gone.
    pub(super) fn close_writer(&self) {
        self.writers.fetch_sub(1, Ordering::AcqRel);
        self.changed();
    }

    /// Reads up to `out.len()` bytes into `out`, waiting for some unless
    /// `non_blocking`; returns 0 once no writer is left. Files that came
    /// with what it read are closed.
    pub fn read(&self, out: &mut dyn Out, non_blocking: bool) -> Result<usize, Status> {
        self.read_files(out, non_blocking).map(|(read, _)| read)
    }

    /// Reads as [`Pipe::read`] does, and returns the files that came with
    /// what it read, if any did: a read that starts at a byte files ride
    /// on takes them, and one that does not ends before such a byte.
    pub fn read_files(
        &self,
        out: &mut dyn Out,
        non_blocking: bool,
    ) -> Result<(usize, Option<Files>), Status> {
        self.take(out, non_blocking, false)
    }

    /// Reads as [`Pipe::read_files`] does, but leaves what it read for the
    /// next read: a socket's MSG_PEEK (ADR 0341). Files that ride on the
    /// first byte come all the same, as copies, as on Linux, and stay
    /// riding on it.
    pub fn peek_files(
        &self,
        out: &mut dyn Out,
        non_blocking: bool,
    ) -> Result<(usize, Option<Files>), Status> {
        self.take(out, non_blocking, true)
    }

    /// [`Pipe::read_files`], or with `peek` [`Pipe::peek_files`].
    #[inline(always)]
    fn take(
        &self,
        out: &mut dyn Out,
        non_blocking: bool,
        peek: bool,
    ) -> Result<(usize, Option<Files>), Status> {
        self.touch();
        let want = out.len();
        if want == 0 {
            return Ok((0, None));
        }
        loop {
            {
                let mut buffer = self.buffer.lock();
                if !buffer.ring.is_empty() {
                    let (most, with_files) = buffer.boundary();
                    let mut at = 0;
                    let mut sink = |run: &[u8]| {
                        out.put(at, run)?;
                        at += run.len();
                        Ok::<(), radix_vfs::Error>(())
                    };
                    if peek {
                        let read = buffer.ring.peek_with(want.min(most), &mut sink);
                        let files = match buffer.attachments.iter().next() {
                            Some(attachment) if with_files && matches!(read, Ok(1..)) => {
                                Some(copies(&attachment.files)?)
                            }
                            _ => None,
                        };
                        return read.map(|read| (read, files)).map_err(super::status);
                    }
                    let read = buffer.ring.read_with(want.min(most), &mut sink);
                    let taken = *read.as_ref().unwrap_or(&0);
                    buffer.taken += taken as u64;
                    let attachment =
                        if with_files && taken > 0 { buffer.attachments.pop_front() } else { None };
                    let files = attachment.map(|attachment| {
                        self.files.fetch_sub(attachment.files.len(), Ordering::AcqRel);
                        self.sockets.fetch_sub(attachment.sockets, Ordering::AcqRel);
                        attachment.files
                    });
                    self.len.store(buffer.ring.len(), Ordering::Release);
                    // A writer's going after this load makes its own change.
                    let emptied = self.own
                        && buffer.ring.is_empty()
                        && self.writers.load(Ordering::Acquire) > 0;
                    drop(buffer);
                    if emptied {
                        self.emptied();
                    } else {
                        self.made_room();
                    }
                    return read.map(|read| (read, files)).map_err(super::status);
                }
                if self.read_is_over() {
                    return Ok((0, None));
                }
            }
            if non_blocking {
                return Err(Kernel::WouldBlock.status(0));
            }
            self.waits.wait_until(self.key(), "pipe read", || {
                self.len.load(Ordering::Acquire) > 0 || self.read_is_over() || sched::interrupted()
            });
            if sched::interrupted() && self.len.load(Ordering::Acquire) == 0 {
                return Err(interrupted(Restart::Always));
            }
        }
    }

    /// Takes the next record whole, from a pipe that keeps records' bounds
    /// (ADR 0633): as much of it as `out` has room for goes there, and the
    /// rest is lost; with `peek`, all of it stays for the next read, and
    /// copies of the files riding on it come, as on Linux. Waits for a
    /// record unless `non_blocking`; once no writer is left and none
    /// waits, takes nothing. Returns how many bytes went into `out`, how
    /// many the record held, and the files that rode on it. A copy to
    /// `out` that fails leaves the record where it was.
    pub fn read_record(
        &self,
        out: &mut dyn Out,
        non_blocking: bool,
        peek: bool,
    ) -> Result<(usize, usize, Option<Files>), Status> {
        self.touch();
        loop {
            {
                let mut buffer = self.buffer.lock();
                let Buffer { ring, attachments, records, .. } = &mut *buffer;
                let records = records.as_mut().ok_or(Kernel::InvalidArgument.status(0))?;
                if let Some(size) = records.front() {
                    let wanted = size.min(out.len());
                    let mut at = 0;
                    let copied = ring.peek_with(wanted, &mut |run| {
                        out.put(at, run)?;
                        at += run.len();
                        Ok::<(), radix_vfs::Error>(())
                    });
                    match copied {
                        Ok(copied) if copied == wanted => {}
                        // A later run of the program's buffer was out of
                        // reach.
                        Ok(_) => return Err(Kernel::BadAddress.status(0)),
                        Err(err) => return Err(super::status(err)),
                    }
                    let rides = attachments.front().is_some_and(|a| a.at == records.taken);
                    if peek {
                        let files = match attachments.front() {
                            Some(attachment) if rides => Some(copies(&attachment.files)?),
                            _ => None,
                        };
                        return Ok((wanted, size, files));
                    }
                    ring.skip(size);
                    records.pop();
                    let attachment = if rides { attachments.pop_front() } else { None };
                    let files = attachment.map(|attachment| {
                        self.files.fetch_sub(attachment.files.len(), Ordering::AcqRel);
                        self.sockets.fetch_sub(attachment.sockets, Ordering::AcqRel);
                        attachment.files
                    });
                    self.len.store(ring.len(), Ordering::Release);
                    self.records.store(records.count, Ordering::Release);
                    drop(buffer);
                    self.changed();
                    return Ok((wanted, size, files));
                }
                if self.read_is_over() {
                    return Ok((0, 0, None));
                }
            }
            if non_blocking {
                return Err(Kernel::WouldBlock.status(0));
            }
            self.waits.wait_until(self.key(), "pipe read", || {
                self.records.load(Ordering::Acquire) > 0
                    || self.read_is_over()
                    || sched::interrupted()
            });
            if sched::interrupted() && self.records.load(Ordering::Acquire) == 0 {
                return Err(interrupted(Restart::Always));
            }
        }
    }

    /// Writes `data`, waiting for room unless `non_blocking`; returns how
    /// many bytes went in, all of them unless a wait was cut short after
    /// some had. With no reader left, it fails with gone, and with
    /// `signal` raises SIGPIPE for the writing thread first.
    pub fn write(&self, data: &dyn In, non_blocking: bool, signal: bool) -> Result<usize, Status> {
        self.write_files(data, None, non_blocking, signal)
    }

    /// Writes as [`Pipe::write`] does, with `files` riding on the first
    /// byte of `data`; fails with too_many if they would make more than
    /// FILES_IN_FLIGHT_MAX on their way. Files that do not go in are
    /// closed.
    pub fn write_files(
        &self,
        data: &dyn In,
        files: Option<Files>,
        non_blocking: bool,
        signal: bool,
    ) -> Result<usize, Status> {
        let mut files = files;
        self.put(data, &mut files, None, non_blocking, signal, &mut |_| Ok(()))
    }

    /// Writes `data`, of at most [`ATOMIC`] bytes, whole and at once, with
    /// `files` riding on its first byte, if `admit` lets the files in:
    /// for `socket`'s sends of Unix sockets, whose rule against sockets
    /// that hold themselves open must look at the queues while nothing
    /// else can send a socket (ADR 0525). `admit` runs with the buffer
    /// locked, just before the files go in, and nothing else does. Fails
    /// with would_block while `data` does not fit, leaving `files` as
    /// they were for the send to try again after [`Pipe::wait_writable`];
    /// with what `admit` fails with, leaving them too.
    pub(super) fn write_admitted(
        &self,
        data: &dyn In,
        files: &mut Option<Files>,
        signal: bool,
        admit: &mut dyn FnMut(&Files) -> Result<(), Status>,
    ) -> Result<usize, Status> {
        debug_assert!(data.len() <= ATOMIC);
        self.put(data, files, None, true, signal, admit)
    }

    /// Waits until a write of `len` bytes would put some in at once, as
    /// [`Pipe::write_files`] waits, or a record of `len` bytes would go in
    /// whole, as [`Pipe::write_record`] waits, or until no end reads the
    /// pipe.
    pub(super) fn wait_writable(&self, len: usize) -> Result<(), Status> {
        let room = if len <= ATOMIC || self.keeps_records { len } else { 1 };
        self.waits.wait_until(self.key(), "pipe write", || {
            (self.free_bytes(self.len.load(Ordering::Acquire)) >= room
                && (!self.keeps_records || self.records.load(Ordering::Acquire) < RECORDS_MAX))
                || self.write_is_over()
                || sched::interrupted()
        });
        if sched::interrupted() {
            return Err(interrupted(Restart::Always));
        }
        Ok(())
    }

    /// Writes `data` whole, however long it is, as the kernel writes a
    /// trace's records (`trace`): waits, unless `non_blocking`, until it
    /// fits with `keep` bytes still free after it. Fails with gone once no
    /// end reads the pipe, without SIGPIPE, and with would_block if the
    /// pipe is too small to ever hold it, as its reader may make it.
    pub(super) fn write_keeping(
        &self,
        data: &dyn In,
        keep: usize,
        non_blocking: bool,
    ) -> Result<usize, Status> {
        self.put(data, &mut None, Some(keep), non_blocking, false, &mut |_| Ok(()))
    }

    /// [`Pipe::write_files`]. With `keep`, a write longer than [`ATOMIC`]
    /// goes in whole too, leaving `keep` bytes free after it. `files` stay
    /// where they are until they go in with the first byte written, once
    /// `admit` has let them in.
    fn put(
        &self,
        data: &dyn In,
        files: &mut Option<Files>,
        keep: Option<usize>,
        non_blocking: bool,
        signal: bool,
        admit: &mut dyn FnMut(&Files) -> Result<(), Status>,
    ) -> Result<usize, Status> {
        self.touch();
        let total = data.len();
        if total == 0 {
            return Ok(0);
        }
        let atomic = total <= ATOMIC || keep.is_some();
        let keep = keep.unwrap_or(0);
        let mut done = 0;
        while done < total {
            {
                let mut buffer = self.buffer.lock();
                if self.write_is_over() {
                    drop(buffer);
                    return broken(done, signal);
                }
                let left = total - done;
                let free = buffer.ring.free();
                if (atomic && free >= left + keep) || (!atomic && free > 0) {
                    // The files go with the first piece written.
                    if let Some(sent) = files.as_ref().filter(|sent| !sent.is_empty()) {
                        let flying = self.files.load(Ordering::Acquire);
                        if flying + sent.len() > FILES_IN_FLIGHT_MAX as usize {
                            return Err(Kernel::TooMany.status(0));
                        }
                        if !buffer.attachments.reserve_one() {
                            return Err(Kernel::NoMemory.status(0));
                        }
                        admit(sent)?;
                    }
                    let place = buffer.taken + buffer.ring.len() as u64;
                    let mut at = done;
                    let wrote = buffer.ring.write_with(left, &mut |run| {
                        data.get(at, run)?;
                        at += run.len();
                        Ok::<(), radix_vfs::Error>(())
                    });
                    if let Ok(1..) = wrote
                        && let Some(files) = files.take()
                    {
                        self.files.fetch_add(files.len(), Ordering::AcqRel);
                        let sockets = sockets_among(&files);
                        self.sockets.fetch_add(sockets, Ordering::AcqRel);
                        // Room was reserved above.
                        let attachment = Attachment { at: place, files, sockets };
                        let _ = buffer.attachments.push_back(attachment);
                    }
                    self.len.store(buffer.ring.len(), Ordering::Release);
                    drop(buffer);
                    self.wrote();
                    match wrote {
                        Ok(n) => done += n,
                        Err(err) if done == 0 => return Err(super::status(err)),
                        Err(_) => return Ok(done),
                    }
                    continue;
                }
                // No reading would make room for it. Without `keep`, a pipe
                // holds ATOMIC bytes at any size it can have.
                if atomic && buffer.ring.capacity() < left + keep {
                    return Err(Kernel::WouldBlock.status(0));
                }
            }
            if non_blocking {
                return if done > 0 { Ok(done) } else { Err(Kernel::WouldBlock.status(0)) };
            }
            let room = if atomic { total - done + keep } else { 1 };
            self.waits.wait_until(self.key(), "pipe write", || {
                self.free_bytes(self.len.load(Ordering::Acquire)) >= room
                    || self.capacity.load(Ordering::Acquire) < room
                    || self.write_is_over()
                    || sched::interrupted()
            });
            if sched::interrupted() {
                return if done > 0 { Ok(done) } else { Err(interrupted(Restart::Always)) };
            }
        }
        Ok(done)
    }

    /// Writes `data` as one record, with `files` riding on it, to a pipe
    /// that keeps records' bounds (ADR 0633): whole, waiting unless
    /// `non_blocking` until it fits and the pipe holds fewer than
    /// [`RECORDS_MAX`] records. Returns how many bytes went in, all of
    /// them. Fails with message_too_long for a record larger than the
    /// pipe can hold, with too_many as [`Pipe::write_files`] does, and
    /// with gone once no end reads the pipe, never raising SIGPIPE, as
    /// Linux's sequenced packet sockets do not. A copy from `data` that
    /// fails takes back what went in. Files that do not go in are closed.
    pub fn write_record(
        &self,
        data: &dyn In,
        files: Option<Files>,
        non_blocking: bool,
    ) -> Result<usize, Status> {
        let mut files = files;
        self.put_record(data, &mut files, non_blocking, &mut |_| Ok(()))
    }

    /// Writes `data` as one record, whole and at once, with `files` riding
    /// on it, if `admit` lets them in, as [`Pipe::write_admitted`] does
    /// for a stream: fails with would_block while it does not fit,
    /// leaving `files` as they were for the send to try again after
    /// [`Pipe::wait_writable`]; with what `admit` fails with, leaving them
    /// too.
    pub(super) fn write_record_admitted(
        &self,
        data: &dyn In,
        files: &mut Option<Files>,
        admit: &mut dyn FnMut(&Files) -> Result<(), Status>,
    ) -> Result<usize, Status> {
        self.put_record(data, files, true, admit)
    }

    /// [`Pipe::write_record`]. `files` stay where they are until they go
    /// in with the record, once `admit` has let them in.
    fn put_record(
        &self,
        data: &dyn In,
        files: &mut Option<Files>,
        non_blocking: bool,
        admit: &mut dyn FnMut(&Files) -> Result<(), Status>,
    ) -> Result<usize, Status> {
        self.touch();
        let size = data.len();
        loop {
            {
                let mut buffer = self.buffer.lock();
                if self.write_is_over() {
                    drop(buffer);
                    return broken(0, false);
                }
                let Buffer { ring, attachments, records, .. } = &mut *buffer;
                let records = records.as_mut().ok_or(Kernel::InvalidArgument.status(0))?;
                if size > ring.capacity() {
                    return Err(Kernel::MessageTooLong.status(0));
                }
                if ring.free() >= size && records.count < RECORDS_MAX {
                    if let Some(sent) = files.as_ref().filter(|sent| !sent.is_empty()) {
                        let flying = self.files.load(Ordering::Acquire);
                        if flying + sent.len() > FILES_IN_FLIGHT_MAX as usize {
                            return Err(Kernel::TooMany.status(0));
                        }
                        if !attachments.reserve_one() {
                            return Err(Kernel::NoMemory.status(0));
                        }
                        admit(sent)?;
                    }
                    let mut at = 0;
                    let wrote = ring.write_with(size, &mut |run| {
                        data.get(at, run)?;
                        at += run.len();
                        Ok::<(), radix_vfs::Error>(())
                    });
                    match wrote {
                        Ok(wrote) if wrote == size => {}
                        // A later run of the program's data was out of
                        // reach: the record goes in whole or not at all.
                        Ok(wrote) => {
                            ring.unwrite(wrote);
                            return Err(Kernel::BadAddress.status(0));
                        }
                        Err(err) => return Err(super::status(err)),
                    }
                    let number = records.push(size);
                    if let Some(files) = files.take().filter(|files| !files.is_empty()) {
                        self.files.fetch_add(files.len(), Ordering::AcqRel);
                        let sockets = sockets_among(&files);
                        self.sockets.fetch_add(sockets, Ordering::AcqRel);
                        // Room was reserved above.
                        let attachment = Attachment { at: number, files, sockets };
                        let _ = attachments.push_back(attachment);
                    }
                    self.len.store(ring.len(), Ordering::Release);
                    self.records.store(records.count, Ordering::Release);
                    drop(buffer);
                    self.changed();
                    return Ok(size);
                }
            }
            if non_blocking {
                return Err(Kernel::WouldBlock.status(0));
            }
            self.wait_writable(size)?;
        }
    }
}

/// A write found no reader: SIGPIPE for the writer if `signal`, and gone
/// (unless some of it went in first).
pub(super) fn broken(done: usize, signal: bool) -> Result<usize, Status> {
    if signal {
        crate::user::posix::signal::raise_current(SIGPIPE);
    }
    if done > 0 { Ok(done) } else { Err(Kernel::Gone.status(0)) }
}

/// One end of a pipe, as a node.
pub struct End {
    pipe: KArc<Pipe>,
    /// Whether it is the writing end.
    pub write: bool,
    /// Whether a writing end reads too: a named pipe opened to read and
    /// write, as Linux allows.
    reads_too: bool,
}

impl End {
    /// The pipe.
    pub fn pipe(&self) -> &Pipe {
        &self.pipe
    }

    /// Whether a writing end reads too.
    pub fn reads_too(&self) -> bool {
        self.reads_too
    }

    /// The events `poll` finds on it ([`Pipe::events`]).
    pub fn events(&self) -> u16 {
        let events = self.pipe.events(self.write);
        if self.reads_too { events | self.pipe.events(false) } else { events }
    }
}

impl Drop for End {
    fn drop(&mut self) {
        if self.write {
            self.pipe.close_writer();
        }
        if !self.write || self.reads_too {
            self.pipe.close_reader();
        }
    }
}

impl Node for End {
    // A named pipe's end says what its path's node says, as `lstat` of the
    // path does: programs compare the two to tell that a path still leads
    // to what they opened (Python's `os.fwalk` and `shutil.rmtree`).
    fn stat(&self) -> Stat {
        if let Some(named) = &self.pipe.named {
            return Stat { size: 0, ..named.stat() };
        }
        Stat {
            kind: Kind::Pipe,
            size: self.pipe.len() as u64,
            allocated: 0,
            id: self.pipe.id,
            created: 0,
            modified: 0,
            accessed: 0,
            changed: 0,
            links: 1,
            device: 0,
        }
    }

    fn access(&self) -> Access {
        match &self.pipe.named {
            Some(named) => named.access(),
            None => Access::default_for(Kind::Pipe),
        }
    }

    fn kind(&self) -> Kind {
        Kind::Pipe
    }

    // Reads and writes through the node itself (the kernel's own, such as
    // a ring's) never wait.
    fn read(&self, _offset: u64, out: &mut dyn Out) -> radix_vfs::Result<usize> {
        if self.write {
            return Err(radix_vfs::Error::NotSupported);
        }
        self.pipe.read(out, true).map_err(|_| radix_vfs::Error::NotSupported)
    }

    fn write(&self, _offset: u64, data: &dyn In) -> radix_vfs::Result<usize> {
        if !self.write {
            return Err(radix_vfs::Error::NotSupported);
        }
        self.pipe.write(data, true, true).map_err(|_| radix_vfs::Error::NotSupported)
    }

    fn set_size(&self, _size: u64) -> radix_vfs::Result<()> {
        Err(radix_vfs::Error::NotSupported)
    }

    fn poll_events(&self) -> Option<u16> {
        Some(self.events())
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// The filesystem pipes' ends are on, which is mounted nowhere.
struct PipeFs {
    root: NodeRef,
}

impl FileSystem for PipeFs {
    fn kind(&self) -> FsKind {
        FsKind::Pipe
    }

    fn root(&self) -> NodeRef {
        self.root.clone()
    }

    fn info(&self) -> FsInfo {
        FsInfo { block_size: radix_abi::address_space::PAGE_SIZE as u32, ..FsInfo::default() }
    }

    // The last description of an end wakes the other end's waiters, which
    // must not happen with the capability store locked: dropped later.
    fn light_drops(&self) -> bool {
        false
    }
}

/// The mount pipes' ends are on, made when first needed; sockets'
/// (`socket`) are on it too. The `caps` self-test makes it before it
/// counts what the heap holds (`captest`).
pub(crate) fn mount() -> radix_vfs::Result<MountRef> {
    static MOUNT: Once<MountRef> = Once::new();
    if let Some(mount) = MOUNT.get() {
        return Ok(mount.clone());
    }
    let root: NodeRef = FixedDir::new(next_id())?;
    let fs: FsRef = mem::arc(PipeFs { root })?;
    let mount = radix_vfs::mount::Mount::detached(fs, "pipefs")?;
    Ok(match MOUNT.set(mount) {
        Ok(mount) => {
            // Never unmounted, and every pipe and socket holds it: counted
            // on each CPU for good, as a mount in the tree is (ADR 0404).
            MountRef::count_on_cpus(mount);
            mount.clone()
        }
        Err(mount) => mount,
    })
}

/// Makes a pipe for `user`'s process: a description of its reading end
/// in slot `read` and of its writing end in slot `write`, with `flags`.
pub fn make(
    user: &crate::user::UserRef,
    read: u32,
    write: u32,
    flags: PipeFlags,
) -> Result<(), Status> {
    if read == write {
        return Err(Kernel::InvalidArgument.status(1));
    }
    let mount = mount().map_err(super::status)?;
    let pipe = Pipe::new()?;
    let description = Description {
        non_blocking: flags.contains(PipeFlags::NON_BLOCKING),
        ..Description::default()
    };
    let name = user.process.identity();
    let end = |write: bool| -> Result<FileRef, Status> {
        let node: NodeRef = mem::arc(End { pipe: pipe.clone(), write, reads_too: false })
            .map_err(|_| Kernel::NoMemory.status(0))?;
        let at = Location::new(mount.clone(), node);
        FileObject::with(at, description, name.clone()).ok_or(Kernel::NoMemory.status(0))
    };
    // Each end counts as open from here: if a step fails, its node goes,
    // and the other end sees it gone.
    let reader = end(false)?;
    let writer = end(true)?;
    let close_on_exec = flags.contains(PipeFlags::CLOSE_ON_EXEC);
    let cspace = user.process.cspace();
    let base = Rights::COPY.union(Rights::TRANSFER);
    crate::user::files::install_file(
        user,
        SlotRef::new(cspace, read),
        ObjectKind::File,
        base.union(Rights::READ),
        reader,
        close_on_exec,
    )?;
    if let Err(err) = crate::user::files::install_file(
        user,
        SlotRef::new(cspace, write),
        ObjectKind::File,
        base.union(Rights::WRITE),
        writer,
        close_on_exec,
    ) {
        let _ = crate::caps::delete(SlotRef::new(cspace, read));
        return Err(err);
    }
    Ok(())
}

/// Makes a pipe the kernel writes (`trace`): the pipe, whose writing end
/// is the kernel's to close with [`Pipe::close_writer`], and a
/// description of its reading end. The `caps` self-test makes some to
/// release (`captest`).
pub(crate) fn for_kernel() -> Result<(KArc<Pipe>, FileRef), Status> {
    let mount = mount().map_err(super::status)?;
    let pipe = Pipe::new()?;
    let node: NodeRef = mem::arc(End { pipe: pipe.clone(), write: false, reads_too: false })
        .map_err(|_| Kernel::NoMemory.status(0))?;
    let reader = FileObject::new(Location::new(mount, node), Identity::ROOT)
        .ok_or(Kernel::NoMemory.status(0))?;
    Ok((pipe, reader))
}

/// Opens the named pipe `at`, a filesystem's node of the pipe kind, to
/// read, to write, or both (ADR 0135): an end of the one pipe its opens
/// share while any is open, which starts empty. As POSIX has it, an open
/// only to read waits until a writer opens, and one only to write until a
/// reader does, unless `non_blocking`, when one to write that finds no
/// reader fails with no_device (ENXIO); one to read and write waits for
/// nothing.
pub fn open_named(
    at: &Location,
    read: bool,
    write: bool,
    non_blocking: bool,
) -> Result<NodeRef, Status> {
    let key = radix_vfs::address(&at.node);
    // An open counts itself, and finds whether an end of the other kind is
    // open and how many times one was opened, in one hold of the table's
    // lock, which every open of a named pipe takes. Of a reader and a
    // writer that open at once, one holds it first, and the other finds it
    // counted and waits for nothing; the first waits for the other's open,
    // which it sees however soon that end closes again. Apart, a writer
    // could find the reader counted, go on, write and close, all between
    // the reader's count and its look, which then found no writer and no
    // open since: the reader waited for good, as PHP's test gh20582.phpt
    // found.
    let theirs = usize::from(!write);
    let (pipe, seen, waits) = {
        let mut named = NAMED.lock();
        let named = named.get_or_insert_with(|| Vec::new_in(heap()));
        named.retain(|(_, pipe)| pipe.strong_count() > 0);
        let open = named.iter().find(|(k, _)| *k == key).and_then(|(_, pipe)| pipe.upgrade());
        let pipe = match open {
            Some(pipe) => pipe,
            None => {
                let pipe = Pipe::with_ends(0, Some(at.node.clone()), true, None)?;
                named.try_reserve(1).map_err(|_| Kernel::NoMemory.status(0))?;
                let _ = named.push_within_capacity((key, KArc::downgrade(&pipe)));
                pipe
            }
        };
        let other = if write { &pipe.readers } else { &pipe.writers };
        if write && !read && non_blocking && other.load(Ordering::Acquire) == 0 {
            return Err(FileError::NoDevice.status(0));
        }
        let waits = read != write && !non_blocking && other.load(Ordering::Acquire) == 0;
        if write {
            pipe.writers.fetch_add(1, Ordering::AcqRel);
            pipe.opened[1].fetch_add(1, Ordering::AcqRel);
        }
        if read {
            pipe.readers.fetch_add(1, Ordering::AcqRel);
            pipe.opened[0].fetch_add(1, Ordering::AcqRel);
        }
        let seen = pipe.opened[theirs].load(Ordering::Acquire);
        (pipe, seen, waits)
    };
    let end = mem::arc(End { pipe: pipe.clone(), write, reads_too: read && write });
    let end: NodeRef = match end {
        Ok(end) => end,
        Err(_) => {
            // No end holds the counts: they go back as one dropped would.
            drop(End { pipe, write, reads_too: read && write });
            return Err(Kernel::NoMemory.status(0));
        }
    };
    // An open of the other kind that is waiting goes on.
    pipe.changed();
    if waits {
        let opened = &pipe.opened[theirs];
        pipe.waits.wait_until(pipe.key(), "fifo open", || {
            opened.load(Ordering::Acquire) != seen || sched::interrupted()
        });
        if opened.load(Ordering::Acquire) == seen {
            return Err(interrupted(Restart::Always));
        }
    }
    Ok(end)
}

/// The pipe end `node` is, if it is one.
pub fn end_of(node: &NodeRef) -> Option<&End> {
    radix_vfs::downcast::<End>(&**node)
}
