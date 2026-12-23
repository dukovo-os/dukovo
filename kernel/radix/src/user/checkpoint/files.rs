// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Open files' part of a checkpoint and a restore (ADR 0957):
//! radix-process(2)'s `describe` and `copy_out`, and radix-file(2)'s
//! `restore`.
//!
//! `describe` writes the record of the open file a process holds in a
//! slot, or of one in flight in a Unix socket's queues, and puts what its
//! queues hold in the caller's data file, by kind, through the hooks
//! beside each kind of file. Its token, and the tokens of what it shares
//! (a pipe, a terminal, a socket's queues, a memory file's pages), say
//! which records are of one object, so that the keeper makes each once.
//! Process numbers are the container's. A network socket's file record is
//! followed by its socket record (`fs::inet::checkpoint`, ADR 0958), and
//! in the data file the bytes its connections hold follow the file's own.
//!
//! The keeper makes each file again with the ordinary calls; `restore`
//! then gives it what no ordinary call sets: what its queues held and the
//! files in flight in them, a terminal's state and number, a timer's time
//! left, a counter's value, a watch file's numbers, its locks, and its
//! description's status flags, owner and offset. A network socket is made
//! whole from its socket record by radix-network-space(2)'s
//! `restore_socket`, and `restore` gives it its locks, status flags and
//! owner alone.

use alloc::vec::Vec;

use radix_abi::UserBuffer;
use radix_abi::checkpoint::{CheckpointRefusal, RecordKind};
use radix_abi::errors::{File as FileError, Kernel};
use radix_abi::file::{self, DescriptionFlags, OwnerKind};
use radix_abi::process::{self, IN_FLIGHT};
use radix_abi::startup::SLOT_FD_BASE;
use radix_cap::{CapError, Capability, ObjectKind, Rights, SlotRef};
use radix_checkpoint::file::{
    Counter, FileKind, FileRecord, Flight, LINE_QUEUES_MAX, LINES_MAX, Line, Lock, Memory, NO_ID,
    NodeState, Owner, Peer as PeerRecord, PipeEnd, ProcessTarget, QueueWatch, Status, Terminal,
    Timer, Watch, Way,
};
use radix_checkpoint::tags::file as tag;
use radix_checkpoint::{MAX, Writer};
use radix_hal::UserMode;
use radix_mm::{Flags, HEAP, Kmalloc};
use radix_vfs::{NodeRef, Slice, SliceMut, want};

use super::token::{self, Named};
use super::{buffer, check_settled, copied_in, invalid, refusal};
use crate::fs::socket::checkpoint::{self as socket_checkpoint, Describing, Flown};
use crate::fs::watch_file::WatchFile;
use crate::fs::{self, FileObject, FileRef, locks, pipe, socket, tty};
use crate::user::credentials::Credentials;
use crate::user::logins::Login;
use crate::user::methods::{Answer, answer};
use crate::user::names::Identity;
use crate::user::numbers::{self, NumbersRef};
use crate::user::objects::{self, Object};
use crate::user::process::ProcessRef;
use crate::user::queue::QueueRef;
use crate::user::users::{UserMap, UserMapRef};
use crate::user::{Result, UserRef, cap_error, error};

/// The most bytes of a data file `restore` reads for one record.
const DATA_MAX: u64 = 64 << 20;

/// How the path of a memory file with no folder starts and ends
/// (`fs::shm::memory_file`).
const MEMFD: &[u8] = b"/memfd:";
const DELETED: &[u8] = b" (deleted)";

/// The files in flight a restore puts back in a socket's queues: by
/// queue and place, as the record's FLIGHT entries list them.
type Passed = Vec<(u64, u64, pipe::Files), Kmalloc>;

/// An empty vector with room for `count`.
fn room<T>(count: usize) -> Result<Vec<T, Kmalloc>> {
    let mut made = Vec::new_in(HEAP.with(Flags::MAY_SLEEP));
    made.try_reserve_exact(count).map_err(|_| error(Kernel::NoMemory))?;
    Ok(made)
}

/// Adds `bytes` to `data`.
fn append(data: &mut Vec<u8, Kmalloc>, bytes: &[u8]) -> Result<()> {
    data.try_reserve(bytes.len()).map_err(|_| error(Kernel::NoMemory))?;
    for &byte in bytes {
        // Room was reserved above.
        let _ = data.push_within_capacity(byte);
    }
    Ok(())
}

/// The token of the open file description `file`.
fn description_token(file: &FileObject) -> u64 {
    token::of_address(Named::Description, file.address())
}

/// The number machine number `machine` has in `space`: 0 for none, or a
/// process outside it.
fn local_number(space: &NumbersRef, machine: u64) -> u32 {
    if machine == 0 { 0 } else { space.local(machine).unwrap_or(0) }
}

/// The machine number of number `local` of `space`: 0 for 0, or one that
/// no process has there.
fn machine_number(space: &NumbersRef, local: u32) -> u64 {
    if local == 0 { 0 } else { space.machine(u64::from(local)).unwrap_or(0) }
}

/// What a slot number given to `describe` or `copy_out` names.
enum Held {
    /// An open file or directory, with the rights it is held with, and
    /// whether it is in flight rather than in a slot.
    File(FileRef, Rights, bool),
    /// An event queue, with its capability's rights.
    Queue(QueueRef, Rights),
    /// A capability no file record carries.
    Native,
}

/// The file in flight that `number`, with IN_FLIGHT set, names among
/// `target`'s: bits 0 to 15 the slot of the Unix socket whose queues
/// carry it, bits 16 to 30 its place among the files in flight there.
fn in_flight(target: &ProcessRef, number: u32) -> Result<Flown> {
    let socket_slot = number & 0xffff;
    let index = ((number & !IN_FLIGHT) >> 16) as usize;
    let is_file = |kind| matches!(kind, ObjectKind::File | ObjectKind::Directory);
    let mut place = None;
    let found = objects::find(target.cspace(), socket_slot, is_file, &mut place)?;
    let Some(Object::File(file)) = found.object.take() else {
        return Err(error(Kernel::WrongKind));
    };
    let socket = file.socket().ok_or(error(Kernel::WrongKind))?;
    let flights = socket_checkpoint::flights(socket)?;
    flights.into_iter().nth(index).ok_or(Kernel::InvalidArgument.status(0))
}

