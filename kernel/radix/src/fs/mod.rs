// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Files (Phase 7): the kernel's side of storage.
//!
//! The storage compartments do the work, in safe code: `radix-block`
//! (block devices, partition tables, the sector cache), `radix-vfs` (nodes,
//! the mount table, paths beneath a directory, the page cache, tmpfs,
//! generated files, the boot archive) and `radix-fat`. This module wires
//! them into the kernel (docs/design/storage.md):
//!
//! - [`init`] gives them pages from the frame allocator (owned by
//!   `Owner::PageCache`) and the wall clock, and makes the tree: a tmpfs
//!   root holding only mount points, on which Spark mounts the rest
//!   (`mount` in radix-directory(2)) and lays out the spec 7.1 hierarchy;
//! - `disk` finds virtio block devices on PCI and drives them, one MSI-X
//!   interrupt each, and names them and their partitions (`vda`, `vda1`);
//! - `devfs`, `procfs` and `sysfs` make the generated trees of `/devices`,
//!   `/processes` and `/kernel`, and `kmsg` is `/devices/kmsg`, the kernel log;
//! - `writeback` is the thread that writes dirty filesystems to their
//!   disks every five seconds, and drops clean cached pages when memory
//!   runs short (the out-of-memory policy asks it first);
//! - [`FileObject`] is what a file or directory capability names: a place
//!   in the tree, and since Phase 8 an open file description's offset and
//!   flags. `user::files` carries out their methods;
//! - `pipe` and `tty` are pipes and terminals (Phase 8), and `socket`
//!   sockets (Phase 9), files outside the tree's filesystems; `trace`
//!   writes the records of radix-trace(2) to a pipe for its tracer;
//! - `locks` keeps files' advisory locks (Phase 8): `flock`'s, POSIX's
//!   record locks and open file descriptions' range locks;
//! - `shm` is the memory filesystem of `/devices/shm`, whose files map
//!   shared, and which keeps System V IPC's objects (ADR 0490).
//!
//! A file object's last reference can be the last one to a FAT file
//! removed while open, whose clusters are freed when it goes, which
//! reads and writes the disk. The capability store releases objects with
//! its locks held, so released file objects are only queued there
//! ([`defer_drop`]) and dropped once the locks have gone
//! ([`drop_deferred`], from `caps::finish`): no disk is ever waited for
//! with any of the store's locks held.

pub mod boot_archive;
pub mod capture;
pub mod counter;
pub mod crashdump;
pub mod crashes;
pub mod devfs;
pub mod device_changes;
pub mod disk;
pub mod fuse;
pub mod inet;
pub mod ipmi;
pub mod kmsg;
pub mod locks;
pub mod map_file;
pub mod namespace_file;
pub mod notify;
mod own_file;
mod patience;
pub mod pipe;
pub mod process_file;
pub mod procfs;
pub mod shm;
pub mod signal_file;
pub mod socket;
pub mod sysfs;
pub mod timer_file;
pub mod tpm;
pub mod trace;
pub mod tty;
pub mod tunnel;
pub mod usb_packets;
pub mod watch_file;
pub mod writeback;

use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

use radix_abi::Status;
use radix_abi::errors::{File as FileError, Kernel};
use radix_abi::file::{DescriptionFlags, OwnerKind};
use radix_hal::{Devices, Timer};
use radix_klog::{error, info, warn};
use radix_mm::{FRAMES, Kmalloc, PAGE_SIZE};
use radix_sync::{Mutex, Once, SpinLock};
use radix_vfs::mount::{Location, OpenFlags, Vfs};
use radix_vfs::tmpfs::{Payer, Tmpfs};
use radix_vfs::writes::Writer;
use radix_vfs::{Error, FileSystem, FsRef, Kind, NodeRef, Who, mem};

use crate::Arch;
use crate::domains::DomainRef;
use crate::user::names::Identity;

/// A file or directory object, shared.
pub type FileRef = alloc::sync::Arc<FileObject, Kmalloc>;

/// The bit of a description's flags word that says it leaves by an
/// absolute symbolic link. No bit of radix-file(2)'s DescriptionFlags is
/// this one, so `status_flags` never shows or sets it.
const ABSOLUTE_LINKS_LEAVE: u32 = 1 << 31;

/// The bit that says a description was opened for writing, which its last
/// close tells the watches of its file as IN_CLOSE_WRITE. Kept with
/// [`OPEN_TOLD`] in the flags word, as [`ABSOLUTE_LINKS_LEAVE`] is, and
/// never shown or set by `status_flags` either.
const OPENED_FOR_WRITING: u32 = 1 << 30;

/// The bit that says the watches were told of the description's open, so
/// that its last close is told to them too.
const OPEN_TOLD: u32 = 1 << 29;

/// The bit that says a description has been read, written, moved or
/// asked a request (`FileObject::touch`): radix-file(2)'s `restore` gives
/// a checkpoint's state only to one that has not, so that no restore
/// changes what a program has already seen of a file.
const TOUCHED: u32 = 1 << 28;

/// The bit that says a description has been sent through a Unix socket
/// (`pipe::Passed::new`). Each receiver holds it through an object of its
/// own in the capability store, whose capabilities the store counts apart
/// from the sender's, so radix-file(2)'s `restore`, which counts the
/// holders of the caller's object, refuses a description once it is sent.
const SENT: u32 = 1 << 27;

/// The bit that says a directory is written through for its opener's user
/// alone, kept as [`ABSOLUTE_LINKS_LEAVE`] is.
const WRITES_BY_USER: u32 = 1 << 26;

/// An open file description's status flags (radix-file(2)'s
/// DescriptionFlags).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Description {
    /// Writes at the description's offset go at the end of the file.
    pub append: bool,
    /// Reads and writes of a pipe or terminal fail with would_block
    /// rather than wait.
    pub non_blocking: bool,
    /// For a directory opened with radix-directory(2)'s open flag of this
    /// name (ADR 0498): a walk beneath it fails with outside at a
    /// symbolic link with an absolute target. Not one of DescriptionFlags.
    pub absolute_links_leave: bool,
    /// For a directory opened with radix-directory(2)'s open flag of this
    /// name: the write right counts only in a process that acts for the
    /// user it acts for. Not one of DescriptionFlags.
    pub writes_by_user: bool,
}

impl Description {
    fn bits(self) -> u32 {
        let mut bits = 0;
        if self.append {
            bits |= DescriptionFlags::APPEND.0;
        }
        if self.non_blocking {
            bits |= DescriptionFlags::NON_BLOCKING.0;
        }
        if self.absolute_links_leave {
            bits |= ABSOLUTE_LINKS_LEAVE;
        }
        if self.writes_by_user {
            bits |= WRITES_BY_USER;
        }
        bits
    }

    fn from_bits(bits: u32) -> Description {
        Description {
            append: bits & DescriptionFlags::APPEND.0 != 0,
            non_blocking: bits & DescriptionFlags::NON_BLOCKING.0 != 0,
            absolute_links_leave: bits & ABSOLUTE_LINKS_LEAVE != 0,
            writes_by_user: bits & WRITES_BY_USER != 0,
        }
    }
}

/// An open file description's owner (fcntl's F_SETOWN), kept for
/// F_GETOWN: nothing is sent to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Owner {
    /// Whether `id` is a thread's, a process's or a process group's.
    pub kind: OwnerKind,
    /// The number of the thread, process or process group; 0 for none.
    pub id: u64,
}

impl Owner {
    /// No owner: what a new description has, which Linux reports as
    /// thread 0.
    pub const NONE: Owner = Owner { kind: OwnerKind::Thread, id: 0 };
}

