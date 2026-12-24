// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `hull checkpoint` and `hull restore` (ADR 0952): a running container
//! written to an image folder, and a container made again from one.
//!
//! The keeper does both, as it holds the container's domain and spaces:
//! [`save`] walks a frozen, settled container and writes the image
//! ([`image`]); [`restore`] makes the container's processes, memory and
//! files again from an image in a domain `hull restore` has just built,
//! frozen, and lets it go on. Each kernel call either makes goes through
//! [`Calls`], which the keeper's [`Keeping`] answers with the calls of
//! radix-process(2), radix-address-space(2), radix-resource-domain(2) and
//! the other pages, and the host tests with a fake that records them, so
//! that the order of the calls and every refusal is tested without a
//! kernel. linuxd's netlink sockets, which no kernel record holds, are
//! asked of linuxd and given back to the new one through its control
//! socket ([`linuxd`]).
//!
//! [`stats`] writes the times and counts CRIU writes as `stats-dump` and
//! `stats-restore`, which Podman's `--print-stats` reads, and [`log`] the
//! `dump.log` and `restore.log` in the work folder that say what was done,
//! refused or slow: read them first when a checkpoint or a restore fails.
//! The keeper's own log, `keeper.log` in the container's state folder, has
//! the one line of the failure.
//!
//! What no image carries, each refused by name as it is met: a container
//! in its maker's IPC namespace or in another process's pid namespace,
//! before it is frozen; a network socket of one on the person's own
//! network; a process that `hull exec` started, whose parent is the
//! keeper; a pipe, socket or terminal whose other end is outside the
//! container, but process 1's standard descriptors, which a restore gives
//! the new runtime's of the same number, as it does a file of the
//! machine's process 1 holds as one; a Unix socket bound to a name that is
//! not an absolute path; a System V segment no process attaches, whose
//! bytes Hull reads through a mapping; and a thread inside the vDSO, as
//! the kernel does not name the vDSO's build for a restore to compare.
//!
//! The keeper reads and makes the System V objects through the capability
//! to the container's own memory filesystem that `memory_filesystem` gave
//! `create`, with the bypass right (`assemble::KEEPER_SHM`), never through
//! the view, which gives the container the filesystem without it.

pub mod image;
mod kernel;
pub mod linuxd;
pub mod log;
pub mod restore;
pub mod save;
pub mod stats;

#[cfg(test)]
mod tests;

use std::os::fd::BorrowedFd;
use std::time::Duration;

use radix_abi::checkpoint::PageRun;
use radix_checkpoint::file::QueueWatch;
use sysapi::dir::Dir;

use crate::hull::assemble::{Failed, System};
use image::{Clocks, NameAccess};
pub use kernel::Keeping;

/// How long a checkpoint waits for the container's threads to settle
/// (radix-resource-domain(2)'s `settle`), as the design gives it.
pub const SETTLE_TIME: Duration = Duration::from_secs(5);

/// A record the kernel wrote, or why it would not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Saved {
    /// The record's bytes.
    Record(Vec<u8>),
    /// radix-checkpoint(2)'s CheckpointRefusal, in words.
    Refused(&'static str),
}

/// What `describe` wrote of a file: its record, and how many bytes of its
/// queues it wrote to the data file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Described {
    /// The record, a network socket's socket record after its file record,
    /// and the bytes written.
    File { record: Vec<u8>, data_size: u64 },
    /// radix-checkpoint(2)'s CheckpointRefusal, in words.
    Refused(&'static str),
}

/// One mapping of a space, as radix-address-space(2)'s `regions` gives it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Area {
    /// Its first address.
    pub start: u64,
    /// The address past its last.
    pub end: u64,
    /// The radix-address-space(2) rights it is mapped with.
    pub rights: u64,
    /// For a mapping of a file, the offset of its first page there; for
    /// the vDSO, how many entries of its table the process calls through.
    pub offset: u64,
    /// For shared pages, their token.
    pub token: u64,
    /// radix-checkpoint(2)'s RegionKind.
    pub kind: u32,
    /// radix-checkpoint(2)'s RegionFlags.
    pub flags: u32,
    /// The path of the file it maps in the process's view, if the kernel
    /// kept it whole.
    pub path: Vec<u8>,
    /// The name `PR_SET_VMA_ANON_NAME` gave it; for the vDSO, its build
    /// ID, empty if the kernel names none.
    pub name: Vec<u8>,
}

