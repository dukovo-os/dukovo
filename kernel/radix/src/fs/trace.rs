// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tracing (Phase 9, ADR 0095, radix-trace(2)): what a process asks of
//! the kernel, as records a tracer reads from a pipe the kernel writes.
//!
//! radix-process(2)'s `trace` makes a [`Trace`] and has the process
//! follow it ([`start`]). From then on each system call of the process's
//! threads takes the slow way through `user::syscall`, with [`begin`]
//! and [`end`] around it, and the places that fork, start programs,
//! deliver signals and end processes add their events ([`forked`],
//! [`exec`], [`signal`], [`exited`]). Only a traced process pays: the
//! system call path looks at one flag of the process.
//!
//! A record is written by the thread it tells of, as one write that the
//! pipe takes whole ([`Pipe::write_keeping`]).
//! A thread waits for room as a pipe's writer does, but leaves [`KEEP`]
//! bytes free, which the records that never wait use: those of a
//! process's end (written by whatever finishes it, perhaps the tracer
//! itself, which must not wait for its own reading) and of a signal that
//! ends or stops it.
//!
//! A process leaves the trace when it ends, or when one of its records
//! finds that no one reads the pipe. The trace goes once no process
//! follows it, and the pipe's writing end with it, so the tracer reads
//! the end of the file.
//!
//! A trace of refusals (TraceFlags::REFUSED, ADR 1245) is for following
//! a program while its developer uses it, so a call that goes through
//! costs it as little as can be: [`begin`] notes the arguments and the
//! time, and [`end`] looks at the status and returns. The record is made
//! after a refusal alone ([`end_refused`]). What such a trace tells of
//! once, and what an error means to it, is `radix_posix::trace`'s.

use core::sync::atomic::{AtomicBool, Ordering};

use radix_abi::Status;
use radix_abi::catalog;
use radix_abi::crash::{MAPPINGS_MAX, Mapping};
use radix_abi::errors::Kernel;
use radix_abi::syscalls as sys;
use radix_abi::trace::{
    TRACE_CALLER_MAX, TRACE_CALLERS_MAX, TRACE_DATA_MAX, TRACE_REACHED_MAX, TRACE_RECORD_MAX,
    TRACE_STACK_MAX, TraceCaller, TraceEvent, TraceFlags, TraceRecord, TraceRecordFlags,
    TraceSignal,
};
use radix_cap::{ObjectKind, Rights, SlotRef};
use radix_hal::UserMode;
use radix_mm::Kmalloc;
use radix_posix::trace::{self as rules, Told};
use radix_sync::SpinLock;
use radix_vfs::{KArc, Slice};

use super::pipe::{self, Pipe};
use crate::Arch;
use crate::sched;
use crate::user::process::{ProcessObject, ProcessRef};
use crate::user::{UserRef, crash};

/// The bytes a waiting record leaves free in the pipe: room for a record
/// that never waits, with no data.
const KEEP: usize = TraceRecord::SIZE;

/// The object kind of a record of a call with no capability.
const NO_OBJECT: u32 = 0xff;

const _: () = assert!(
    TraceCaller::SIZE + MAPPINGS_MAX as usize * Mapping::SIZE + TRACE_STACK_MAX as usize
        == TRACE_CALLER_MAX as usize
);
// The caller's part starts, and every record ends, at a multiple of 8
// bytes, which the room of one without it is.
const _: () = assert!(TRACE_RECORD_MAX.is_multiple_of(8));

/// A trace.
pub struct Trace {
    /// The pipe its records go through. Its one writing end is the
    /// trace's, closed when the trace goes.
    pipe: KArc<Pipe>,
    /// What it follows.
    flags: TraceFlags,
    /// Whether a record was lost since the last one written.
    lost: AtomicBool,
    /// The places a trace of refusals told of a call reaching, with
    /// TraceFlags::REACHED.
    reached: Option<Keys>,
    /// Whose callers it shows, with TraceFlags::CALLER.
    callers: Option<Callers>,
}

/// The keys of what a trace told of once. A leaf lock, held for one look.
type Keys = SpinLock<Told<alloc::vec::Vec<u64, Kmalloc>>>;