/// What `target`'s slot `number` holds, or the file in flight it names.
fn held_at(target: &ProcessRef, number: u32) -> Result<Held> {
    if number & IN_FLIGHT != 0 {
        let flown = in_flight(target, number)?;
        return Ok(Held::File(flown.file, flown.rights, true));
    }
    if number < SLOT_FD_BASE {
        // empty_slot for an empty one, as above it.
        objects::capability(target.cspace(), number)?;
        return Ok(Held::Native);
    }
    let wanted =
        |kind| matches!(kind, ObjectKind::File | ObjectKind::Directory | ObjectKind::EventQueue);
    let mut place = None;
    let found = objects::find(target.cspace(), number, wanted, &mut place)?;
    let rights = found.cap.rights();
    Ok(match found.object.take() {
        Some(Object::File(file) | Object::Directory(file)) => Held::File(file, rights, false),
        Some(Object::EventQueue(queue)) => Held::Queue(queue, rights),
        _ => Held::Native,
    })
}

/// Whether `file` is a memory file made with no folder (`memfd_create`).
fn is_memory_file(file: &FileObject) -> bool {
    fs::shm::pages_of(&file.at.node).is_some()
        && file.opened.path().is_some_and(|(path, _)| path.starts_with(MEMFD))
}

/// What `file` is, as its record names it: none for a kind no record
/// carries (a device of the kernel's own, a FUSE connection, a tunnel, a
/// capture).
fn kind_of(file: &FileObject) -> Option<FileKind> {
    if let Some(end) = file.pipe_end() {
        return Some(if end.pipe().is_named() { FileKind::Fifo } else { FileKind::Pipe });
    }
    let kind = if file.socket().is_some() {
        FileKind::UnixSocket
    } else if file.inet().is_some() {
        FileKind::Inet
    } else if file.tty_handle().is_some() {
        FileKind::Terminal
    } else if file.counter().is_some() {
        FileKind::Counter
    } else if file.timer_file().is_some() {
        FileKind::TimerFile
    } else if file.signal_file().is_some() {
        FileKind::SignalFile
    } else if file.process_file().is_some() {
        FileKind::ProcessFile
    } else if file.watch_file().is_some() {
        FileKind::WatchFile
    } else if file.is_special() {
        return None;
    } else if file.at.node.kind() == radix_vfs::Kind::Directory {
        FileKind::Directory
    } else if is_memory_file(file) {
        FileKind::MemoryFile
    } else {
        FileKind::File
    };
    Some(kind)
}

/// `file`'s status flags, as radix-file(2)'s DescriptionFlags.
fn status_flags(file: &FileObject) -> u32 {
    let description = file.description();
    let mut flags = DescriptionFlags::NONE;
    if description.append {
        flags = flags.union(DescriptionFlags::APPEND);
    }
    if description.non_blocking {
        flags = flags.union(DescriptionFlags::NON_BLOCKING);
    }
    flags.0
}

/// Answers `describe`: the record's size and its data's, or a refusal.
fn described(label: u32, (size, data_size): (u64, u64), why: CheckpointRefusal) -> Result<Answer> {
    let results = process::DescribeResults { size, data_size, refused: why };
    answer(label, process::DescribeResults::WORDS, results.encode())
}

/// DESCRIBE: writes the record of the open file in `target`'s slot, or
/// in flight, that `slot` names.
pub fn describe(
    user: &UserRef,
    target: &ProcessRef,
    label: u32,
    args: &[u64; 8],
) -> Result<Answer> {
    let a = process::DescribeArgs::decode(args)?;
    let space = target.numbers().ok_or(error(Kernel::InvalidArgument))?;
    let why = refusal(target, &space);
    if why != CheckpointRefusal::None {
        return described(label, (0, 0), why);
    }
    check_settled(target)?;
    let held = held_at(target, a.slot)?;
    let mut buf = buffer(MAX)?;
    let mut data = room(0)?;
    let local = |machine: u64| local_number(&space, machine);
    let member = target.credentials();
    let mut writer = Writer::new(&mut buf, RecordKind::File);
    let why = match &held {
        Held::Native => CheckpointRefusal::NativeObject,
        Held::Queue(queue, rights) => describe_queue(queue, *rights, &mut writer)?,
        Held::File(file, rights, flying) => {
            let process = (!flying).then_some(target);
            let numbers = (&local as &dyn Fn(u64) -> u32, &*member);
            describe_file(file, *rights, process, numbers, &mut writer, &mut data)?
        }
    };
    if why != CheckpointRefusal::None {
        return described(label, (0, 0), why);
    }
    let mut len = writer.finish().map_err(|_| error(Kernel::NoRoom))?;
    // A network socket's own record follows its file record in the same
    // buffer, the two together at most RECORD_MAX bytes, so that the
    // keeper reads both with one buffer of that size.
    if let Held::File(file, ..) = &held
        && let Some(socket) = file.inet()
    {
        match socket.describe(&mut buf[len..], &mut data)? {
            Ok(socket_len) => len += socket_len,
            Err(why) => return described(label, (0, 0), why),
        }
    }
    let (size, data_size) = (len as u64, data.len() as u64);
    // The keeper asks again with room for a record that does not fit, and
    // the data goes then.
    if size <= a.record.len {
        if !data.is_empty() {
            write_data(user, a.data, a.offset, &data)?;
        }
        if !radix_ipc::range::user_bytes(a.record.address, size)
            || !crate::Arch::copy_to_user(a.record.address, &buf[..len])
        {
            return Err(error(Kernel::BadAddress));
        }
    }
    described(label, (size, data_size), CheckpointRefusal::None)
}