/// What kind of node a [`FileObject`] is of, as its reads and writes see
/// it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Special {
    /// A file or directory of a filesystem.
    No,
    /// An end of a pipe.
    Pipe,
    /// A socket of the Unix family.
    Socket,
    /// A network socket.
    Inet,
    /// A side of a terminal.
    Tty,
    /// A watch file (ADR 0615).
    Watch,
    /// An event counter (ADR 0613).
    Counter,
    /// A timer file (ADR 0613).
    TimerFile,
    /// A signal file (ADR 0613).
    SignalFile,
    /// A process file (ADR 0613).
    ProcessFile,
    /// `/devices/kmsg`.
    Kmsg,
    /// An input file: `/devices/kbd`, `/devices/mouse`, or one of
    /// `/devices/input` (ADR 0706).
    Input,
    /// A connection of `/devices/fuse`.
    Fuse,
    /// The program's end of a tunnel (ADR 0339).
    Tunnel,
    /// A packet capture's file (ADR 0346).
    Capture,
    /// A sound output of `/devices/audio`, or `speech` (ADR 0320).
    Audio,
    /// `/devices/crashes` (ADR 0530).
    Crashes,
    /// A holder's file of `/devices/display` (ADR 0700).
    Display,
    /// `/kernel/device_changes` (ADR 0821).
    DeviceChanges,
    /// `/kernel/supply_changes` (ADR 1136).
    SupplyChanges,
    /// `/devices/ipmi0` (ADR 0661).
    Ipmi,
    /// `/devices/tpm0` (ADR 0972).
    Tpm,
    /// The packets of a phone or camera, a smart card reader or a security
    /// key on USB: `/devices/image0`, `/devices/keys/card0` and on (ADR 1232,
    /// ADR 0988).
    UsbPackets,
}

/// The most bytes of a path an [`Opened`] keeps.
pub const OPENED_MAX: usize = 104;

const _: () = assert!(OPENED_MAX == radix_abi::crash::PATH_MAX as usize);

/// The path of a file mapped to run, kept with its mappings for crash
/// records (ADR 0530): shared by the mapping's parts and copies.
pub type MapName = alloc::sync::Arc<Opened, radix_mm::Kmalloc>;

/// Where a file object was opened, as an absolute path, for
/// `/processes/<n>/files` and lsof(1): the path its open was given, beneath the
/// path of the directory it was opened from, with `.` and `..` worked out
/// by name. Symbolic links on the way are not followed: it is the path
/// the program named. It is kept in the object itself, so that an open
/// takes no more memory for it, and a longer path than [`OPENED_MAX`]
/// bytes keeps its first ones and is marked cut.
#[derive(Clone, Copy)]
pub struct Opened {
    len: u8,
    state: u8,
    bytes: [u8; OPENED_MAX],
}

impl Opened {
    /// [`Opened::state`]: nothing is known of it.
    const UNKNOWN: u8 = 0;
    /// It is all there.
    const WHOLE: u8 = 1;
    /// Its end was cut off.
    const CUT: u8 = 2;

    /// No path.
    pub const NONE: Opened = Opened { len: 0, state: Opened::UNKNOWN, bytes: [0; OPENED_MAX] };

    /// The path `path` names from the root, as `exec` opens an
    /// interpreter: absolute or not, it starts at `/`.
    pub fn from_root(path: &[u8]) -> Opened {
        let mut opened = Opened { len: 1, state: Opened::WHOLE, bytes: [0; OPENED_MAX] };
        opened.bytes[0] = b'/';
        opened.join(path);
        opened
    }

    /// The path `path` leads to beneath where this one leads: as an open by
    /// `path` from a directory opened here notes it.
    pub fn beneath(&self, path: &[u8]) -> Opened {
        let mut opened = *self;
        opened.join(path);
        opened
    }

    /// The path made of `parts` as they are, for a file that no directory
    /// holds, whose name is no path to work out: a memory file's
    /// `/memfd:NAME (deleted)`, where NAME may hold slashes. A longer one
    /// is cut.
    pub fn verbatim(parts: &[&[u8]]) -> Opened {
        let mut opened = Opened { len: 0, state: Opened::WHOLE, bytes: [0; OPENED_MAX] };
        for part in parts {
            let at = usize::from(opened.len);
            let taken = part.len().min(OPENED_MAX - at);
            opened.bytes[at..at + taken].copy_from_slice(&part[..taken]);
            opened.len += taken as u8;
            if taken < part.len() {
                opened.state = Opened::CUT;
            }
        }
        opened
    }

    /// Writes at `place`, which is not yet written, where an object for
    /// `at` was opened ([`Opened::set`]): a path from a directory starts
    /// as a copy of the directory's, put in place of the zeros it would
    /// otherwise start as.
    ///
    /// # Safety
    ///
    /// `place` must be valid for writes and aligned, and nothing may read
    /// it until this returns.
    #[allow(unsafe_code)]
    unsafe fn write_at(place: *mut Opened, at: &Location, from: Option<(&Opened, &[u8])>) {
        match from {
            Some((directory, path)) if at.mount_path().is_none() => {
                // SAFETY: the caller's guarantee; the bytes are written
                // whole before the reference to the whole is made.
                unsafe {
                    // Two copies of fixed lengths are plain moves, as in
                    // `set`.
                    let bytes = (&raw mut (*place).bytes).cast::<u8>();
                    let from = directory.bytes.as_ptr();
                    core::ptr::copy_nonoverlapping(from, bytes, 64);
                    core::ptr::copy_nonoverlapping(from.add(64), bytes.add(64), OPENED_MAX - 64);
                    (&raw mut (*place).len).write(directory.len);
                    (&raw mut (*place).state).write(directory.state);
                    (*place).join(path);
                }
            }
            _ => {
                // SAFETY: the caller's guarantee.
                unsafe {
                    place.write(Opened::NONE);
                    (*place).set(at, from);
                }
            }
        }
    }

    /// Makes it where an object for `at` was opened by a path from a
    /// directory: `from` holds where the directory was opened and the
    /// path; it stays none if that is none. A mount's root has its own
    /// path, which the tree keeps.
    fn set(&mut self, at: &Location, from: Option<(&Opened, &[u8])>) {
        let path = if let Some(path) = at.mount_path() {
            self.len = 1;
            self.state = Opened::WHOLE;
            self.bytes[0] = b'/';
            path
        } else if let Some((directory, path)) = from {
            // Two copies of fixed lengths are plain moves; one of the
            // path's length would be a call, and without SSE one of more
            // than 64 bytes a string move, which costs more to start.
            let (low, high) = self.bytes.split_at_mut(64);
            low.copy_from_slice(&directory.bytes[..64]);
            high.copy_from_slice(&directory.bytes[64..]);
            self.len = directory.len;
            self.state = directory.state;
            path
        } else {
            return;
        };
        self.join(path);
    }

    /// Makes it where `path` beneath the directory it was leads. One pass,
    /// which copies each name in as it looks for the name's end: names are
    /// short, and a copy call for each would cost more than the name.
    fn join(&mut self, path: &[u8]) {
        let mut rest = path;
        while !rest.is_empty() && self.state == Opened::WHOLE {
            let len = usize::from(self.len);
            // Where the name goes: after a slash, unless the path is `/`.
            let start = len + usize::from(len > 1);
            let room = self.bytes.get_mut(start..).unwrap_or_default();
            let mut taken = 0;
            for &byte in rest {
                if byte == b'/' {
                    break;
                }
                // Past the end, so harmless if the name is not kept.
                if let Some(slot) = room.get_mut(taken) {
                    *slot = byte;
                }
                taken += 1;
            }
            match &rest[..taken] {
                b"" | b"." => {}
                b".." => self.pop(),
                name if start + name.len() > OPENED_MAX => self.state = Opened::CUT,
                name => {
                    if start > len {
                        self.bytes[len] = b'/';
                    }
                    self.len = (start + name.len()) as u8;
                }
            }
            rest = rest.get(taken + 1..).unwrap_or_default();
        }
    }

    /// Takes the last name off, as `..` does; `/..` is `/`.
    fn pop(&mut self) {
        if self.state != Opened::WHOLE {
            return;
        }
        let len = usize::from(self.len);
        self.len = match self.bytes[..len].iter().rposition(|&b| b == b'/') {
            Some(0) | None => 1,
            Some(at) => at as u8,
        };
    }

    /// The path, and whether its end was cut off; `None` if it is not
    /// known.
    pub fn path(&self) -> Option<(&[u8], bool)> {
        (self.state != Opened::UNKNOWN)
            .then(|| (&self.bytes[..usize::from(self.len)], self.is_cut()))
    }

    /// Whether its end was cut off.
    fn is_cut(&self) -> bool {
        self.state == Opened::CUT
    }
}