/// The process whose refused calls a trace shows the place in the
/// program of.
struct Callers {
    /// Its number: the children it forks are not it.
    process: u64,
    /// The user its maker acted for as it made the trace. What the process
    /// does for another user is not its maker's to read.
    user: u32,
    /// The refusals told of so.
    told: Keys,
}

/// Room for `most` keys.
fn keys(most: u64) -> Result<Keys, Status> {
    let places = radix_mm::bytes::filled(0u64, 2 * most as usize, heap())
        .map_err(|_| Kernel::NoMemory.status(0))?;
    Ok(SpinLock::new(Told::new(places)))
}

/// A trace, shared by the processes that follow it.
pub type TraceRef = alloc::sync::Arc<Trace, Kmalloc>;

impl Trace {
    /// Whether anyone can still read it.
    fn live(&self) -> bool {
        self.pipe.readers() > 0
    }

    /// Whether it follows the children of the processes it follows.
    pub fn follows_children(&self) -> bool {
        self.flags.contains(TraceFlags::CHILDREN)
    }

    /// The program counter, stack pointer and frame pointer of `process`'s
    /// running thread, whose call was refused, if its record is to show
    /// them: for the process this trace was made with, while it acts for
    /// its maker's user, the first time it is refused as `words` and
    /// `place` say from there. The program counter is the C library's,
    /// whichever call of the program's led to it; the stack pointer tells
    /// most of these apart.
    fn caller(&self, process: &ProcessObject, words: [u64; 2], place: &[u8]) -> Option<[u64; 3]> {
        let callers = self.callers.as_ref()?;
        if process.number() != callers.process || process.identity().user != callers.user {
            return None;
        }
        let registers = Arch::frame_registers(&Arch::user_registers()?);
        let [pc, sp, _] = registers;
        let key = rules::key(&[words[0], words[1], pc, sp], place);
        callers.told.lock().first(key).then_some(registers)
    }
}

impl Drop for Trace {
    fn drop(&mut self) {
        self.pipe.close_writer();
    }
}

/// The running thread's number.
fn running_id() -> u64 {
    sched::running().map_or(0, |me| me.id())
}

/// The heap a trace's memory comes from.
fn heap() -> Kmalloc {
    radix_mm::HEAP.with(radix_mm::Flags::MAY_SLEEP)
}

/// radix-process(2)'s `trace`, called by `user`'s thread: `target`
/// follows a new trace with `flags`, whose file goes in `user`'s slot
/// `to`.
pub fn start(
    user: &UserRef,
    target: &ProcessRef,
    flags: TraceFlags,
    to: u32,
) -> Result<(), Status> {
    // A process that runs may have become what its tracer could not have
    // made it.
    if ProcessRef::ptr_eq(target, &user.process) || flags.contains(TraceFlags::CALLER) {
        return Err(Kernel::InvalidArgument.status(0));
    }
    begin_trace(user, target, flags, to)
}

/// radix-process(2)'s `trace_new`: as [`start`], for a process `user`'s
/// made and has not started, which alone may have its callers shown.
pub fn start_new(
    user: &UserRef,
    target: &ProcessRef,
    flags: TraceFlags,
    to: u32,
) -> Result<(), Status> {
    if !target.not_started() {
        return Err(Kernel::Busy.status(0));
    }
    begin_trace(user, target, flags, to)
}