/// A mapping a restore makes in a space that has never run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Map {
    /// Anonymous memory, private or shared.
    Anonymous { at: u64, size: u64, rights: u64, shared: bool },
    /// The file in the keeper's slot `file` from `offset`.
    File { at: u64, size: u64, rights: u64, shared: bool, file: u32, offset: u64 },
    /// The shared pages the space in slot `from` maps at `from_address`.
    Like { from: u32, from_address: u64, at: u64, size: u64, rights: u64 },
    /// The whole of System V segment `id` of the container's `/dev/shm`.
    Segment { id: u32, at: u64, rights: u64 },
}

/// A file a restore makes with an ordinary call, in a slot of the keeper's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Make {
    /// The file at `path` in the container's view, with `rights`: a
    /// folder's with `directory`.
    Open { path: Vec<u8>, rights: u64, directory: bool },
    /// The terminal whose other side the keeper's slot `side` holds, opened
    /// again with `rights`: the container's new console, which is one of the
    /// machine's pseudo-terminals and has no name in the view.
    Console { side: u32, rights: u64 },
    /// A file made anew in the folder of `path` in the view, which then
    /// has no name: a deleted file, which its content fills, held with
    /// radix-capability(2)'s `rights` and the write right.
    Ghost { path: Vec<u8>, rights: u64 },
    /// A Unix socket of radix-network(2)'s SocketType `kind`, neither
    /// named nor connected.
    Socket { kind: u32 },
    /// An event counter, a semaphore's with `semaphore`.
    Counter { semaphore: bool },
    /// A timer file on radix-process(2)'s ClockKind `clock`.
    Timer { clock: u32 },
    /// A signal file for the signals of `mask`.
    Signals { mask: u64 },
    /// A process file of the process whose machine number is `machine`.
    ProcessFile { machine: u64 },
    /// A watch file with no watches.
    Watches,
    /// An event queue with no watches.
    Queue,
    /// A memory file named `name`, which may be sealed.
    MemoryFile { name: Vec<u8> },
}

/// Two files an ordinary call makes together.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pair {
    /// A pipe: its reading end, then its writing end.
    Pipe,
    /// Connected Unix sockets of radix-network(2)'s SocketType `kind`.
    Sockets { kind: u32 },
}

/// The kernel calls of a checkpoint and a restore. A process, a space and
/// a file the keeper holds are named by its slot; a file of the image is
/// passed as a descriptor, which the kernel writes or reads itself.
pub trait Calls {
    /// The calls `create` makes, which a restore makes too.
    fn system(&mut self) -> &mut dyn System;

    /// Whether a freeze applies to the domain: `pause` froze it.
    fn frozen(&mut self) -> Result<bool, Failed>;
    /// Freezes the domain, waiting for each thread to be held: whether
    /// every one was, within the keeper's `FREEZE_TIME`.
    fn freeze(&mut self) -> Result<bool, Failed>;
    /// Thaws the domain.
    fn thaw(&mut self) -> Result<(), Failed>;
    /// Settles the frozen domain: whether every thread settled within
    /// `wait`, and how many did not.
    fn settle(&mut self, wait: Duration) -> Result<(bool, u32), Failed>;
    /// Quiets the container's network space, or lets it speak.
    fn set_quiet(&mut self, quiet: bool) -> Result<(), Failed>;
    /// Writes what the file system of the folder `image` holds in memory
    /// to its disk.
    fn sync(&mut self, image: &Dir) -> Result<(), Failed>;
    /// Stops the domain: every process of it ends.
    fn stop(&mut self);