/// What a file or directory capability names: what POSIX calls an open
/// file description, which copies of the capability share.
pub struct FileObject {
    /// The place in the tree: a mount and a node of it (for a generated
    /// file, the snapshot its `open` took; for a pipe or a terminal, its
    /// own node).
    pub at: Location,
    /// The offset that reads and writes at CURRENT use and move. Locked
    /// for the length of such a read or write, so that two of them on the
    /// description follow one another, as POSIX asks.
    pub offset: Mutex<u64>,
    /// Where the listing of a directory ends that goes on
    /// ([`radix_vfs::mount::Vfs::list_end`]), found out when it began; 0
    /// before the first.
    pub list_end: AtomicU64,
    /// Its [`Description`], as bits.
    flags: AtomicU32,
    /// Its owner, which `owner` and `set_owner` read and change.
    owner: SpinLock<Owner>,
    /// Whether it has taken a lock (`locks`), which it lets go of when it
    /// goes.
    locked: AtomicBool,
    /// Whether its node is a pipe's end or a terminal's side, found when
    /// it is made: finding out takes dynamic type checks, which every
    /// read and write of a plain file would otherwise make.
    special: Special,
    /// Whether it waits in [`DROPPED`], and the released object after it
    /// there.
    next: SpinLock<Link>,
    /// Where it was opened.
    pub opened: Opened,
    /// The directory it was opened in, held, if the watches were told of
    /// the open (`open_told`).
    parent: Option<NodeRef>,
    /// Its name in that directory, if [`Opened`] had no room for the end of
    /// its path.
    long_name: Option<watch_file::Name>,
    /// The name it acts for (ADR 0214): what the second gate checks on
    /// the files opened or made through it, which take it too.
    pub name: Identity,
    /// A file's leave to write it, if it was opened to write: while it
    /// lives, programs that map the file share none of its pages
    /// (ADR 0658).
    writer: Option<Writer>,
    /// The number of the process that opened it, if that asked to change
    /// what it opened through a capability to read (radix-directory(2)'s
    /// `changes_by_owner`) and could do so by path; 0 for none.
    opener: u64,
}

impl FileObject {
    /// One more leave to write the file, for a mapping that may change it
    /// after this object goes; `None` if it has none, or its filesystem
    /// counts none.
    pub fn another_writer(&self) -> Option<Writer> {
        self.writer.as_ref().map(Writer::again)
    }

    /// An object for `at`, acting for `name`.
    pub fn new(at: Location, name: Identity) -> Option<FileRef> {
        FileObject::with(at, Description::default(), name)
    }

    /// An object for `at`, with `description`'s flags, acting for `name`.
    pub fn with(at: Location, description: Description, name: Identity) -> Option<FileRef> {
        FileObject::opened(at, description, None, name)
    }

    /// An object for the place `of` is, with its flags and where it was
    /// opened, acting for `name` (radix-names(2)'s `stamp`), in whoever's
    /// process it is used.
    pub fn stamped(of: &FileObject, name: Identity) -> Option<FileRef> {
        FileObject::again(of, of.at.clone(), name)
    }

    /// An object for the place `of` is, as [`FileObject::stamped`] makes
    /// one for the same name, through which no socket is reached by its name
    /// ([`Location::without_sockets`]).
    pub fn without_sockets(of: &FileObject) -> Option<FileRef> {
        FileObject::again(of, of.at.without_sockets(), of.name.clone())
    }

    /// An object for `at`, the place `of` is, with its flags and where it was
    /// opened, acting for `name`.
    fn again(of: &FileObject, at: Location, name: Identity) -> Option<FileRef> {
        let description = Description { writes_by_user: false, ..of.description() };
        let mut made = FileObject::opened(at, description, None, name)?;
        // Nothing else refers to it yet.
        alloc::sync::Arc::get_mut(&mut made)?.opened = of.opened;
        Some(made)
    }

    /// An object for `at`, with `description`'s flags, opened by a path
    /// from a directory and acting for `name`: `from` holds where the
    /// directory was opened and the path. A mount's root has its own path,
    /// which the tree keeps.
    pub fn opened(
        at: Location,
        description: Description,
        from: Option<(&Opened, &[u8])>,
        name: Identity,
    ) -> Option<FileRef> {
        FileObject::opened_as(at, None, description, from, name, None, 0)
    }

    /// [`FileObject::opened`], with the node's kind when the caller has
    /// asked it already: asking is a call through the node's filesystem.
    /// A file opened to write comes with the open's `writer`
    /// ([`radix_vfs::mount::Vfs::open_file`]), which goes with the object.
    /// `opener` is the process that may change it as [`FileObject::is_own`]
    /// says, 0 for none.
    #[allow(unsafe_code)]
    pub fn opened_as(
        at: Location,
        kind: Option<Kind>,
        description: Description,
        from: Option<(&Opened, &[u8])>,
        name: Identity,
        writer: Option<Writer>,
        opener: u64,
    ) -> Option<FileRef> {
        // Only a node of a pipe's, a socket's or a character device's kind
        // can be one.
        let special = match kind.unwrap_or_else(|| at.node.kind()) {
            Kind::Pipe if pipe::end_of(&at.node).is_some() => Special::Pipe,
            Kind::Socket if socket::socket_of(&at.node).is_some() => Special::Socket,
            Kind::Socket if inet::socket_of(&at.node).is_some() => Special::Inet,
            Kind::CharDevice if tty::handle_of(&at.node).is_some() => Special::Tty,
            Kind::CharDevice if watch_file::watch_file_of(&at.node).is_some() => Special::Watch,
            Kind::CharDevice if counter::counter_of(&at.node).is_some() => Special::Counter,
            Kind::CharDevice if timer_file::timer_of(&at.node).is_some() => Special::TimerFile,
            Kind::CharDevice if signal_file::signal_file_of(&at.node).is_some() => {
                Special::SignalFile
            }
            Kind::CharDevice if process_file::process_file_of(&at.node).is_some() => {
                Special::ProcessFile
            }
            Kind::CharDevice if kmsg::is_kmsg(&at.node) => Special::Kmsg,
            Kind::CharDevice if crate::input::is_input(&at.node) => Special::Input,
            Kind::CharDevice if fuse::channel_of(&at.node).is_some() => Special::Fuse,
            Kind::CharDevice if tunnel::end_of(&at.node).is_some() => Special::Tunnel,
            Kind::CharDevice if capture::end_of(&at.node).is_some() => Special::Capture,
            Kind::CharDevice if crate::audio::is_audio(&at.node) => Special::Audio,
            Kind::CharDevice if crashes::is_crashes(&at.node) => Special::Crashes,
            Kind::CharDevice if crate::display::is_display(&at.node) => Special::Display,
            Kind::CharDevice if device_changes::is_device_changes(&at.node) => {
                Special::DeviceChanges
            }
            Kind::CharDevice if device_changes::is_supply_changes(&at.node) => {
                Special::SupplyChanges
            }
            Kind::CharDevice if ipmi::is_ipmi(&at.node) => Special::Ipmi,
            Kind::CharDevice if tpm::is_tpm(&at.node) => Special::Tpm,
            Kind::CharDevice if usb_packets::opened_of(&at.node).is_some() => Special::UsbPackets,
            _ => Special::No,
        };
        // The devices are the last kinds: one comparison for the others.
        let offset = if special >= Special::Kmsg { device_opened(special) } else { 0 };
        let heap = radix_mm::HEAP.with(radix_mm::Flags::MAY_SLEEP);
        // Made where it stays, and its `Opened` worked out there: an object
        // is too big to move for free. Nothing else refers to it yet, so it
        // needs no check that it is the only reference.
        let mut object: alloc::sync::Arc<core::mem::MaybeUninit<FileObject>, _> =
            alloc::sync::Arc::try_new_uninit_in(heap).ok()?;
        // SAFETY: the allocation was just made; no other `Arc` or `Weak`
        // to it exists.
        let place = unsafe { alloc::sync::Arc::get_mut_unchecked(&mut object) }.as_mut_ptr();
        // Each field written where it stays: written as one value, the
        // object was put together on the stack and then copied, 104 bytes
        // in a `rep movsq` whose start costs more than the copy.
        // SAFETY: `place` is the new allocation's, which nothing else can
        // reach yet; each field is written once, before anything reads it.
        unsafe {
            (&raw mut (*place).at).write(at);
            (&raw mut (*place).offset).write(Mutex::new(offset));
            (&raw mut (*place).list_end).write(AtomicU64::new(0));
            (&raw mut (*place).flags).write(AtomicU32::new(description.bits()));
            (&raw mut (*place).owner).write(SpinLock::new(Owner::NONE));
            (&raw mut (*place).locked).write(AtomicBool::new(false));
            (&raw mut (*place).special).write(special);
            (&raw mut (*place).next).write(SpinLock::new(Link { queued: false, next: None }));
            (&raw mut (*place).name).write(name);
            (&raw mut (*place).parent).write(None);
            (&raw mut (*place).long_name).write(None);
            (&raw mut (*place).writer).write(writer);
            (&raw mut (*place).opener).write(opener);
            Opened::write_at(&raw mut (*place).opened, &(*place).at, from);
        }
        // SAFETY: written just above.
        let object = unsafe { object.assume_init() };
        if special == Special::Input {
            // A reader from now, at the address it stays at.
            crate::input::opened(&object);
        }
        Some(object)
    }