/// What [`start`] and [`start_new`] share, once they know that `user` may
/// trace `target` with `flags`.
fn begin_trace(
    user: &UserRef,
    target: &ProcessRef,
    flags: TraceFlags,
    to: u32,
) -> Result<(), Status> {
    let of_refusals = TraceFlags::REACHED.union(TraceFlags::CALLER);
    if flags.bits() & of_refusals.bits() != 0 && !flags.contains(TraceFlags::REFUSED) {
        return Err(Kernel::InvalidArgument.status(1));
    }
    if target.with_trace(|trace| trace.as_ref().is_some_and(|trace| trace.live())) {
        return Err(Kernel::Busy.status(0));
    }
    let reached =
        if flags.contains(TraceFlags::REACHED) { Some(keys(TRACE_REACHED_MAX)?) } else { None };
    let callers = if flags.contains(TraceFlags::CALLER) {
        let told = keys(TRACE_CALLERS_MAX)?;
        Some(Callers { process: target.number(), user: user.process.identity().user, told })
    } else {
        None
    };
    let (pipe, reader) = pipe::for_kernel()?;
    let trace = Trace { pipe, flags, lost: AtomicBool::new(false), reached, callers };
    let trace =
        alloc::sync::Arc::try_new_in(trace, heap()).map_err(|_| Kernel::NoMemory.status(0))?;
    // Another tracer may have come first meanwhile.
    if !follow(target, &trace) {
        return Err(Kernel::Busy.status(0));
    }
    // Another thread of its maker's may have started it meanwhile, and
    // others given it what its stack would show. Nobody can read the trace
    // yet.
    if flags.contains(TraceFlags::CALLER) && !target.not_started() {
        leave(target, &trace);
        return Err(Kernel::Busy.status(0));
    }
    let slot = SlotRef::new(user.process.cspace(), to);
    let rights = Rights::READ.union(Rights::COPY).union(Rights::TRANSFER);
    crate::user::files::install_file(user, slot, ObjectKind::File, rights, reader, false)
        .inspect_err(|_| leave(target, &trace))?;
    let thread = target.number();
    event(target, &trace, thread, TraceEvent::Attach, 0, 0, &[], false);
    Ok(())
}

/// Has `process` follow `trace`; `false` if it follows another that
/// someone reads.
fn follow(process: &ProcessObject, trace: &TraceRef) -> bool {
    let old = process.with_trace(|current| {
        if current.as_ref().is_some_and(|trace| trace.live()) {
            Err(())
        } else {
            Ok(current.replace(trace.clone()))
        }
    });
    // A trace it leaves goes here, with the lock let go.
    old.is_ok()
}

/// The trace that follows `process`, if one does.
fn trace_of(process: &ProcessObject) -> Option<TraceRef> {
    if !process.traced() {
        return None;
    }
    process.with_trace(|trace| trace.clone())
}

/// `process` leaves `trace`, if it still follows it.
fn leave(process: &ProcessObject, trace: &TraceRef) {
    let gone = process.with_trace(|current| match current {
        Some(now) if TraceRef::ptr_eq(now, trace) => current.take(),
        _ => None,
    });
    drop(gone);
}

/// What [`begin`] noted of a system call for [`end`].
pub struct Begun {
    trace: TraceRef,
    number: u64,
    args: [u64; 10],
    time_ns: u64,
    object: u32,
    flags: TraceRecordFlags,
    /// The record so far: room for its header, then its input data.
    bytes: alloc::vec::Vec<u8, Kmalloc>,
}

/// The byte arguments of system call `number` with `args`: for each, the
/// register its address is in (its length is in the next), and whether
/// the kernel writes it.
fn byte_args(number: u64, args: &[u64; 10]) -> (usize, &'static [(u8, bool)]) {
    if number == sys::CAP_CALL {
        // A method's words start at the third register.
        (2, catalog::method_bytes(label_of(number, args)))
    } else {
        (0, catalog::syscall_bytes(number))
    }
}

/// The label of the method system call `number` with `args` calls: the
/// info word's low half; 0 for a call of no method.
fn label_of(number: u64, args: &[u64; 10]) -> u32 {
    if number == sys::CAP_CALL { args[1] as u32 } else { 0 }
}

/// The kind of object the capability system call `number` with `args`
/// names designates now.
fn object_of(user: &UserRef, number: u64, args: &[u64; 10]) -> u32 {
    if number == sys::YIELD {
        return NO_OBJECT;
    }
    // A slot number that does not fit is refused by the call itself.
    u32::try_from(args[0])
        .ok()
        .and_then(|slot| crate::caps::get(SlotRef::new(user.process.cspace(), slot)).ok())
        .map_or(NO_OBJECT, |cap| cap.kind() as u32)
}