/// The node of the data file `file` is: a plain file of a filesystem.
fn data_node(file: &FileObject) -> Result<&NodeRef> {
    if file.is_special() || file.at.node.stat().kind != radix_vfs::Kind::File {
        return Err(error(Kernel::WrongKind));
    }
    Ok(&file.at.node)
}

/// Writes `data` to the plain file in the caller's slot `slot` from
/// `offset`.
#[inline(never)]
fn write_data(user: &UserRef, slot: u32, offset: u64, data: &[u8]) -> Result<()> {
    let (_, file) = objects::file(user.cspace, slot, Rights::WRITE)?;
    let node = data_node(&file)?;
    file.at.writable().map_err(fs::status)?;
    crate::user::files::changes_contents(&file)?;
    let mut done = 0;
    while done < data.len() {
        let at = offset.checked_add(done as u64).ok_or(Kernel::InvalidArgument.status(3))?;
        let wrote = node.write(at, &Slice(&data[done..])).map_err(fs::status)?;
        if wrote == 0 {
            return Err(FileError::NoSpace.status(2));
        }
        done += wrote;
        // With no lock held: the writeback thread may need the file's.
        fs::writeback::throttle();
    }
    Ok(())
}

/// Reads `size` bytes from the plain file in the caller's slot `slot`
/// from `offset`.
#[inline(never)]
fn read_data(user: &UserRef, slot: u32, offset: u64, size: u64) -> Result<Vec<u8, Kmalloc>> {
    if size == 0 {
        return room(0);
    }
    if size > DATA_MAX {
        return Err(Kernel::InvalidArgument.status(1));
    }
    let (_, file) = objects::file(user.cspace, slot, Rights::READ)?;
    let node = data_node(&file)?;
    // At most DATA_MAX.
    let mut data = buffer(size as usize)?;
    let mut done = 0;
    while done < data.len() {
        let at = offset.checked_add(done as u64).ok_or(Kernel::InvalidArgument.status(2))?;
        let read = node.read(at, &mut SliceMut(&mut data[done..])).map_err(fs::status)?;
        // The file ends before the record's queues do.
        if read == 0 {
            return Err(Kernel::InvalidArgument.status(1));
        }
        done += read;
    }
    Ok(data)
}

/// Writes the record of `file`, held with `rights`, by `process` (none for
/// a file in flight), and puts what its queues hold in `data`; the
/// refusal of a file no record carries. `numbers` gives the number a
/// machine number has in the container's number space, and the
/// credentials of a process of the container, whose user map numbers the
/// ids of a socket's peers.
#[inline(never)]
fn describe_file(
    file: &FileObject,
    rights: Rights,
    process: Option<&ProcessRef>,
    (local, member): (&dyn Fn(u64) -> u32, &Credentials),
    writer: &mut Writer<'_>,
    data: &mut Vec<u8, Kmalloc>,
) -> Result<CheckpointRefusal> {
    let Some(kind) = kind_of(file) else { return Ok(CheckpointRefusal::FileKind) };
    writer.u64(tag::TOKEN, description_token(file));
    writer.u64(tag::KIND, kind.raw());
    Status { flags: status_flags(file), rights: u64::from(rights.bits()) }.write(writer);
    writer.u64(tag::OFFSET, *file.offset.lock());
    let path = file.opened.path().filter(|&(path, cut)| !cut && path.first() == Some(&b'/'));
    match path {
        // A memory file's path is its name, which it is made with again.
        Some((path, _)) if kind == FileKind::MemoryFile => {
            let name = &path[MEMFD.len()..];
            writer.bytes(tag::NAME, name.strip_suffix(DELETED).unwrap_or(name));
        }
        Some((path, _)) => writer.bytes(tag::PATH, path),
        None => {}
    }
    if matches!(kind, FileKind::File | FileKind::Directory | FileKind::Fifo | FileKind::MemoryFile)
    {
        let stat = file.at.node.stat();
        let node = NodeState {
            kind: u32::from(crate::user::files::file_kind(stat.kind).raw()),
            size: stat.size,
            links: u64::from(stat.links),
            number: stat.id,
        };
        node.write(writer);
    }
    if let Some(pages) = fs::shm::pages_of(&file.at.node) {
        let size = file.at.node.stat().size;
        Memory { pages: token::pages(&pages), seals: pages.seals().bits(), size }.write(writer);
    }
    let owner = file.owner();
    if owner.id != 0 {
        Owner { kind: owner.kind.raw(), number: local(owner.id) }.write(writer);
    }
    let why = match kind {
        FileKind::Pipe | FileKind::Fifo => describe_pipe(file, writer, data)?,
        FileKind::UnixSocket => describe_socket(file, (local, member), writer, data)?,
        FileKind::Terminal => describe_terminal(file, local, writer, data)?,
        FileKind::Counter
        | FileKind::TimerFile
        | FileKind::SignalFile
        | FileKind::ProcessFile
        | FileKind::WatchFile => describe_kernel_file(file, local, writer)?,
        // A network socket's state is a record of its own, which `describe`
        // writes after this one.
        FileKind::Inet => CheckpointRefusal::None,
        FileKind::File | FileKind::Directory | FileKind::MemoryFile | FileKind::EventQueue => {
            CheckpointRefusal::None
        }
    };
    if why != CheckpointRefusal::None {
        return Ok(why);
    }
    describe_locks(file, process, local, writer)?;
    Ok(CheckpointRefusal::None)
}

/// The way of the pipe's end `end` is.
fn way_of(end: &pipe::End) -> Way {
    match (end.write, end.reads_too()) {
        (false, _) => Way::Reads,
        (true, false) => Way::Writes,
        (true, true) => Way::Both,
    }
}