    /// Whether process `number`, which acts for `user`, may change its
    /// owner, mode, times and attributes though its capability may only
    /// read: it opened it, where it could change them by path, and still
    /// acts for the user it opened it for. Nobody it hands the capability
    /// to may: an app given one file to read cannot make it another's.
    pub fn is_own(&self, number: u64, user: u32) -> bool {
        self.opener == number && self.name.user == user
    }

    /// Whether the calling process may use the write right of a capability
    /// to it, a directory: not if it was opened to be written through for
    /// one user alone and the process acts for another.
    pub fn may_write_through(&self) -> bool {
        self.flags.load(Ordering::Relaxed) & WRITES_BY_USER == 0
            || crate::sched::running()
                .and_then(|me| me.user().map(|user| user.process.user()))
                .is_some_and(|user| user == self.name.user)
    }

    /// Its status flags.
    pub fn description(&self) -> Description {
        Description::from_bits(self.flags.load(Ordering::Acquire))
    }

    /// Changes its status flags. The bits of the word that are not one of a
    /// [`Description`]'s stay.
    pub fn set_description(&self, description: Description) {
        let kept = OPENED_FOR_WRITING | OPEN_TOLD | TOUCHED | SENT;
        let _ = self.flags.try_update(Ordering::Release, Ordering::Acquire, |old| {
            Some(description.bits() | (old & kept))
        });
    }

    /// Notes that the watches of its file were told of its open (for
    /// writing, if `for_writing`), and sets the directory it was opened
    /// in, whose watches hear its changes with its name: its last close
    /// is told to them as well. `name` is its name there. Called once, by
    /// the open that made it, while nothing else refers to it.
    pub fn open_told(&mut self, directory: Option<NodeRef>, name: &[u8], for_writing: bool) {
        if directory.is_some() && self.opened.is_cut() {
            // With no memory for it, the watches hear of the changes
            // without a name.
            self.long_name = notify::named(name).ok();
        }
        self.parent = directory;
        let bits = OPEN_TOLD | if for_writing { OPENED_FOR_WRITING } else { 0 };
        *self.flags.get_mut() |= bits;
    }

    /// The directory it was opened in, if the watches were told it was
    /// opened there.
    pub fn parent(&self) -> Option<&NodeRef> {
        self.parent.as_ref()
    }

    /// The last name of the path it was opened by, which its directory's
    /// watches hear its changes with: none if the path is not known or is
    /// `/`, or was cut with no memory for the name.
    pub fn last_name(&self) -> Option<&[u8]> {
        if let Some(name) = &self.long_name {
            return Some(name);
        }
        let (path, cut) = self.opened.path()?;
        let name = path.rsplit(|&byte| byte == b'/').next()?;
        (!cut && !name.is_empty()).then_some(name)
    }

    /// Its owner.
    pub fn owner(&self) -> Owner {
        *self.owner.lock()
    }

    /// Makes `owner` its owner, and returns the one it had.
    pub fn set_owner(&self, owner: Owner) -> Owner {
        core::mem::replace(&mut *self.owner.lock(), owner)
    }

    /// Its address, which owns its locks.
    pub fn address(&self) -> usize {
        core::ptr::from_ref(self).addr()
    }

    /// Notes that it has been read, written, moved or asked a request, if
    /// it was not already: a load first, so that a description in use
    /// writes the shared word once.
    #[inline(always)]
    pub fn touch(&self) {
        if self.flags.load(Ordering::Relaxed) & TOUCHED == 0 {
            self.flags.fetch_or(TOUCHED, Ordering::Relaxed);
        }
    }

    /// Whether it has been read, written, moved or asked a request
    /// ([`FileObject::touch`]).
    pub fn touched(&self) -> bool {
        self.flags.load(Ordering::Relaxed) & TOUCHED != 0
    }

    /// Notes that it has been sent through a Unix socket, if it was not
    /// already, as [`FileObject::touch`] notes a use.
    fn note_sent(&self) {
        if self.flags.load(Ordering::Relaxed) & SENT == 0 {
            self.flags.fetch_or(SENT, Ordering::Relaxed);
        }
    }

    /// Whether it has been sent through a Unix socket, to be held by its
    /// receivers through objects of their own ([`SENT`]).
    pub fn sent(&self) -> bool {
        self.flags.load(Ordering::Relaxed) & SENT != 0
    }

    /// Notes that it has taken a lock, which goes when it does.
    pub fn note_locked(&self) {
        self.locked.store(true, Ordering::Release);
    }

    /// The end of a pipe it is of, if it is of one.
    pub fn pipe_end(&self) -> Option<&pipe::End> {
        if self.special == Special::Pipe { pipe::end_of(&self.at.node) } else { None }
    }

    /// The socket it is of, if it is of one.
    pub fn socket(&self) -> Option<&socket::Socket> {
        if self.special == Special::Socket { socket::socket_of(&self.at.node) } else { None }
    }

    /// The network socket it is of, if it is of one.
    pub fn inet(&self) -> Option<&inet::InetSocket> {
        if self.special == Special::Inet { inet::socket_of(&self.at.node) } else { None }
    }

    /// The side of a terminal it is of, if it is of one.
    pub fn tty_handle(&self) -> Option<&tty::Handle> {
        if self.special == Special::Tty { tty::handle_of(&self.at.node) } else { None }
    }

    /// The watch file it is of, if it is of one.
    pub fn watch_file(&self) -> Option<&watch_file::WatchFile> {
        if self.special == Special::Watch { watch_file::watch_file_of(&self.at.node) } else { None }
    }

    /// The event counter it is of, if it is of one.
    pub fn counter(&self) -> Option<&counter::Counter> {
        if self.special == Special::Counter { counter::counter_of(&self.at.node) } else { None }
    }

    /// The timer file it is of, if it is of one.
    pub fn timer_file(&self) -> Option<&timer_file::TimerFile> {
        if self.special == Special::TimerFile { timer_file::timer_of(&self.at.node) } else { None }
    }

    /// The signal file it is of, if it is of one.
    pub fn signal_file(&self) -> Option<&signal_file::SignalFile> {
        if self.special == Special::SignalFile {
            signal_file::signal_file_of(&self.at.node)
        } else {
            None
        }
    }

    /// The process file it is of, if it is of one.
    pub fn process_file(&self) -> Option<&process_file::ProcessFile> {
        if self.special == Special::ProcessFile {
            process_file::process_file_of(&self.at.node)
        } else {
            None
        }
    }

    /// Whether it is of `/devices/kmsg`.
    pub fn is_kmsg(&self) -> bool {
        self.special == Special::Kmsg
    }

    /// Whether it is of an input file.
    pub fn is_input(&self) -> bool {
        self.special == Special::Input
    }

    /// The connection of `/devices/fuse` it is of, if it is of one.
    pub fn fuse_channel(&self) -> Option<&fuse::Channel> {
        if self.special == Special::Fuse { fuse::channel_of(&self.at.node) } else { None }
    }

    /// Whether it is the program's end of a tunnel.
    pub fn is_tunnel(&self) -> bool {
        self.special == Special::Tunnel
    }

    /// Whether it is a packet capture's file.
    pub fn is_capture(&self) -> bool {
        self.special == Special::Capture
    }

    /// Whether it is of a sound output, or of `speech`.
    pub fn is_audio(&self) -> bool {
        self.special == Special::Audio
    }

    /// Whether it is of `/devices/crashes`.
    pub fn is_crashes(&self) -> bool {
        self.special == Special::Crashes
    }

    /// Whether it is a holder's file of `/devices/display`.
    pub fn is_display(&self) -> bool {
        self.special == Special::Display
    }