    /// The container's processes: each one's number and machine number,
    /// in order of number.
    fn numbers(&mut self) -> Result<Vec<(u32, u64)>, Failed>;
    /// A capability to the domain's process numbered `machine`.
    fn process_of(&mut self, machine: u64) -> Result<u32, Failed>;
    /// The machine number of the container's process numbered `number`.
    fn machine_of(&mut self, number: u32) -> Result<u64, Failed>;
    /// The number space's CLOCK_MONOTONIC and CLOCK_BOOTTIME offsets.
    fn clock_offsets(&mut self) -> Result<(i64, i64), Failed>;
    /// Sets them, before any process has joined the number space.
    fn set_clock_offsets(&mut self, monotonic_ns: i64, boottime_ns: i64) -> Result<(), Failed>;
    /// The machine's clocks now.
    fn clocks(&mut self) -> Result<Clocks, Failed>;
    /// The network space's setting `name`.
    fn setting(&mut self, name: &str) -> Result<String, Failed>;
    /// Changes the network space's setting `name` to `value`.
    fn set_setting(&mut self, name: &str, value: &str) -> Result<(), Failed>;

    /// The record of the process in slot `process`.
    fn save(&mut self, process: u32) -> Result<Saved, Failed>;
    /// The record of its thread `index`: `None` past the last.
    fn save_thread(&mut self, process: u32, index: u32) -> Result<Option<Saved>, Failed>;
    /// The descriptor numbers of the files it holds, in order.
    fn descriptors(&mut self, process: u32) -> Result<Vec<u32>, Failed>;
    /// The record of the file in its slot `slot` (or in flight, with
    /// radix-process(2)'s IN_FLIGHT), its queues' bytes written to `data`
    /// from `offset`.
    fn describe(
        &mut self,
        process: u32,
        slot: u32,
        data: BorrowedFd<'_>,
        offset: u64,
    ) -> Result<Described, Failed>;
    /// Copies the content of the file in its slot `slot` to `to` from
    /// `offset`, if it holds at most `max` bytes: how many it held, or
    /// `None` for more.
    fn copy_content(
        &mut self,
        process: u32,
        slot: u32,
        max: u64,
        to: BorrowedFd<'_>,
        offset: u64,
    ) -> Result<Option<u64>, Failed>;
    /// The ipc records of the container's System V objects.
    fn ipc_records(&mut self) -> Result<Vec<Vec<u8>>, Failed>;
    /// The SHA-256, in hexadecimal, of the file at `path` in the view.
    fn digest(&mut self, path: &[u8]) -> Result<String, Failed>;
    /// The node number of the file `path` names in the view, through
    /// links as an open goes, or none if it names none there.
    fn node_at(&mut self, path: &[u8]) -> Result<Option<u64>, Failed>;
    /// The owner, group and mode the socket's name `path` shows in the
    /// view, a link at its end not followed, or none if no socket's name
    /// is there.
    fn name_access(&mut self, path: &[u8]) -> Result<Option<NameAccess>, Failed>;

    /// The address space of the process in slot `process`.
    fn space_of(&mut self, process: u32) -> Result<u32, Failed>;
    /// The space's mappings, in order of address.
    fn regions(&mut self, space: u32) -> Result<Vec<Area>, Failed>;
    /// Writes the space's own pages in `range`, its start and size in
    /// bytes, to `file` from `offset`: the runs, in order. With
    /// `written_only`, only the pages written since the last save, and
    /// none if the space does not note them, nothing being saved then.
    fn save_pages(
        &mut self,
        space: u32,
        range: (u64, u64),
        file: BorrowedFd<'_>,
        offset: u64,
        written_only: bool,
    ) -> Result<Option<Vec<PageRun>>, Failed>;
    /// Has the space note the pages written from now on.
    fn track_writes(&mut self, space: u32) -> Result<(), Failed>;

    /// Makes the process in slot `process`, made in the frozen domain,
    /// the process `record` describes, a child of the process in slot
    /// `parent`, its seccomp chains each under `base_filter`.
    fn restore(
        &mut self,
        process: u32,
        record: &[u8],
        parent: u32,
        base_filter: &[u8],
    ) -> Result<(), Failed>;
    /// Makes its thread from `record`: the thread's number.
    fn restore_thread(&mut self, process: u32, record: &[u8]) -> Result<u64, Failed>;
    /// Maps `map` in the space in slot `space`.
    fn map(&mut self, space: u32, map: &Map) -> Result<(), Failed>;
    /// Maps the vDSO at `at`: whether it is the build the image had.
    fn map_vdso(
        &mut self,
        space: u32,
        at: u64,
        build_id: &[u8],
        entries: u32,
    ) -> Result<bool, Failed>;
    /// Fills `pages` pages from `at` with `file`'s from `offset`.
    fn load_pages(
        &mut self,
        space: u32,
        at: u64,
        file: BorrowedFd<'_>,
        offset: u64,
        pages: u64,
    ) -> Result<(), Failed>;
    /// Shares `pages` pages from `at` with the space in slot `from.0` at
    /// address `from.1`, as a fork leaves them.
    fn share_pages(
        &mut self,
        space: u32,
        from: (u32, u64),
        at: u64,
        pages: u64,
    ) -> Result<(), Failed>;