/// A pipe's end: the pipe by token, and, for an end that reads, the
/// bytes it holds. A pipe that keeps records' bounds and holds some is a
/// kind no record carries.
fn describe_pipe(
    file: &FileObject,
    writer: &mut Writer<'_>,
    data: &mut Vec<u8, Kmalloc>,
) -> Result<CheckpointRefusal> {
    let Some(end) = file.pipe_end() else { return Ok(CheckpointRefusal::FileKind) };
    let pipe = end.pipe();
    let way = way_of(end);
    let mut bytes = 0;
    if way != Way::Writes {
        let records = if pipe.keeps_records() { pipe::RECORDS_MAX } else { 0 };
        let (mut lengths, mut riding) = (room(records)?, room(pipe.riding())?);
        data.try_reserve(pipe.size()).map_err(|_| error(Kernel::NoMemory))?;
        let before = data.len();
        pipe.snapshot(data, &mut lengths, &mut riding)?;
        if !lengths.is_empty() || !riding.is_empty() {
            return Ok(CheckpointRefusal::FileKind);
        }
        bytes = (data.len() - before) as u64;
    }
    let token = token::token(Named::Pipe, pipe.id());
    PipeEnd { token, way, size: pipe.size() as u64, bytes }.write(writer);
    Ok(CheckpointRefusal::None)
}

/// A Unix socket ([`socket_checkpoint::describe`]), and the files in
/// flight in its queues by token, grouped by the queue and place they
/// ride on; `numbers` as [`describe_file`] has them.
fn describe_socket(
    file: &FileObject,
    (local, member): (&dyn Fn(u64) -> u32, &Credentials),
    writer: &mut Writer<'_>,
    data: &mut Vec<u8, Kmalloc>,
) -> Result<CheckpointRefusal> {
    let Some(socket) = file.socket() else { return Ok(CheckpointRefusal::FileKind) };
    let mut flights = room(0)?;
    let why = {
        let mut into = Describing { writer, data, flights: &mut flights, local, member };
        socket_checkpoint::describe(socket, &mut into)?
    };
    if why != CheckpointRefusal::None {
        return Ok(why);
    }
    let mut at = 0;
    while at < flights.len() {
        let place = (flights[at].queue, flights[at].place);
        let count = flights[at..].iter().take_while(|f| (f.queue, f.place) == place).count();
        let files = flights[at..at + count]
            .iter()
            .map(|flown| (description_token(&flown.file), u64::from(flown.rights.bits())));
        Flight::write(writer, place, count, files);
        at += count;
    }
    Ok(CheckpointRefusal::None)
}

const _: () = assert!(
    tty::QUEUES.0 == LINE_QUEUES_MAX.0 && tty::QUEUES.1 == LINE_QUEUES_MAX.1,
    "a record's queues are a terminal's"
);

/// A side of a terminal: the terminal by token, its number, settings,
/// session and queues. Both sides carry it all, so that either brings it
/// back: a container may hold only the side of a terminal its keeper
/// made.
fn describe_terminal(
    file: &FileObject,
    local: &dyn Fn(u64) -> u32,
    writer: &mut Writer<'_>,
    data: &mut Vec<u8, Kmalloc>,
) -> Result<CheckpointRefusal> {
    let Some(handle) = file.tty_handle() else { return Ok(CheckpointRefusal::FileKind) };
    let (inputs, outputs) = tty::QUEUES;
    let (mut input, mut output) = (room(inputs)?, room(outputs)?);
    let saved = handle.tty().save(&mut input, &mut output)?;
    let terminal = Terminal {
        token: token::token(Named::Terminal, saved.id),
        master: handle.master,
        number: saved.number,
        locked: saved.locked,
        session: local(saved.session),
        foreground: local(saved.foreground),
        window: saved.window,
    };
    terminal.write(writer);
    writer.bytes(tag::TERMIOS, &saved.termios);
    let kept = &saved.line;
    let count = kept.line_count.min(LINES_MAX);
    let mut line = Line {
        input: input.len() as u64,
        output: output.len() as u64,
        complete: kept.complete as u64,
        literal: kept.literal,
        column: kept.column as u64,
        edit_column: kept.edit_column as u64,
        output_stopped: kept.output_stopped,
        line_count: count,
        ..Line::EMPTY
    };
    line.lines[..count].copy_from_slice(&kept.lines[..count]);
    line.write(writer);
    append(data, &input)?;
    append(data, &output)?;
    Ok(CheckpointRefusal::None)
}

/// An event counter, a timer file, a signal file, a process file or a
/// watch file: what each keeps beside its description.
fn describe_kernel_file(
    file: &FileObject,
    local: &dyn Fn(u64) -> u32,
    writer: &mut Writer<'_>,
) -> Result<CheckpointRefusal> {
    if let Some(counter) = file.counter() {
        let (value, semaphore) = counter.saved();
        Counter { value, semaphore }.write(writer);
    } else if let Some(timer) = file.timer_file() {
        let saved = timer.saved();
        let timer = Timer {
            clock: saved.clock,
            set: saved.left_ns != 0,
            left_ns: saved.left_ns,
            interval_ns: saved.interval_ns,
            ticks: saved.ticks,
            cancel_on_set: saved.cancel_on_set,
            canceled: saved.canceled,
        };
        timer.write(writer);
    } else if let Some(signals) = file.signal_file() {
        writer.u64(tag::SIGNALS, signals.mask());
    } else if let Some(process) = file.process_file() {
        let (number, ended) = process.of();
        ProcessTarget { number: local(number), ended }.write(writer);
    } else if let Some(watches) = file.watch_file() {
        return describe_watches(watches, writer);
    }
    Ok(CheckpointRefusal::None)
}