    /// Whether it is of `/kernel/device_changes`.
    pub fn is_device_changes(&self) -> bool {
        self.special == Special::DeviceChanges
    }

    /// Whether it is of `/kernel/supply_changes`.
    pub fn is_supply_changes(&self) -> bool {
        self.special == Special::SupplyChanges
    }

    /// Whether it is of `/devices/ipmi0`.
    pub fn is_ipmi(&self) -> bool {
        self.special == Special::Ipmi
    }

    /// Whether it is of `/devices/tpm0`.
    pub fn is_tpm(&self) -> bool {
        self.special == Special::Tpm
    }

    /// The open phone, camera, smart card reader or security key it is, if
    /// it is one.
    pub fn usb_packets(&self) -> Option<&usb_packets::Opened> {
        if self.special == Special::UsbPackets {
            usb_packets::opened_of(&self.at.node)
        } else {
            None
        }
    }

    /// Whether its reads and writes are a pipe's, a socket's, a terminal's
    /// or a device's, not a node's: one comparison, for the paths that
    /// plain files take.
    pub fn is_special(&self) -> bool {
        self.special != Special::No
    }

    /// Whether `poll` finds what it is ready for in its node's
    /// [`radix_vfs::Node::poll_events`], with no lock to wait for: a
    /// pipe's end, a Unix socket and a terminal's side.
    pub fn polls_now(&self) -> bool {
        matches!(self.special, Special::Pipe | Special::Socket | Special::Tty)
    }
}

/// A description of a device was made: returns its first offset.
#[cold]
fn device_opened(special: Special) -> u64 {
    match special {
        Special::Kmsg => {
            kmsg::opened();
            0
        }
        _ => 0,
    }
}

impl Drop for FileObject {
    fn drop(&mut self) {
        match self.special {
            Special::Kmsg => kmsg::closed(),
            Special::Audio => crate::audio::closed(self),
            Special::Display => crate::display::closed(self),
            Special::Input => crate::input::closed(self),
            Special::Ipmi => ipmi::closed(self),
            Special::Tpm => tpm::closed(self),
            _ => {}
        }
        if self.locked.load(Ordering::Acquire) {
            locks::description_gone(&self.at.node, self.address());
        }
        let bits = self.flags.load(Ordering::Acquire);
        if bits & OPEN_TOLD != 0 && notify::watched() {
            let closed = if bits & OPENED_FOR_WRITING != 0 {
                radix_linux::notify::IN_CLOSE_WRITE
            } else {
                radix_linux::notify::IN_CLOSE_NOWRITE
            };
            notify::of_file(self, closed);
        }
    }
}

/// The first of the released objects waiting to be dropped, linked
/// through their `next`, so that queueing one never needs memory.
static DROPPED: SpinLock<Option<FileRef>> = SpinLock::new(None);
/// Whether any object waits in [`DROPPED`], so that the store's changes
/// need not take its lock to see that none does.
static ANY_DROPPED: AtomicBool = AtomicBool::new(false);

/// Lets go of a released object, with the store's locks held: at once if
/// that can only free memory, or else queued until the locks have gone.
/// Only its node can be the last reference that goes: no mount is ever
/// unmounted while a handle holds a place on it. A terminal's side, whose
/// last description going may hang the terminal up and send signals, and
/// a display holder's file, whose going passes the front on and may draw
/// a screen, and an input file, whose going takes the input hub's lock,
/// and one of a USB device's packets, whose buffers go with it, are on `dev`,
/// whose drops are light otherwise.
pub fn release(file: FileRef) {
    // Its close is told to the watches of its file, which takes locks
    // and memory: later too.
    let tells = file.flags.load(Ordering::Relaxed) & OPEN_TOLD != 0 && notify::watched();
    let light = file.tty_handle().is_none()
        && !file.is_display()
        && !file.is_input()
        && file.usb_packets().is_none();
    if file.at.mount.light_drops() && light && !tells {
        drop(file);
    } else {
        defer_drop(file);
    }
}

/// An object's place in [`DROPPED`].
struct Link {
    /// Whether it waits there: from when [`defer_drop`] queues it until
    /// [`drop_deferred`] takes it off, just before it drops the queue's
    /// reference.
    queued: bool,
    /// The released object after it.
    next: Option<FileRef>,
}

/// Queues a released object to be dropped once the store's locks have
/// gone. An object released through several capabilities' objects
/// before the queue is drained is queued once: each later reference goes
/// at once, as a count, since the queue's own reference outlives it.
/// Queueing it again would overwrite its link, and drop the rest of the
/// queue with the locks held.
fn defer_drop(file: FileRef) {
    let mut head = DROPPED.lock();
    // SAFETY: `file` keeps the object alive until it is either dropped
    // while the queue holds a reference of its own, below, or moved into
    // the queue, which drops nothing while `head` is held; `link` goes
    // before either can let go of the queue's reference.
    #[allow(unsafe_code)]
    let object = unsafe { &*FileRef::as_ptr(&file) };
    let mut link = object.next.lock();
    if link.queued {
        // The queue drops its reference only after taking `link` and
        // marking the object taken off: this one is not the last.
        drop(file);
        return;
    }
    link.queued = true;
    link.next = head.take();
    drop(link);
    *head = Some(file);
    ANY_DROPPED.store(true, Ordering::Release);
    crate::caps::queued();
}

/// Drops the objects [`defer_drop`] queued, and those their drops queue
/// in turn: a Unix socket's last reference held by another's queue
/// (`pipe::Passed`). Called with no lock held.
pub fn drop_deferred() {
    while ANY_DROPPED.load(Ordering::Acquire) {
        let mut list = {
            let mut head = DROPPED.lock();
            ANY_DROPPED.store(false, Ordering::Release);
            head.take()
        };
        // One after another, never recursively. Once taken off, an object
        // released again meanwhile is queued again, with its own reference.
        while let Some(file) = list {
            list = {
                let mut link = file.next.lock();
                link.queued = false;
                link.next.take()
            };
            drop(file);
        }
    }
}

/// The tree, once [`init`] has run.
static VFS: Once<Vfs> = Once::new();

/// The tree.
pub fn vfs() -> Option<&'static Vfs> {
    VFS.get()
}

/// The most bytes the root's files may hold: it holds mount points.
const ROOT_MAX: u64 = 1 << 20;

/// Sets the storage compartments up and makes the tree's root.
pub fn init() {
    radix_block::mem::set_page_source(
        <Arch as Devices>::alloc_cache_page,
        <Arch as Devices>::alloc_spare_page,
    );
    radix_vfs::set_clock(|| <Arch as Timer>::wall_clock_ns().unwrap_or(0));
    radix_vfs::set_dirtied(disk::account::dirtied);
    radix_vfs::set_room(radix_vfs::Room {
        due: writeback::is_look_due,
        make: writeback::keep_memory_free,
        is_short: writeback::is_short,
        set_holding: |holds| crate::sched::running().is_some_and(|me| me.set_holding(holds)),
    });
    radix_vfs::set_random(radix_random::fill);
    radix_vfs::owners::set_bad_record(|node| {
        warn!("Files: the owner record of node {node} does not parse; it shows its real owner");
    });
    fuse::init();
    // The root's own mode is Linux's for its rootfs; Spark makes the
    // directories in it.
    let made = tmpfs(ROOT_MAX, 0o755).and_then(|root| Vfs::new(fs_ref(root)?, "tmpfs"));
    match made {
        Ok(tree) => {
            let _ = VFS.set(tree);
            info!("Files: the root is a tmpfs; Spark mounts the rest");
        }
        Err(err) => error!("Files: could not make the root: {err}"),
    }
    devfs::init();
}

/// Makes an empty tmpfs of at most `max` bytes, mounted on a new
/// directory `name` in the root, and returns its root: the tree the fuzz
/// test lets its programs loose in.
pub fn scratch_tree(name: &str, max: u64) -> radix_vfs::Result<Location> {
    let tree = vfs().ok_or(Error::NotFound)?;
    let root = tree.root();
    let k = &Who::KERNEL;
    tree.make_directory(k, &root, name, radix_vfs::Access::default_for(Kind::Directory))?;
    let mounted = tmpfs(max, TMPFS_MODE)
        .and_then(fs_ref)
        .and_then(|fs| tree.mount(k, &root, name, fs, "tmpfs", false));
    if let Err(err) = mounted {
        let _ = tree.remove(k, &root, name);
        return Err(err);
    }
    tree.open(k, &root, name, OpenFlags { directory: true, ..OpenFlags::default() })
}