/// Copies what the input byte arguments of system call `number` with
/// `args` hold to the end of `bytes`, up to TRACE_DATA_MAX bytes of each
/// and as far as the first that cannot be read; returns INPUT_CUT if one
/// was longer.
fn copy_inputs(
    bytes: &mut alloc::vec::Vec<u8, Kmalloc>,
    number: u64,
    args: &[u64; 10],
) -> TraceRecordFlags {
    let mut flags = TraceRecordFlags::NONE;
    let (base, bytes_args) = byte_args(number, args);
    for &(word, _) in bytes_args.iter().filter(|(_, writes)| !writes) {
        let at = base + usize::from(word);
        let (address, len) = (args[at], args[at + 1]);
        if len > TRACE_DATA_MAX {
            flags = flags.union(TraceRecordFlags::INPUT_CUT);
        }
        if !copy_in(bytes, address, len.min(TRACE_DATA_MAX) as usize) {
            break;
        }
    }
    flags
}

/// Copies the first input byte argument of system call `number` with
/// `args`, a path or an address, to the start of `place`; returns how many
/// bytes, 0 if there is none to read.
fn copy_place(place: &mut [u8; TRACE_DATA_MAX as usize], number: u64, args: &[u64; 10]) -> usize {
    let (base, bytes_args) = byte_args(number, args);
    let Some(&(word, _)) = bytes_args.iter().find(|(_, writes)| !writes) else { return 0 };
    let at = base + usize::from(word);
    let (address, len) = (args[at], args[at + 1].min(TRACE_DATA_MAX));
    let read = radix_ipc::range::user_bytes(address, len)
        && Arch::copy_from_user(&mut place[..len as usize], address);
    if read { len as usize } else { 0 }
}

/// Copies `len` bytes of the running program's memory at `address` to
/// the end of `bytes`; `false`, with `bytes` as it was, if they cannot be
/// read.
fn copy_in(bytes: &mut alloc::vec::Vec<u8, Kmalloc>, address: u64, len: usize) -> bool {
    let at = bytes.len();
    if at + len > bytes.capacity() || !radix_ipc::range::user_bytes(address, len as u64) {
        return false;
    }
    while bytes.len() < at + len {
        // Room was checked above.
        let _ = bytes.push_within_capacity(0);
    }
    if !Arch::copy_from_user(&mut bytes[at..], address) {
        bytes.truncate(at);
        return false;
    }
    true
}

/// A record's bytes, with room for its header: `None`, and a record
/// lost, if there is no memory for them.
fn new_record(trace: &Trace) -> Option<alloc::vec::Vec<u8, Kmalloc>> {
    let mut bytes = alloc::vec::Vec::new_in(heap());
    if bytes.try_reserve_exact(TRACE_RECORD_MAX as usize).is_err() {
        trace.lost.store(true, Ordering::Relaxed);
        return None;
    }
    while bytes.len() < TraceRecord::SIZE {
        // Room was reserved above.
        let _ = bytes.push_within_capacity(0);
    }
    Some(bytes)
}

/// A traced process's thread begins system call `number` with `args`:
/// notes what its record needs from now. `None` if the process no longer
/// follows a trace, or there is no memory for the record.
pub fn begin(user: &UserRef, number: u64, args: &[u64; 10]) -> Option<Begun> {
    let trace = trace_of(&user.process)?;
    let mut flags = TraceRecordFlags::NONE;
    let (object, bytes) = if trace.flags.contains(TraceFlags::REFUSED) {
        // [`end_refused`] makes the record, if there is to be one.
        (NO_OBJECT, alloc::vec::Vec::new_in(heap()))
    } else {
        let mut bytes = new_record(&trace)?;
        let object = object_of(user, number, args);
        if trace.flags.contains(TraceFlags::DATA) {
            flags = copy_inputs(&mut bytes, number, args);
        }
        (object, bytes)
    };
    Some(Begun { trace, number, args: *args, time_ns: sched::now_ns(), object, flags, bytes })
}