/// A watch file's watches, by path in the view: one whose path is not
/// known whole cannot be added again, and is a kind no record carries.
/// The events queued are not kept, as with CRIU.
fn describe_watches(file: &WatchFile, writer: &mut Writer<'_>) -> Result<CheckpointRefusal> {
    let mut watches = room(file.count())?;
    let next = fs::watch_file::saved(file, &mut watches)?;
    for (number, mask, opened) in &watches {
        let Some((path, false)) = opened.path() else { return Ok(CheckpointRefusal::FileKind) };
        if path.first() != Some(&b'/') {
            return Ok(CheckpointRefusal::FileKind);
        }
        Watch { number: *number, mask: *mask, path }.write(writer);
    }
    writer.u64(tag::WATCH_NEXT, u64::from(next));
    Ok(CheckpointRefusal::None)
}

/// The locks on `file`'s node that its description holds, and those of
/// `process`, which holds it, if any: a process's locks go with any of
/// its descriptions of the file, as closing any of them lets go of them.
fn describe_locks(
    file: &FileObject,
    process: Option<&ProcessRef>,
    local: &dyn Fn(u64) -> u32,
    writer: &mut Writer<'_>,
) -> Result<()> {
    let node = &file.at.node;
    let count = locks::count_on(node);
    if count == 0 {
        return Ok(());
    }
    let mut held = room(count)?;
    let mine = locks::Owner::Description(file.address());
    let theirs = process.map(|process| locks::Owner::Process(process.number()));
    let owns = |owner: locks::Owner| owner == mine || Some(owner) == theirs;
    // The domain is settled: nothing took a lock since they were counted.
    if !locks::held_on(node, &owns, &mut held) {
        return Err(error(Kernel::Busy));
    }
    for lock in &held {
        let process = match lock.owner {
            locks::Owner::Process(number) => local(number),
            locks::Owner::Description(_) => 0,
        };
        let record = Lock {
            process,
            whole: lock.space == locks::Space::Whole,
            exclusive: lock.kind == locks::Kind::Exclusive,
            start: lock.start,
            end: lock.end,
        };
        record.write(writer);
    }
    Ok(())
}

/// An event queue: its watches, each with its target's token. A watch of
/// a notification is a native object no record carries. The keeper adds
/// them again with ordinary calls, last, once every target is there.
fn describe_queue(
    queue: &QueueRef,
    rights: Rights,
    writer: &mut Writer<'_>,
) -> Result<CheckpointRefusal> {
    let mut watches = room(queue.count())?;
    match queue.saved(&mut watches) {
        Err(status) if status == error(Kernel::NotSupported) => {
            return Ok(CheckpointRefusal::NativeObject);
        }
        other => other?,
    }
    let address = alloc::sync::Arc::as_ptr(queue).addr();
    writer.u64(tag::TOKEN, token::of_address(Named::Description, address));
    writer.u64(tag::KIND, FileKind::EventQueue.raw());
    Status { flags: 0, rights: u64::from(rights.bits()) }.write(writer);
    for watch in &watches {
        let state = watch.state;
        let record = QueueWatch {
            ident: watch.ident,
            filter: watch.filter.raw(),
            target: watch.target.as_deref().map_or(0, description_token),
            options: state.options,
            asked: state.asked,
            enabled: state.enabled,
            udata: state.udata,
            triggered: state.triggered,
            fflags: state.fflags,
            value: state.value,
            exclusive: watch.exclusive,
        };
        record.write(writer);
    }
    Ok(CheckpointRefusal::None)
}

/// COPY_OUT: puts in the caller's slot `to` an open file description of
/// its own of the memory file or file of a filesystem in `target`'s slot,
/// or in flight, that `from` names, with the read right and never the
/// write, control or bypass right.
///
/// A keeper copies such a file's content into its image, and a container's
/// process may hold it without the read right (a log opened write-only,
/// then deleted), so the rights the process holds it with are not the ones
/// the keeper needs. It gets the read right beyond them only for a
/// description that acts for the keeper ([`acts_for`]): one a container
/// of the keeper's opened or made. Any other, such as a file a process
/// outside sent in, the process must hold with the read right already
/// (missing_rights otherwise). A description of its own also leaves the
/// process's offset where it is. The keeper reads only what its own name
/// may read, as the real gate sees it, as Linux checks the opener of
/// `/proc/PID/fd/N`: a container's files are its maker's there, as each
/// id of the container's user map stands for its maker.
pub fn copy_out(
    user: &UserRef,
    target: &ProcessRef,
    label: u32,
    args: &[u64; 8],
) -> Result<Answer> {
    let a = process::CopyOutArgs::decode(args)?;
    if !target.account().domain().frozen().1 {
        return Err(error(Kernel::InvalidArgument));
    }
    let Held::File(file, rights, _) = held_at(target, a.from)? else {
        return Err(error(Kernel::WrongKind));
    };
    if !matches!(kind_of(&file), Some(FileKind::File | FileKind::MemoryFile)) {
        return Err(error(Kernel::WrongKind));
    }
    let me = user.process.identity();
    if !rights.contains(Rights::READ) && !acts_for(&file, &me) {
        return Err(cap_error(CapError::MissingRights(Rights::READ)));
    }
    let who = me.who(false).ok_or_else(|| fs::status(radix_vfs::Error::Denied))?;
    who.check(&*file.at.node, want::READ).map_err(fs::status)?;
    let own = FileObject::new(file.at.clone(), me).ok_or(error(Kernel::NoMemory))?;
    let to = SlotRef::new(user.cspace, a.to);
    let rights = Rights::READ.union(Rights::COPY).union(Rights::TRANSFER);
    crate::user::files::install_file(user, to, ObjectKind::File, rights, own, false)?;
    answer(label, 0, [0; 8])
}

/// Whether `file` acts for `keeper`'s user: its name is that user's, as
/// the name of every description a process of the keeper's container
/// opens or makes is, or it was opened through a user map whose space
/// the keeper made, each id of which stands for the keeper
/// ([`UserMap::space_maker`]).
fn acts_for(file: &FileObject, keeper: &Identity) -> bool {
    file.name.user == keeper.user
        || file.name.map.as_ref().is_some_and(|map| map.space_maker().0 == keeper.user)
}