/// Takes a tree [`scratch_tree`] made away, with whatever was mounted in
/// it since. Fails with in_use while anything holds a place in it.
pub fn remove_scratch_tree(name: &str) -> radix_vfs::Result<()> {
    let tree = vfs().ok_or(Error::NotFound)?;
    let root = tree.root();
    tree.unmount_tree(&Who::KERNEL, &root, name)?;
    tree.remove(&Who::KERNEL, &root, name)
}

/// The mode of a mounted tmpfs's root, as Linux has it: all may make
/// files there, and remove only their own (ADR 0213). Spark narrows those
/// that are not `/tmp`.
const TMPFS_MODE: u16 = 0o1777;

/// An empty tmpfs whose files may hold `max` bytes together, and whose
/// root has `mode`. As on Linux, it may hold one file or directory for
/// every two pages of memory.
fn tmpfs(max: u64, mode: u16) -> radix_vfs::Result<radix_vfs::KArc<Tmpfs>> {
    Tmpfs::new(max, FRAMES.managed_pages() / 2, mode)
}

/// The domain that the pages of a tmpfs's files are charged to.
struct Pays(DomainRef);

impl Payer for Pays {
    fn charge(&self, pages: u64) -> radix_vfs::Result<()> {
        self.0.charge(pages).map_err(|_| Error::NoSpace)
    }

    fn uncharge(&self, pages: u64) {
        self.0.uncharge(pages);
    }
}

/// A tmpfs on a mount in no tree, and its root (radix-directory(2)'s
/// `temporary_filesystem`): an app's child has one as its `/tmp` (ADR 1472).
/// Its files hold `size` bytes together, or half of memory if that is 0 or
/// more than that, charged to `domain`, and it may hold a file or directory
/// for each page of them.
///
/// # Errors
///
/// [`Error::NoMemory`] if the kernel's memory for it runs out.
pub fn tmpfs_apart(
    size: u64,
    domain: DomainRef,
) -> radix_vfs::Result<(NodeRef, radix_vfs::mount::MountRef)> {
    const PAGE: u64 = PAGE_SIZE as u64;
    let most = FRAMES.managed_pages() / 2;
    let pages = match size.div_ceil(PAGE) {
        0 => most,
        pages => pages.min(most),
    };
    let payer: radix_vfs::KArc<dyn Payer> = mem::arc(Pays(domain))?;
    let fs = Tmpfs::paid_by(Some(payer), pages * PAGE, pages, TMPFS_MODE)?;
    let root = fs.root();
    Ok((root, radix_vfs::mount::Mount::apart(fs_ref(fs)?, "tmpfs")?))
}

/// A filesystem, as the mount table takes it.
fn fs_ref<T: FileSystem + 'static>(fs: radix_vfs::KArc<T>) -> radix_vfs::Result<FsRef> {
    Ok(fs)
}

/// What a filesystem made for `mount` is: the filesystem, and what it was
/// mounted from, for `/processes/mounts`.
pub struct Made {
    /// The filesystem.
    pub fs: FsRef,
    /// The device's name, or the filesystem kind's.
    pub source: radix_klog::TextBuf<32>,
}

/// How a disk's filesystem is mounted.
#[derive(Clone, Copy, Default)]
pub struct Flags {
    /// Refusing every change.
    pub read_only: bool,
    /// Compressing the data written with zstd: Btrfs only (ADR 0134).
    pub compress: bool,
    /// Writing an NTFS that Windows hibernated with anyway, throwing the
    /// hibernation away: NTFS only (ADR 0238).
    pub discard_hibernation: bool,
    /// The user whose every file on it is and who alone reads it: FAT,
    /// exFAT and NTFS only, which keep no owners (ADR 1223).
    pub owner: Option<u32>,
}

/// Makes a filesystem of the kind named `kind` for `mount`: `fat`,
/// `exfat`, `btrfs`, `ext4`, `ntfs`, `udf` and `iso9660` on the block device
/// `source` stands for, the others from nothing, mounted as `flags` say. A Btrfs that
/// Radix cannot write yet, an exFAT with two tables, an ext4 with features
/// Radix only reads, or an NTFS that Windows left dirty, hibernated or
/// with a log to replay, fails a writable mount with `NotSupported` (ADRs
/// 0130, 0140, 0141 and 0237), and mounts read-only.
pub fn make(kind: &str, source: Option<&NodeRef>, flags: Flags) -> radix_vfs::Result<Made> {
    let Flags { read_only, compress, discard_hibernation, owner } = flags;
    use core::fmt::Write;
    let mut name = radix_klog::TextBuf::<32>::new();
    let fs: FsRef = match kind {
        "tmpfs" => {
            // As on Linux, a tmpfs may fill half of memory.
            let max = FRAMES.managed_pages() * PAGE_SIZE as u64 / 2;
            fs_ref(tmpfs(max, TMPFS_MODE)?)?
        }
        "fat" | "exfat" | "btrfs" | "ext4" | "ntfs" | "iso9660" | "udf" => {
            let node = source.ok_or(Error::NotBlockDevice)?;
            let device = node.block_device().ok_or(Error::NotBlockDevice)?;
            if radix_block::swap::is_on(&*device) {
                return Err(Error::InUse);
            }
            let _ = match disk::name_of(&device) {
                Some(disk) => name.write_str(disk.as_str()),
                None => name.write_str(kind),
            };
            match kind {
                "fat" => mount_fat(device, read_only, owner)?,
                "exfat" => mount_exfat(device, read_only, owner)?,
                "ext4" => mount_ext4(device, read_only)?,
                "ntfs" => {
                    let options = radix_ntfs::fs::Options { read_only, discard_hibernation, owner };
                    mount_ntfs(device, name.as_str(), options)?
                }
                "iso9660" => mount_iso9660(device, read_only)?,
                "udf" => mount_udf(device, read_only)?,
                _ => mount_btrfs(device, name.as_str(), read_only, compress)?,
            }
        }
        "shm" => {
            // As a tmpfs: half of memory, and a file for every two pages.
            let pages = FRAMES.managed_pages() / 2;
            fs_ref(shm::ShmFs::new(pages, FRAMES.managed_pages() / 2)?)?
        }
        "proc" => procfs::make()?,
        "sys" => sysfs::make()?,
        "dev" => devfs::make()?,
        // A `/devices` of one class, for a service's view (ADR 0473).
        "dev_disks" => devfs::make_class(devfs::Class::Disks)?,
        "dev_efi_system" => devfs::make_class(devfs::Class::EfiSystem)?,
        "bootfs" => boot_archive::system()?,
        _ => return Err(Error::UnknownFilesystem),
    };
    if name.as_str().is_empty() {
        let _ = name.write_str(fs.kind().name());
    }
    Ok(Made { fs, source: name })
}

/// Mounts the FAT filesystem on `device`. A function of its own, as each
/// filesystem's mount is, so that a mount system call's stack holds only
/// the frames of the one it makes.
#[inline(never)]
fn mount_fat(
    device: radix_block::DeviceRef,
    read_only: bool,
    owner: Option<u32>,
) -> radix_vfs::Result<FsRef> {
    fs_ref(radix_fat::FatFs::mount_for(device, read_only, owner)?)
}

/// Mounts the exFAT filesystem on `device` ([`mount_fat`]).
#[inline(never)]
fn mount_exfat(
    device: radix_block::DeviceRef,
    read_only: bool,
    owner: Option<u32>,
) -> radix_vfs::Result<FsRef> {
    fs_ref(radix_exfat::ExfatFs::mount_for(device, read_only, owner)?)
}

/// Mounts the ext4 filesystem on `device` ([`mount_fat`]).
#[inline(never)]
fn mount_ext4(device: radix_block::DeviceRef, read_only: bool) -> radix_vfs::Result<FsRef> {
    fs_ref(radix_ext4::Ext4Fs::mount(device, read_only)?)
}

/// Mounts the ISO 9660 filesystem on `device` ([`mount_fat`]): read-only,
/// a writable mount failing with `ReadOnly` (ADR 0245).
#[inline(never)]
fn mount_iso9660(device: radix_block::DeviceRef, read_only: bool) -> radix_vfs::Result<FsRef> {
    fs_ref(radix_iso9660::IsoFs::mount(device, read_only)?)
}