/// The call [`begin`] noted returned with `status` (0 for success) and
/// `results`: writes its record, waiting for room.
pub fn end(user: &UserRef, begun: Begun, status: u64, results: &[u64; 10]) {
    if begun.trace.flags.contains(TraceFlags::REFUSED) {
        return end_refused(user, begun, Status(status));
    }
    let Begun { trace, number, args, time_ns, object, mut flags, mut bytes } = begun;
    let duration_ns = sched::now_ns().saturating_sub(time_ns);
    let data_in = bytes.len() - TraceRecord::SIZE;
    let label = label_of(number, &args);
    if status == 0 && number == sys::CAP_CALL && trace.flags.contains(TraceFlags::DATA) {
        // What a method wrote: as much of its first output argument as
        // its count of bytes written says.
        let output = catalog::method_bytes(label).iter().find(|(_, writes)| *writes);
        if let (Some(&(word, _)), Some(count)) = (output, catalog::method_written(label)) {
            let at = 2 + usize::from(word);
            let (address, len) = (args[at], args[at + 1]);
            let written = results[2 + usize::from(count)].min(len);
            if written > TRACE_DATA_MAX {
                flags = flags.union(TraceRecordFlags::OUTPUT_CUT);
            }
            copy_in(&mut bytes, address, written.min(TRACE_DATA_MAX) as usize);
        }
    }
    let data_out = bytes.len() - TraceRecord::SIZE - data_in;
    let thread = running_id();
    let header = Header {
        event: TraceEvent::Call,
        flags,
        process: user.process.number(),
        thread,
        time_ns,
        duration_ns,
        number: number as u32,
        label,
        object,
        data: (data_in, data_out),
        caller: 0,
        status,
        value: 0,
    };
    header.put(&mut bytes, &args, results);
    write(&user.process, &trace, bytes, true);
}

/// [`end`] in a trace of refusals: writes a record only if the call was
/// refused, or was the first to reach a place and the trace tells of
/// those.
fn end_refused(user: &UserRef, begun: Begun, status: Status) {
    let Begun { trace, number, args, time_ns, .. } = begun;
    let label = label_of(number, &args);
    // A method's words start at the third register.
    let refused = rules::is_refusal(status, label, &args[2..]);
    let reaches = rules::went_through(status) && rules::reaches(label);
    let reached = trace.reached.as_ref().filter(|_| reaches);
    if !refused && reached.is_none() {
        return;
    }
    let duration_ns = sched::now_ns().saturating_sub(time_ns);
    let mut place = [0u8; TRACE_DATA_MAX as usize];
    let len = copy_place(&mut place, number, &args);
    let place = &place[..len];
    if let Some(reached) = reached {
        let first = reached.lock().first(rules::key(&[u64::from(label)], place));
        if !first && !rules::asks_for_a_name(label, place) {
            return;
        }
    }
    let Some(mut bytes) = new_record(&trace) else { return };
    let mut flags = TraceRecordFlags::NONE;
    if trace.flags.contains(TraceFlags::DATA) {
        flags = copy_inputs(&mut bytes, number, &args);
    }
    let data_in = bytes.len() - TraceRecord::SIZE;
    let caller = if refused {
        // A call that is no method's has label 0, which no method has.
        let words = [number << 32 | u64::from(label), status.0];
        trace.caller(&user.process, words, place)
    } else {
        None
    };
    let caller = caller.map_or(0, |registers| put_caller(&mut bytes, user, registers));
    let header = Header {
        event: TraceEvent::Call,
        flags,
        process: user.process.number(),
        thread: running_id(),
        time_ns,
        duration_ns,
        number: number as u32,
        label,
        object: object_of(user, number, &args),
        data: (data_in, 0),
        caller,
        status: status.0,
        value: 0,
    };
    header.put(&mut bytes, &args, &[0; 10]);
    write(&user.process, &trace, bytes, true);
}