    /// Makes a file as `how` says: the keeper's slot of it.
    fn make(&mut self, how: &Make) -> Result<u32, Failed>;
    /// Makes two files together: the keeper's slots of them, in the order
    /// [`Pair`] gives.
    fn make_pair(&mut self, pair: Pair) -> Result<(u32, u32), Failed>;
    /// Names the Unix socket in slot `socket` `path`, in place of a
    /// socket node left there.
    fn bind(&mut self, socket: u32, path: &[u8]) -> Result<(), Failed>;
    /// Gives the socket's name `path` in the view, a link at its end not
    /// followed, the mode `access` says, then its owner and group, each
    /// where the kernel lets the keeper: what the name shows after. The
    /// keeper is in no user map, so through the view it has no
    /// capabilities in the container's (radix-directory(2)'s
    /// `set_access`): the kernel refuses it an owner or group other than
    /// the inside ids the map gives its own, and a mode of a name that
    /// shows others, which the name then keeps.
    fn give_name_access(&mut self, path: &[u8], access: NameAccess) -> Result<NameAccess, Failed>;
    /// Has the Unix socket in slot `socket` listen, with `backlog`.
    fn listen(&mut self, socket: u32, backlog: u32) -> Result<(), Failed>;
    /// Connects the Unix socket in slot `socket` to the one named `path`.
    fn connect(&mut self, socket: u32, path: &[u8]) -> Result<(), Failed>;
    /// Writes the bytes of `from` that `extent` says, its offset and size,
    /// to the file in slot `file` at `at`.
    fn write_file(
        &mut self,
        file: u32,
        at: u64,
        from: BorrowedFd<'_>,
        extent: (u64, u64),
    ) -> Result<(), Failed>;
    /// Makes the file in slot `file` `size` bytes long.
    fn set_size(&mut self, file: u32, size: u64) -> Result<(), Failed>;
    /// Seals the memory file in slot `file` with Linux's F_SEAL_ bits
    /// `seals`.
    fn seal(&mut self, file: u32, seals: u32) -> Result<(), Failed>;
    /// Adds a watch of `path` in the view, for `mask`, to the watch file
    /// in slot `file`.
    fn watch_add(&mut self, file: u32, path: &[u8], mask: u32) -> Result<(), Failed>;
    /// Gives the file in slot `file` what its `record` says, its queues'
    /// bytes from the file `data.0` at offset `data.1`, with the files in
    /// flight in them in the slots `passed`.
    fn restore_file(
        &mut self,
        file: u32,
        record: &[u8],
        data: (BorrowedFd<'_>, u64),
        passed: &[u32],
    ) -> Result<(), Failed>;
    /// Makes a network socket of the space from its socket `record`, its
    /// connections' bytes in `data` from `offset`: the keeper's slot of
    /// its file.
    fn restore_socket(
        &mut self,
        record: &[u8],
        data: BorrowedFd<'_>,
        offset: u64,
    ) -> Result<u32, Failed>;
    /// Makes the System V object a `record` describes on the container's
    /// `/dev/shm`, a segment's bytes in `data` from `offset`.
    fn ipc_restore(
        &mut self,
        record: &[u8],
        data: BorrowedFd<'_>,
        offset: u64,
    ) -> Result<(), Failed>;
    /// Adds `watch` to the event queue in slot `queue`, of the file in
    /// slot `target`, for a watch of a file.
    fn queue_add(
        &mut self,
        queue: u32,
        target: Option<u32>,
        watch: &QueueWatch,
    ) -> Result<(), Failed>;
}

/// Microseconds, as CRIU counts its times, of `time`: the most a `u32`
/// holds for a longer one, about 71 minutes.
#[must_use]
pub fn micros(time: Duration) -> u32 {
    u32::try_from(time.as_micros()).unwrap_or(u32::MAX)
}