/// Mounts the UDF filesystem on `device` ([`mount_iso9660`]).
#[inline(never)]
fn mount_udf(device: radix_block::DeviceRef, read_only: bool) -> radix_vfs::Result<FsRef> {
    fs_ref(radix_udf::UdfFs::mount(device, read_only)?)
}

/// Mounts the NTFS filesystem on `device`, the disk `name` ([`mount_fat`]),
/// as `options` say. Mounted read-only, it says why it could not be
/// written, if that is so (ADR 0237); and it says when it threw a
/// hibernation away (ADR 0238).
#[inline(never)]
fn mount_ntfs(
    device: radix_block::DeviceRef,
    name: &str,
    options: radix_ntfs::fs::Options,
) -> radix_vfs::Result<FsRef> {
    let fs = radix_ntfs::NtfsFs::mount_with(device, options)?;
    if let Some(why) = fs.kept_from_writing() {
        warn!("Files: the NTFS of {name} is only read: {why}");
    }
    if fs.discarded_hibernation() {
        warn!(
            "Files: the NTFS of {name} is written although Windows hibernated with it, as its \
             owner asked: Windows starts afresh, without what it left open, and checks the volume"
        );
    }
    fs_ref(fs)
}

/// A Btrfs filesystem mounted: its ID, the disk it was mounted from, and
/// the filesystem while it lasts.
struct Mounted {
    id: [u8; 16],
    first: radix_block::DeviceRef,
    /// How many of its disks were missing when the log last said.
    missing: usize,
    fs: alloc::sync::Weak<radix_btrfs::BtrfsFs, mem::Alloc>,
}

/// The Btrfs filesystems mounted, so that a disk of one is not mounted
/// again on its own (ADR 0153). It is held through a Btrfs mount, so that
/// two mounts cannot make one filesystem twice.
static BTRFS: Mutex<Option<mem::KVec<Mounted>>> = Mutex::new(None);

/// Mounts the Btrfs filesystem on `device`, the disk or partition `name`,
/// with the disks of it among the others ([`mount_fat`]). With a disk
/// missing it mounts while the others hold a copy of all of it, and the
/// log warns (ADR 0153). A disk of a Btrfs mounted already fails with
/// `InUse`, unless it is the disk that one was mounted from and both
/// mounts write, or neither does: then this mount gets that filesystem
/// too, as on Linux.
#[inline(never)]
fn mount_btrfs(
    device: radix_block::DeviceRef,
    name: &str,
    read_only: bool,
    compress: bool,
) -> radix_vfs::Result<FsRef> {
    let id = radix_btrfs::BtrfsFs::id_of(&device)?;
    let mut mounted = BTRFS.lock();
    let mounted = mounted.get_or_insert_with(mem::vec);
    mounted.retain(|m| m.fs.strong_count() > 0);
    let fs = match mounted.iter().find(|m| m.id == id) {
        Some(m) => {
            let fs = m.fs.upgrade().ok_or(Error::InUse)?;
            if !radix_vfs::KArc::ptr_eq(&m.first, &device) || fs.writable() == read_only {
                return Err(Error::InUse);
            }
            fs
        }
        None => {
            let fs = mount_btrfs_disks(&device, read_only)?;
            warn_missing(name, &fs);
            let (first, missing) = (device, fs.disks().1);
            let weak = radix_vfs::KArc::downgrade(&fs);
            mem::push(mounted, Mounted { id, first, missing, fs: weak })?;
            fs
        }
    };
    if !read_only {
        fs.set_compress(compress);
    }
    fs_ref(fs)
}

/// Puts `device` in the place of disk `devid` of the Btrfs `fs`, and
/// rebuilds onto it (ADR 0155). Fails with `InUse` while `device` is a
/// swap area, holds a mount, or is a disk of a mounted Btrfs, and as
/// [`radix_vfs::FileSystem::replace_disk`] does. Btrfs mounts wait
/// meanwhile, so that none takes the disk.
pub fn replace_disk(
    fs: &FsRef,
    devid: u64,
    device: radix_block::DeviceRef,
) -> radix_vfs::Result<radix_vfs::Scrub> {
    let mounted = BTRFS.lock();
    let name = free_disk(&mounted, &device)?;
    let counts = fs.replace_disk(devid, device)?;
    let name = name.as_ref().map_or("?", |n| n.as_str());
    info!(
        "Btrfs: disk {devid} replaced by {name}, and rebuilt from the other disks' copies; {} \
         errors no copy mends",
        counts.uncorrectable_errors
    );
    Ok(counts)
}

/// Adds `device` to the disks of the Btrfs `fs` (ADR 0159), and returns
/// its device ID. Fails with `InUse` as [`replace_disk`] does, and as
/// [`radix_vfs::FileSystem::add_disk`] does. Btrfs mounts wait meanwhile,
/// so that none takes the disk.
pub fn add_disk(fs: &FsRef, device: radix_block::DeviceRef) -> radix_vfs::Result<u64> {
    let mounted = BTRFS.lock();
    let name = free_disk(&mounted, &device)?;
    let devid = fs.add_disk(device)?;
    let name = name.as_ref().map_or("?", |n| n.as_str());
    info!("Btrfs: {name} added as disk {devid}");
    Ok(devid)
}

/// Sizes disk `devid` of the Btrfs `fs` to `size` bytes, or to all of its
/// device (ADRs 0327 and 0982), as [`radix_vfs::FileSystem::resize_disk`] does, and
/// returns its size.
pub fn resize_disk(fs: &FsRef, devid: u64, size: u64) -> radix_vfs::Result<u64> {
    let size = fs.resize_disk(devid, size)?;
    info!("Btrfs: disk {devid} resized; it is {} now", disk::Size(size));
    Ok(size)
}

/// The name of `device`, if it has one, when no mount, swap area or
/// mounted Btrfs uses it; `InUse` otherwise.
fn free_disk(
    mounted: &Option<mem::KVec<Mounted>>,
    device: &radix_block::DeviceRef,
) -> radix_vfs::Result<Option<disk::Name>> {
    let mut name = None;
    disk::for_each(|entry| {
        if radix_vfs::KArc::ptr_eq(&entry.device, device) {
            name = Some(entry.name.clone());
        }
    });
    let mut holds_mount = false;
    if let (Some(name), Some(vfs)) = (&name, vfs()) {
        vfs.mounts(|mount| holds_mount |= mount.source() == name.as_str());
    }
    let btrfs_disk =
        mounted.iter().flatten().filter_map(|m| m.fs.upgrade()).any(|other| other.has_disk(device));
    if holds_mount || btrfs_disk || radix_block::swap::is_on(&**device) {
        return Err(Error::InUse);
    }
    Ok(name)
}

/// What uses `device`, as radix-block(2)'s GET_IN_USE has it: the
/// IN_USE flags of a mount from it, its swap area on, a Btrfs mounted
/// from another of its disks, and a BitLocker volume of it unlocked; 0 if
/// nothing does. For rdisk(8), and for re-reading a partition table
/// (ADR 0301), which leaves alone what is in use.
pub fn uses(device: &radix_block::DeviceRef) -> u32 {
    uses_waiting(device, true).unwrap_or(0)
}

/// [`uses`], without waiting for the mount table: `None` while another
/// holds it, as an unmount does while it syncs. For a disk's driver's
/// thread, which locks a drive's medium in while it is used (ADR 0430):
/// the sync may be waiting for that thread. A Btrfs mounted from another
/// of the device's disks is not looked for: the reference to it this
/// would hold for a moment could be its last, and the thread the one to
/// unmount it.
pub fn uses_now(device: &radix_block::DeviceRef) -> Option<u32> {
    uses_waiting(device, false)
}