/// RESTORE: gives `file`, which the caller made with the ordinary calls
/// and holds in the slot its capability `cap` is in, what its record says
/// beyond them.
pub fn restore(
    user: &UserRef,
    cap: &Capability,
    file: &FileRef,
    label: u32,
    args: &[u64; 8],
) -> Result<Answer> {
    let a = file::RestoreArgs::decode(args)?;
    let bytes = copied_in(a.record.address, a.record.len, MAX as u64)?;
    let space = numbers::space_at(user, a.numbers, Rights::CONTROL)?;
    check_restorable(cap, file)?;
    restore_record(user, cap.rights(), file, &bytes, &space, &a)?;
    answer(label, 0, [0; 8])
}

/// Checks that `file`, which capability `cap` designates, may take a
/// checkpoint's state: the caller holds it with the right to read or to
/// write it (missing_rights otherwise), that capability is the only one
/// to the description, the description has never been sent through a
/// socket, and nothing has read, written, moved or asked a request of it
/// (busy otherwise). A restore sets what no ordinary call sets, so it
/// changes only what nobody but the caller has had a share of: what it
/// gives the file is seen by the programs the caller gives the file to,
/// as what they would have seen of the checkpoint's.
///
/// A description sent through a socket is held by each receiver through
/// an object of the store's own, whose capabilities the count of the
/// caller's object does not see, and one still in flight is held by no
/// capability at all: either would read what the restore gave it.
fn check_restorable(cap: &Capability, file: &FileObject) -> Result<()> {
    let either = Rights::READ.union(Rights::WRITE);
    if cap.rights().intersection(either).is_empty() {
        return Err(cap_error(CapError::MissingRights(either)));
    }
    let id = cap.id().ok_or(error(Kernel::Gone))?;
    let store = crate::caps::store().map_err(cap_error)?;
    // Counted first, under the object's lock: a holder that sent the
    // description marked it before it let go of its capability, so a
    // count without that capability is read after the mark.
    let holders = store.object(id).map_or(0, |object| object.caps);
    if holders != 1 || file.sent() || file.touched() {
        return Err(error(Kernel::Busy));
    }
    Ok(())
}

/// The peer a restored socket names, from its record: a process of the
/// container's number space, acting for the user and group `own` of the
/// caller, which every process of a container it made acts for (each id
/// of a user map stands for the map's maker, radix-user-map(2)), with the
/// ids a Linux program reads for it ([`ids_in`]) through `map`, the
/// container's user map. Any other user or group is not_permitted: a
/// restore must not make a socket say that another user is at its other
/// end, which a program trusts to tell who it talks to (SO_PEERCRED).
fn peer_in(
    space: &NumbersRef,
    own: (u32, u32),
    map: Option<&UserMap>,
    peer: PeerRecord,
) -> core::result::Result<socket::Peer, radix_abi::Status> {
    if (peer.user, peer.group) != own {
        return Err(Kernel::NotPermitted.status(tag::PEER));
    }
    Ok(socket::Peer {
        process: machine_number(space, peer.number),
        user: peer.user,
        group: peer.group,
        login: Login::NONE,
        ids: ids_in(map, own, peer)?,
    })
}

/// The ids a restored peer keeps ([`socket::Ids`]) from the ids its record
/// gives as `map`, the container's user map, numbers them: each the outside
/// id `map` gives it, and the record's NO_ID as none. An id the map does
/// not hold is invalid_argument, as a process's credentials that do not
/// fit it are. In a container in no map, or one whose map's outside ids
/// are the machine's, an id is a machine id, and any but `own` or none is
/// not_permitted: a Linux program outside the container would read it as
/// that user, root among them.
fn ids_in(
    map: Option<&UserMap>,
    own: (u32, u32),
    peer: PeerRecord,
) -> core::result::Result<socket::Ids, radix_abi::Status> {
    let machine = map.is_none_or(|map| map.id_space() == 0);
    let outside = |id: u32, own: u32, group: bool| {
        let outside = match map {
            _ if id == NO_ID => return Ok(NO_ID),
            None => Some(id),
            Some(map) if group => map.map.outside_group(id),
            Some(map) => map.map.outside_user(id),
        }
        .ok_or(Kernel::InvalidArgument.status(tag::PEER))?;
        if machine && outside != own {
            return Err(Kernel::NotPermitted.status(tag::PEER));
        }
        Ok(outside)
    };
    let pair = |(user, group): (u32, u32)| -> core::result::Result<_, radix_abi::Status> {
        Ok((outside(user, own.0, false)?, outside(group, own.1, true)?))
    };
    Ok(socket::Ids {
        space: map.map_or(0, UserMap::id_space),
        real: pair(peer.real)?,
        effective: pair(peer.effective)?,
    })
}

/// The user map of the container whose number space is `space`: its
/// process 1's, which every process a checkpoint takes is in
/// (`refusal`), and which a restore makes before any file; none for a
/// container in no map.
fn container_map(space: &NumbersRef) -> Option<UserMapRef> {
    let first = objects::process_by_number(space.first())?;
    first.credentials().inside.as_ref().map(|inside| inside.map.clone())
}

/// [`restore`] from the record's `bytes`, with `space` the container's
/// number space, on `file` held with `rights`. Out of line, as a record
/// read whole is large.
#[inline(never)]
fn restore_record(
    user: &UserRef,
    rights: Rights,
    file: &FileObject,
    bytes: &[u8],
    space: &NumbersRef,
    a: &file::RestoreArgs,
) -> Result<()> {
    let record = FileRecord::read(bytes).map_err(invalid)?;
    if kind_of(file) != Some(record.kind) {
        return Err(error(Kernel::WrongKind));
    }
    let (data, mut passed) = queued(user, &record, a)?;
    let machine = |local: u32| machine_number(space, local);
    let identity = user.process.identity();
    let own = (identity.user, identity.group);
    let map = container_map(space);
    let peer = |record: PeerRecord| peer_in(space, own, map.as_deref(), record);
    let restored = restore_kind(rights, file, &record, &data, &mut passed, &machine, &peer)
        .and_then(|()| restore_locks(rights, file, &record, &machine))
        .and_then(|()| restore_description(file, &record, &machine));
    // A Unix socket among the files in flight that a failure left here
    // goes now (`pipe::Passed`).
    drop(passed);
    fs::drop_deferred();
    restored
}