/// Adds where the running thread of `user` made its call to `bytes`, a
/// record with its data: a TraceCaller with `registers`, then the
/// mappings and the stack. Returns how many bytes those are: 0, and
/// `bytes` with no more than its padding, without memory for them, as a
/// record without its caller tells of the refusal all the same.
fn put_caller(
    bytes: &mut alloc::vec::Vec<u8, Kmalloc>,
    user: &UserRef,
    registers: [u64; 3],
) -> usize {
    pad(bytes);
    let Ok(mut part) = radix_mm::bytes::zeroed(TRACE_CALLER_MAX as usize, heap()) else {
        return 0;
    };
    let [pc, sp, fp] = registers;
    let (header, frames) = part.split_at_mut(TraceCaller::SIZE);
    let (mappings, stack) = crash::put_frames(user, sp, frames, TRACE_STACK_MAX as usize);
    let mut set = |offset: usize, value: &[u8]| {
        header[offset..offset + value.len()].copy_from_slice(value);
    };
    set(TraceCaller::OFFSET_PC, &pc.to_le_bytes());
    set(TraceCaller::OFFSET_SP, &sp.to_le_bytes());
    set(TraceCaller::OFFSET_FP, &fp.to_le_bytes());
    set(TraceCaller::OFFSET_MAPPINGS, &(mappings as u32).to_le_bytes());
    set(TraceCaller::OFFSET_STACK_LEN, &(stack as u32).to_le_bytes());
    let size = TraceCaller::SIZE + mappings * Mapping::SIZE + stack;
    if radix_mm::bytes::extend(bytes, &part[..size]).is_err() {
        return 0;
    }
    size
}

/// Adds zeros to `bytes`, whose room is a multiple of 8 bytes, up to the
/// next multiple.
fn pad(bytes: &mut alloc::vec::Vec<u8, Kmalloc>) {
    while !bytes.len().is_multiple_of(8) {
        let _ = bytes.push_within_capacity(0);
    }
}

/// A record's header, but for its arguments and results.
struct Header {
    event: TraceEvent,
    flags: TraceRecordFlags,
    process: u64,
    thread: u64,
    time_ns: u64,
    duration_ns: u64,
    number: u32,
    label: u32,
    object: u32,
    /// The bytes of input and output data.
    data: (usize, usize),
    /// The bytes that say where the call was made.
    caller: usize,
    status: u64,
    value: u64,
}

impl Header {
    /// Writes it, with `args` and `results`, at the start of `bytes`.
    fn put(&self, bytes: &mut [u8], args: &[u64; 10], results: &[u64; 10]) {
        let mut set = |offset: usize, value: &[u8]| {
            bytes[offset..offset + value.len()].copy_from_slice(value);
        };
        set(TraceRecord::OFFSET_EVENT, &self.event.raw().to_le_bytes());
        set(TraceRecord::OFFSET_FLAGS, &(self.flags.bits() as u16).to_le_bytes());
        set(TraceRecord::OFFSET_PROCESS, &self.process.to_le_bytes());
        set(TraceRecord::OFFSET_THREAD, &self.thread.to_le_bytes());
        set(TraceRecord::OFFSET_TIME_NS, &self.time_ns.to_le_bytes());
        set(TraceRecord::OFFSET_DURATION_NS, &self.duration_ns.to_le_bytes());
        set(TraceRecord::OFFSET_NUMBER, &self.number.to_le_bytes());
        set(TraceRecord::OFFSET_LABEL, &self.label.to_le_bytes());
        set(TraceRecord::OFFSET_OBJECT, &self.object.to_le_bytes());
        set(TraceRecord::OFFSET_DATA_IN, &(self.data.0 as u32).to_le_bytes());
        set(TraceRecord::OFFSET_DATA_OUT, &(self.data.1 as u32).to_le_bytes());
        set(TraceRecord::OFFSET_CALLER, &(self.caller as u32).to_le_bytes());
        set(TraceRecord::OFFSET_STATUS, &self.status.to_le_bytes());
        set(TraceRecord::OFFSET_VALUE, &self.value.to_le_bytes());
        for (i, (arg, result)) in args.iter().zip(results).enumerate() {
            set(TraceRecord::OFFSET_ARGS + 8 * i, &arg.to_le_bytes());
            set(TraceRecord::OFFSET_RESULTS + 8 * i, &result.to_le_bytes());
        }
    }
}