/// [`uses`], waiting for the mount table if `wait`, else `None` if
/// another holds it, and without the Btrfs mounts then ([`uses_now`]).
fn uses_waiting(device: &radix_block::DeviceRef, wait: bool) -> Option<u32> {
    use radix_abi::block as request;
    let mut uses = 0;
    let name = disk::name_of(device);
    let mut mounted = false;
    if let (Some(name), Some(vfs)) = (&name, vfs()) {
        let from_it = |mount: &radix_vfs::mount::Mount| mount.source() == name.as_str();
        if wait {
            vfs.mounts(|mount| mounted |= from_it(mount));
        } else {
            vfs.try_mounts(|mount| mounted |= from_it(mount))?;
        }
    }
    if mounted {
        uses |= request::IN_USE_MOUNTED;
    }
    if radix_block::swap::is_on(&**device) {
        uses |= request::IN_USE_SWAP;
    }
    // Dropped once the lock is let go: the last reference unmounts.
    let mut held = mem::vec();
    let mut btrfs = false;
    if wait {
        for fs in BTRFS.lock().iter().flatten().filter_map(|m| m.fs.upgrade()) {
            btrfs |= fs.has_disk(device);
            let _ = mem::push(&mut held, fs);
        }
    }
    drop(held);
    if btrfs && !mounted {
        uses |= request::IN_USE_BTRFS;
    }
    if name.as_ref().is_some_and(|name| disk::is_unlocked(name.as_str())) {
        uses |= request::IN_USE_UNLOCKED;
    }
    Some(uses)
}

/// The device IDs of the disks a Btrfs is missing, as `2` or `2, 3`.
struct MissingDisks<'a>(&'a radix_btrfs::BtrfsFs);

impl core::fmt::Display for MissingDisks<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter) -> core::fmt::Result {
        for (n, devid) in self.0.missing_disks().enumerate() {
            write!(f, "{}{devid}", if n > 0 { ", " } else { "" })?;
        }
        Ok(())
    }
}

/// Warns when the Btrfs `fs`, mounted from `name`, mounted with disks
/// missing, or with disks that missed changes: in a frame of its own, off
/// the mount's deep reads.
#[inline(never)]
fn warn_missing(name: &str, fs: &radix_btrfs::BtrfsFs) {
    let (disks, missing) = fs.disks();
    if missing > 0 {
        warn!(
            "Btrfs: {name}: {missing} of its {disks} disks missing; mounted from the copies on \
             the others. Replace the missing (device ID {}), or a disk more lost may lose data",
            MissingDisks(fs)
        );
    }
    let behind = fs.behind();
    if behind > 0 {
        warn!(
            "Btrfs: {name}: {behind} of its {disks} disks missed changes; read from the others \
             until a scrub catches them up"
        );
    }
}

/// Warns of each Btrfs mounted that a disk failed and was left out since
/// the log last said (ADR 0153), as the mount warns of a disk missing, and
/// of each that a change failed half made on, after which it takes no
/// other (ADR 0129). The writeback thread asks after each of its rounds,
/// so the log says within seconds of the failure, holding no lock.
pub fn warn_failed_disks() {
    let mut volumes = mem::vec();
    {
        let mut mounted = BTRFS.lock();
        for m in mounted.iter_mut().flatten() {
            let Some(fs) = m.fs.upgrade() else { continue };
            let missing = fs.disks().1;
            let more = missing > m.missing;
            m.missing = missing;
            // Dropped once the lock is let go: the last reference
            // unmounts.
            let _ = mem::push(&mut volumes, (m.first.clone(), fs, more));
        }
    }
    for (device, fs, more) in &volumes {
        let broken = fs.broken_off();
        if !more && broken.is_none() {
            continue;
        }
        let name = disk::name_of(device);
        let name = name.as_ref().map_or("?", |n| n.as_str());
        if *more {
            let (disks, missing) = fs.disks();
            warn!(
                "Btrfs: {name}: a disk failed and was left out; {missing} of its {disks} disks \
                 missing now, read from the copies on the others. Replace the missing (device \
                 ID {}), or a disk more lost may lose data",
                MissingDisks(fs)
            );
        }
        if let Some(radix_btrfs::cow::Broken { why, at }) = broken {
            warn!(
                "Btrfs: {name}: a change failed half made: {why} ({at}). Nothing is written to \
                 it until it is mounted again, so that its last commit stays whole"
            );
        }
    }
}

/// A mounted Btrfs filesystem's ID, and the filesystem, held weakly.
pub type BtrfsVolume = ([u8; 16], alloc::sync::Weak<radix_btrfs::BtrfsFs, mem::Alloc>);

/// The Btrfs filesystems mounted, by their IDs, for `/kernel/fs/btrfs`
/// (ADR 0484). Each is held weakly, so that letting one go never drops a
/// filesystem while the lock is held: whoever upgrades one does so after
/// it, as an unmount does.
pub fn btrfs_volumes() -> mem::KVec<BtrfsVolume> {
    let mut volumes = mem::vec();
    for m in BTRFS.lock().iter().flatten().filter(|m| m.fs.strong_count() > 0) {
        if mem::push(&mut volumes, (m.id, m.fs.clone())).is_err() {
            break;
        }
    }
    volumes
}

/// Mounts the Btrfs filesystem on `device` with the disks of it among the
/// others the kernel found, but those it swaps to, as with Linux's
/// `degraded` mount option. A device whose encrypted content is unlocked is
/// none of them, though it may still start as the filesystem did before it
/// was to be encrypted in place (ADR 0982): what is unlocked on it is.
#[inline(never)]
fn mount_btrfs_disks(
    device: &radix_block::DeviceRef,
    read_only: bool,
) -> radix_vfs::Result<radix_vfs::KArc<radix_btrfs::BtrfsFs>> {
    let mut pushed = Ok(());
    let mut unlocked = mem::vec();
    disk::for_each(|entry| {
        if pushed.is_ok() && entry.name.as_str().ends_with(disk::UNLOCKED) {
            pushed = mem::push(&mut unlocked, entry.name.clone());
        }
    });
    let locked = |name: &str| {
        unlocked.iter().any(|other| other.as_str().strip_suffix(disk::UNLOCKED) == Some(name))
    };
    let mut devices = mem::vec();
    mem::push(&mut devices, device.clone())?;
    disk::for_each(|entry| {
        let other = !radix_vfs::KArc::ptr_eq(&entry.device, device);
        if pushed.is_ok() && other && !locked(entry.name.as_str()) {
            pushed = mem::push(&mut devices, entry.device.clone());
        }
    });
    pushed?;
    devices.retain(|other| !radix_block::swap::is_on(&**other));
    radix_btrfs::BtrfsFs::mount_disks(&devices, !read_only, true)
}

/// The status a file error becomes (radix-errors(2)).
pub fn status(err: Error) -> Status {
    let file = match err {
        Error::NotFound => FileError::NotFound,
        Error::Exists => FileError::Exists,
        Error::NotDirectory => FileError::NotDirectory,
        Error::IsDirectory => FileError::IsDirectory,
        Error::NotEmpty => FileError::NotEmpty,
        Error::ReadOnly => FileError::ReadOnly,
        Error::NoSpace => FileError::NoSpace,
        Error::NameTooLong => FileError::NameTooLong,
        Error::BadName => FileError::BadName,
        Error::Outside => FileError::Outside,
        Error::CrossMount => FileError::CrossMount,
        Error::InUse => FileError::InUse,
        Error::Io => FileError::Io,
        Error::Corrupt => FileError::Corrupt,
        Error::TooBig => FileError::TooBig,
        Error::UnknownFilesystem => FileError::UnknownFilesystem,
        Error::NotBlockDevice => FileError::NotBlockDevice,
        Error::NoDevice => FileError::NoDevice,
        Error::Loop => FileError::TooManyLinks,
        Error::NotLink => FileError::NotLink,
        Error::TooManyNames => FileError::TooManyNames,
        Error::QuotaExceeded => FileError::QuotaExceeded,
        Error::Denied => FileError::Denied,
        Error::NoAttribute => FileError::NoAttribute,
        Error::TextBusy => FileError::TextBusy,
        Error::OutOfRange => return Kernel::OutOfRange.status(0),
        // The program that serves a filesystem answered a call EINTR, a
        // signal having asked it to stop: the call fails, and does not
        // run again, as on Linux (ADR 0226).
        Error::Interrupted => {
            return crate::user::posix::signal::interrupted(
                crate::user::posix::signal::Restart::Never,
            );
        }
        Error::NotConnected => return Kernel::NotConnected.status(0),
        Error::NotPermitted => return Kernel::NotPermitted.status(0),
        Error::TimedOut => return Kernel::TimedOut.status(0),
        // What a node does not do is an argument it does not take.
        Error::NotSupported => return Kernel::InvalidArgument.status(0),
        Error::NoMemory => return Kernel::NoMemory.status(0),
        Error::BadAddress => return Kernel::BadAddress.status(0),
        Error::InvalidArgument => return Kernel::InvalidArgument.status(0),
    };
    file.status(0)
}