/// What `record`'s queues held, read from the data file the caller
/// passes, and the files in flight in them.
#[inline(never)]
fn queued(
    user: &UserRef,
    record: &FileRecord<'_>,
    a: &file::RestoreArgs,
) -> Result<(Vec<u8, Kmalloc>, Passed)> {
    let data = read_data(user, a.data, a.offset, record.data_size())?;
    let passed = passed_files(user, record, a.passed).inspect_err(|_| fs::drop_deferred())?;
    Ok((data, passed))
}

/// The files in flight the caller passes, its slots' numbers in `passed`
/// (u32 each, in the order of the record's FLIGHT entries), each with the
/// rights it was sent with, as far as its slot has them.
#[inline(never)]
fn passed_files(user: &UserRef, record: &FileRecord<'_>, passed: UserBuffer) -> Result<Passed> {
    let total: usize = record.flights().map(|flight| flight.count()).sum();
    if passed.len != total as u64 * 4 {
        return Err(Kernel::InvalidArgument.status(3));
    }
    // A file in flight takes 16 bytes of a record.
    let slots = copied_in(passed.address, passed.len, (MAX / 4) as u64)?;
    let mut numbers = slots.as_chunks::<4>().0.iter().map(|bytes| u32::from_le_bytes(*bytes));
    let mut riding = room(record.flights().count())?;
    for flight in record.flights() {
        let mut slots = room(flight.count())?;
        for number in numbers.by_ref().take(flight.count()) {
            // Room was made for them.
            let _ = slots.push_within_capacity(number);
        }
        let mut files = crate::user::files::files_of_slots(user, &slots)?
            .ok_or(Kernel::InvalidArgument.status(3))?;
        for (one, (_, rights)) in files.iter_mut().zip(flight.files()) {
            one.rights = one.rights.intersection(Rights::from_bits_truncate(rights as u16));
        }
        // Room was made for each FLIGHT entry.
        let _ = riding.push_within_capacity((flight.queue, flight.place, files));
    }
    Ok(riding)
}

/// Gives `file` the state of its kind its record keeps, with `data` its
/// queues' bytes and `passed` the files in flight in them; `machine` gives
/// the machine number of a process of the container.
#[inline(never)]
fn restore_kind(
    rights: Rights,
    file: &FileObject,
    record: &FileRecord<'_>,
    data: &[u8],
    passed: &mut Passed,
    machine: &dyn Fn(u32) -> u64,
    peer: &socket_checkpoint::PeerOf<'_>,
) -> Result<()> {
    let wrong = error(Kernel::WrongKind);
    match record.kind {
        FileKind::Pipe | FileKind::Fifo => restore_pipe(rights, file, record, data)?,
        FileKind::UnixSocket => {
            let socket = file.socket().ok_or(wrong)?;
            socket_checkpoint::restore(socket, record, data, passed, peer)?;
        }
        FileKind::Terminal => restore_terminal(rights, file, record, data, machine)?,
        FileKind::Counter => {
            let counter = file.counter().ok_or(wrong)?;
            let state = record.counter.ok_or(Kernel::InvalidArgument.status(tag::COUNTER))?;
            if counter.saved().1 != state.semaphore {
                return Err(wrong);
            }
            counter.restore(state.value);
        }
        FileKind::TimerFile => {
            let state = record.timer.ok_or(Kernel::InvalidArgument.status(tag::TIMER))?;
            let saved = fs::timer_file::Saved {
                clock: state.clock,
                left_ns: state.left_ns,
                interval_ns: state.interval_ns,
                ticks: state.ticks,
                cancel_on_set: state.cancel_on_set,
                canceled: state.canceled,
            };
            fs::timer_file::restore(&file.at.node, &saved)?;
        }
        FileKind::WatchFile => {
            let watches = file.watch_file().ok_or(wrong)?;
            let mut numbers = room(record.watches().count())?;
            for watch in record.watches() {
                // Room was made for each.
                let _ = numbers.push_within_capacity(watch.number);
            }
            let next = record.watch_next.unwrap_or_else(|| numbers.last().map_or(1, |&n| n + 1));
            fs::watch_file::renumber(watches, &numbers, next)?;
        }
        // radix-network-space(2)'s `restore_socket` made a network socket
        // whole from its socket record, connection and queues included.
        FileKind::Inet => {}
        FileKind::File
        | FileKind::Directory
        | FileKind::MemoryFile
        | FileKind::SignalFile
        | FileKind::ProcessFile
        | FileKind::EventQueue => {}
    }
    // Files in flight on no queue the record has.
    if !passed.is_empty() {
        return Err(Kernel::InvalidArgument.status(3));
    }
    Ok(())
}

/// A pipe's end, held with `rights`: the pipe's size, and, from an end
/// that reads, its bytes. Two descriptions of one pipe's reading end both
/// carry them: the second finds them there, and changes nothing. A pipe
/// is changed only while nothing has been read from it or written to it
/// (busy otherwise), and a named pipe takes bytes only from a caller who
/// may open it to write, as the restore writes them.
fn restore_pipe(
    rights: Rights,
    file: &FileObject,
    record: &FileRecord<'_>,
    data: &[u8],
) -> Result<()> {
    let end = file.pipe_end().ok_or(error(Kernel::WrongKind))?;
    let state = record.pipe.ok_or(Kernel::InvalidArgument.status(tag::PIPE))?;
    if way_of(end) != state.way {
        return Err(error(Kernel::WrongKind));
    }
    let pipe = end.pipe();
    // The record's data is the pipe's bytes alone.
    let fills = !data.is_empty() && pipe.len() == 0;
    let resizes = state.size != pipe.size() as u64;
    if (fills || resizes) && pipe.touched() {
        return Err(error(Kernel::Busy));
    }
    if fills && let Some(node) = pipe.named_node() {
        crate::user::files::may_write_named(rights, file, node)?;
    }
    if resizes {
        pipe.resize(state.size)?;
    }
    if data.is_empty() {
        return Ok(());
    }
    match pipe.len() {
        0 => socket_checkpoint::fill_plain(pipe, data),
        held if held as u64 == state.bytes => Ok(()),
        _ => Err(error(Kernel::Busy)),
    }
}