/// Writes `bytes`, a record with its header, to `trace`'s pipe for
/// `process`: padded to 8 bytes, with its size, and its `lost` flag if a
/// record was lost before it. With `wait`, waits for room, leaving
/// [`KEEP`] bytes free; without, a record that does not fit is lost. A
/// pipe no one reads ends the trace for `process`.
fn write(
    process: &ProcessObject,
    trace: &TraceRef,
    mut bytes: alloc::vec::Vec<u8, Kmalloc>,
    wait: bool,
) {
    pad(&mut bytes);
    let size = bytes.len() as u32;
    bytes[TraceRecord::OFFSET_SIZE..TraceRecord::OFFSET_SIZE + 4]
        .copy_from_slice(&size.to_le_bytes());
    let lost = trace.lost.swap(false, Ordering::Relaxed);
    if lost {
        let at = TraceRecord::OFFSET_FLAGS;
        let flags =
            u16::from_le_bytes([bytes[at], bytes[at + 1]]) | TraceRecordFlags::LOST.bits() as u16;
        bytes[at..at + 2].copy_from_slice(&flags.to_le_bytes());
    }
    let keep = if wait { KEEP } else { 0 };
    match trace.pipe.write_keeping(&Slice(&bytes), keep, !wait) {
        Ok(_) => {}
        Err(status) if is_gone(status) => leave(process, trace),
        Err(_) => trace.lost.store(true, Ordering::Relaxed),
    }
}

/// Whether `status` is gone: a pipe no one reads.
fn is_gone(status: Status) -> bool {
    status.domain() == Kernel::DOMAIN && status.code() == Kernel::Gone as u16
}

/// Writes an event's record for `process`'s thread `thread`, with
/// `number` and `value`, and `data` (cut to TRACE_DATA_MAX bytes) as its
/// input data; waiting for room if `wait`.
#[allow(clippy::too_many_arguments)]
fn event(
    process: &ProcessObject,
    trace: &TraceRef,
    thread: u64,
    event: TraceEvent,
    number: u32,
    value: u64,
    data: &[u8],
    wait: bool,
) {
    let Some(mut bytes) = new_record(trace) else { return };
    let data = &data[..data.len().min(TRACE_DATA_MAX as usize)];
    for &byte in data {
        // TRACE_RECORD_MAX bytes were reserved.
        let _ = bytes.push_within_capacity(byte);
    }
    let header = Header {
        event,
        flags: TraceRecordFlags::NONE,
        process: process.number(),
        thread,
        time_ns: sched::now_ns(),
        duration_ns: 0,
        number,
        label: 0,
        object: NO_OBJECT,
        data: (data.len(), 0),
        caller: 0,
        status: 0,
        value,
    };
    header.put(&mut bytes, &[0; 10], &[0; 10]);
    write(process, trace, bytes, wait);
}

/// `parent`'s running thread made `child` (`fork`, or `exec` of a process
/// `create` made), which has not started: if a trace follows `parent`,
/// it hears of the child, and if it follows children, the child follows
/// it too, unless its maker traces it already ([`start_new`]).
pub fn forked(parent: &ProcessObject, child: &ProcessObject) {
    let Some(trace) = trace_of(parent) else { return };
    if trace.follows_children() && follow(child, &trace) {
        event(child, &trace, child.number(), TraceEvent::Attach, 0, 0, &[], true);
    }
    let thread = running_id();
    event(parent, &trace, thread, TraceEvent::Fork, 0, child.number(), &[], true);
}

/// `process`'s thread `thread` started the program at `path`, as the
/// C library named it.
pub fn exec(process: &ProcessObject, thread: u64, path: &[u8]) {
    if let Some(trace) = trace_of(process) {
        event(process, &trace, thread, TraceEvent::Exec, 0, 0, path, true);
    }
}

/// `process`'s thread `thread` took `signal`, and `what` was done with
/// it. A signal that ends or stops the process does not wait for room.
pub fn signal(process: &ProcessObject, thread: u64, signal: u32, what: TraceSignal) {
    if let Some(trace) = trace_of(process) {
        let wait = !matches!(what, TraceSignal::Ended | TraceSignal::Stopped);
        event(process, &trace, thread, TraceEvent::Signal, signal, what.raw(), &[], wait);
    }
}

/// `process` ended with wait status `status`: its last record, which does
/// not wait for room, and it leaves its trace.
pub fn exited(process: &ProcessObject, status: u32) {
    let Some(trace) = trace_of(process) else { return };
    let thread = process.number();
    event(process, &trace, thread, TraceEvent::Exit, 0, u64::from(status), &[], false);
    leave(process, &trace);
}