/// A side of a terminal: the master takes its number back in its folder and
/// gives the terminal its state ([`tty::Tty::restore`]), after which the
/// terminal side's record says nothing new. The terminal side of a terminal
/// that no restore gave its state is of one whose master the checkpoint does
/// not hold, a container's new console, and takes part of it, with the read
/// right that a controlling terminal needs ([`tty::Tty::restore_console`]).
/// The processes of its session must be restored before it, as they are
/// what it controls.
fn restore_terminal(
    rights: Rights,
    file: &FileObject,
    record: &FileRecord<'_>,
    data: &[u8],
    machine: &dyn Fn(u32) -> u64,
) -> Result<()> {
    let handle = file.tty_handle().ok_or(error(Kernel::WrongKind))?;
    let state = record.terminal.ok_or(Kernel::InvalidArgument.status(tag::TERMINAL))?;
    if state.master != handle.master {
        return Err(error(Kernel::WrongKind));
    }
    let tty = handle.tty();
    if state.master {
        if !tty.untouched() {
            return Err(error(Kernel::Busy));
        }
        tty::Tty::take_number(tty, state.number)?;
    }
    let (Some(line), Some(termios)) = (record.line, record.termios) else { return Ok(()) };
    let termios = <[u8; radix_tty::TERMIOS_SIZE]>::try_from(termios)
        .map_err(|_| Kernel::InvalidArgument.status(tag::TERMIOS))?;
    let input_len = usize::try_from(line.input).map_err(|_| error(Kernel::InvalidArgument))?;
    let (input, output) =
        data.split_at_checked(input_len).ok_or(Kernel::InvalidArgument.status(tag::LINE))?;
    let mut lines = [0u16; radix_tty::LINES];
    let count = line.line_count.min(radix_tty::LINES);
    lines[..count].copy_from_slice(&line.lines()[..count]);
    let saved = tty::Saved {
        id: tty.id(),
        number: state.number,
        locked: state.locked,
        session: machine(state.session),
        foreground: machine(state.foreground),
        window: state.window,
        termios,
        line: radix_tty::Saved {
            complete: line.complete as usize,
            literal: line.literal,
            column: line.column as usize,
            edit_column: line.edit_column as usize,
            output_stopped: line.output_stopped,
            lines,
            line_count: count,
        },
    };
    if state.master {
        return tty::Tty::restore(tty, &saved, input, output);
    }
    if !tty.is_restored() && !rights.contains(Rights::READ) {
        return Err(cap_error(CapError::MissingRights(Rights::READ)));
    }
    tty::Tty::restore_console(tty, &saved)
}

/// Takes the locks the record lists again: its description's, and those
/// of the container's processes it names. A record lock needs the right
/// `lock` asks for it, from the `rights` the file is held with: to read
/// it for a shared one, to write it for an exclusive one (missing_rights
/// otherwise).
#[inline(never)]
fn restore_locks(
    rights: Rights,
    file: &FileObject,
    record: &FileRecord<'_>,
    machine: &dyn Fn(u32) -> u64,
) -> Result<()> {
    for lock in record.locks() {
        let needs = match (lock.whole, lock.exclusive) {
            (true, _) => Rights::NONE,
            (false, false) => Rights::READ,
            (false, true) => Rights::WRITE,
        };
        if !rights.contains(needs) {
            return Err(cap_error(CapError::MissingRights(needs.difference(rights))));
        }
        let (owner, me) = if lock.process == 0 {
            file.note_locked();
            (locks::Owner::Description(file.address()), 0)
        } else {
            let number = machine(lock.process);
            let process = objects::process_by_number(number)
                .ok_or(Kernel::InvalidArgument.status(tag::LOCK))?;
            process.note_record_locks();
            (locks::Owner::Process(number), number)
        };
        let space = if lock.whole { locks::Space::Whole } else { locks::Space::Range };
        let kind = if lock.exclusive { locks::Kind::Exclusive } else { locks::Kind::Shared };
        let taken = locks::Lock { owner, space, kind, start: lock.start, end: lock.end };
        // Another lock in the way: the keeper restores what conflicts.
        locks::lock(&file.at.node, taken, Some(kind), false, me).map_err(|status| {
            if status == error(Kernel::WouldBlock) { error(Kernel::Busy) } else { status }
        })?;
    }
    Ok(())
}

/// The description's status flags, owner and, for a file read by
/// position, offset.
#[inline(never)]
fn restore_description(
    file: &FileObject,
    record: &FileRecord<'_>,
    machine: &dyn Fn(u32) -> u64,
) -> Result<()> {
    let flags = DescriptionFlags(record.status.flags);
    let description = fs::Description {
        append: flags.contains(DescriptionFlags::APPEND),
        non_blocking: flags.contains(DescriptionFlags::NON_BLOCKING),
        ..file.description()
    };
    file.set_description(description);
    if let Some(owner) = record.owner {
        let kind =
            OwnerKind::from_raw(owner.kind).ok_or(Kernel::InvalidArgument.status(tag::OWNER))?;
        file.set_owner(fs::Owner { kind, id: machine(owner.number) });
    }
    if matches!(record.kind, FileKind::File | FileKind::MemoryFile) {
        *file.offset.lock() = record.offset;
    }
    Ok(())
}
