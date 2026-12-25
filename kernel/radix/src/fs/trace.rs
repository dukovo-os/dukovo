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
//!
//! With TraceFlags::CALLER a record says where in the program its call was
//! made: a refusal's by a copy of the stack ([`put_stack`]), and in a trace
//! of all calls (ADR 1249) each by the few words of it that lead there
//! ([`put_words`]). Such a trace also counts what it costs the program, the
//! waiting for its reader included.

use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use radix_abi::Status;
use radix_abi::catalog;
use radix_abi::crash::{MAPPINGS_MAX, Mapping};
use radix_abi::errors::Kernel;
use radix_abi::syscalls as sys;
use radix_abi::trace::{
    TRACE_CALLER_MAX, TRACE_CALLERS_MAX, TRACE_DATA_MAX, TRACE_REACHED_MAX, TRACE_RECORD_MAX,
    TRACE_STACK_MAX, TRACE_WORDS_MAX, TraceCaller, TraceEvent, TraceFlags, TraceRecord,
    TraceRecordFlags, TraceSignal,
};
use radix_cap::{ObjectKind, Rights, SlotRef};
use radix_hal::UserMode;
use radix_mm::Kmalloc;
use radix_posix::trace::{self as rules, Group, Looked, Seen, Told, Words};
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

/// How much of a stack is read at a time for the words of it in a record.
const STACK_PART: usize = 2048;
const _: () = assert!(STACK_PART.is_multiple_of(size_of::<Group>()));

/// How many threads of a process a trace remembers the stacks of, 16 KiB for
/// each. Of more threads than that some are looked at whole at each call.
const STACKS_MOST: usize = 16;

/// The bytes that say where a call was made in a trace of all calls,
/// without mappings, and the part of the stack that is looked at behind the
/// words kept so far. A whole record with it is no more than a slab of the
/// heap's gives.
const WORDS_ROOM: usize =
    TraceCaller::SIZE + TRACE_WORDS_MAX as usize * size_of::<u64>() + STACK_PART;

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
    /// How many nanoseconds longer calls took for being traced, in a trace
    /// of all calls.
    spent_ns: AtomicU64,
}

/// The keys of what a trace told of once. A leaf lock, held for one look.
type Keys = SpinLock<Told<alloc::vec::Vec<u64, Kmalloc>>>;

/// The process whose calls a trace shows the place in the program of.
struct Callers {
    /// Its number: the children it forks are not it.
    process: u64,
    /// The user its maker acted for as it made the trace. What the process
    /// does for another user is not its maker's to read.
    user: u32,
    /// Which of its calls.
    of: CallersOf,
}

/// Which calls a trace shows the place in the program of.
enum CallersOf {
    /// The first refusal of each kind: those told of.
    Refusals(Keys),
    /// All.
    Calls(Code),
}

/// Where the code of the process a trace shows the callers of is. Each is
/// a number of its own, and a call that reads one while another changes it
/// has a record that leads less far.
struct Code {
    /// The first address a file is mapped to run at.
    start: AtomicU64,
    /// The end of the last. What lies between the files is taken for code
    /// too: the tracer knows better.
    end: AtomicU64,
    /// Whether the files are to be looked for again, and told of.
    moved: AtomicBool,
    /// What the stacks of the process's threads held at their last calls, by
    /// the thread's number. One is taken out while its thread looks at its
    /// stack. A leaf lock, held for one look at the list, which has room for
    /// [`STACKS_MOST`].
    stacks: SpinLock<alloc::vec::Vec<(u64, Option<Stack>), Kmalloc>>,
}

/// What a thread's stack held.
type Stack = Seen<alloc::vec::Vec<Looked, Kmalloc>>;

impl Code {
    /// Code that is still to be looked for.
    fn new() -> Result<Code, Status> {
        let mut stacks = alloc::vec::Vec::new_in(heap());
        stacks.try_reserve_exact(STACKS_MOST).map_err(|_| Kernel::NoMemory.status(0))?;
        Ok(Code {
            start: AtomicU64::new(0),
            end: AtomicU64::new(0),
            moved: AtomicBool::new(true),
            stacks: SpinLock::new(stacks),
        })
    }

    /// Takes what the stack of the thread `thread` held at its last call;
    /// nothing for its first, and one that remembers nothing without memory.
    fn take_stack(&self, thread: u64) -> Stack {
        let mut stacks = self.stacks.lock();
        let held = stacks.iter_mut().find(|(of, _)| *of == thread);
        if let Some(held) = held.and_then(|(_, stack)| stack.take()) {
            return held;
        }
        drop(stacks);
        let looked = radix_mm::bytes::filled(Looked::NONE, Looked::MOST, heap());
        Seen::new(looked.unwrap_or_else(|_| alloc::vec::Vec::new_in(heap())))
    }

    /// Puts back what the stack of the thread `thread` holds now.
    fn put_stack(&self, thread: u64, stack: Stack) {
        let mut stacks = self.stacks.lock();
        let gone = match stacks.iter_mut().find(|(of, _)| *of == thread) {
            Some((_, place)) => place.replace(stack),
            None => match stacks.push_within_capacity((thread, Some(stack))) {
                Ok(_) => None,
                Err(held) => {
                    // The other thread ended, or has to begin anew.
                    let place = thread as usize % stacks.len();
                    core::mem::replace(&mut stacks[place], held).1
                }
            },
        };
        // Its memory goes once the lock does.
        drop(stacks);
        drop(gone);
    }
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

    /// Which calls of `process` this trace shows the callers of: some for
    /// the process it was made with, while it acts for its maker's user.
    fn callers_of(&self, process: &ProcessObject) -> Option<&CallersOf> {
        let callers = self.callers.as_ref()?;
        let shown = process.number() == callers.process && process.user() == callers.user;
        shown.then_some(&callers.of)
    }

    /// The program counter, stack pointer and frame pointer of `process`'s
    /// running thread, whose call was refused, if its record is to show
    /// them: the first time it is refused as `words` and `place` say from
    /// there. The program counter is the C library's, whichever call of the
    /// program's led to it; the stack pointer tells most of these apart.
    fn refused_from(
        &self,
        process: &ProcessObject,
        words: [u64; 2],
        place: &[u8],
    ) -> Option<[u64; 3]> {
        let CallersOf::Refusals(told) = self.callers_of(process)? else { return None };
        let registers = Arch::frame_registers(&Arch::user_registers()?);
        let [pc, sp, _] = registers;
        let key = rules::key(&[words[0], words[1], pc, sp], place);
        told.lock().first(key).then_some(registers)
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
    if flags.contains(TraceFlags::REACHED) && !flags.contains(TraceFlags::REFUSED) {
        return Err(Kernel::InvalidArgument.status(1));
    }
    if target.with_trace(|trace| trace.as_ref().is_some_and(|trace| trace.live())) {
        return Err(Kernel::Busy.status(0));
    }
    let reached =
        if flags.contains(TraceFlags::REACHED) { Some(keys(TRACE_REACHED_MAX)?) } else { None };
    let callers = if flags.contains(TraceFlags::CALLER) {
        let of = if flags.contains(TraceFlags::REFUSED) {
            CallersOf::Refusals(keys(TRACE_CALLERS_MAX)?)
        } else {
            CallersOf::Calls(Code::new()?)
        };
        Some(Callers { process: target.number(), user: user.process.user(), of })
    } else {
        None
    };
    let (pipe, reader) = pipe::for_kernel()?;
    let (lost, spent_ns) = (AtomicBool::new(false), AtomicU64::new(0));
    let trace = Trace { pipe, flags, lost, reached, callers, spent_ns };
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
    /// What noting it took, and how long the thread had run as the call
    /// began, in a trace of all calls.
    noted_ns: u64,
    ran_ns: u64,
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
    zeros(bytes, at + len);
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
    let words = trace.callers.as_ref().is_some_and(|c| matches!(c.of, CallersOf::Calls(_)));
    let room = TRACE_RECORD_MAX as usize + if words { WORDS_ROOM } else { 0 };
    if bytes.try_reserve_exact(room).is_err() {
        trace.lost.store(true, Ordering::Relaxed);
        return None;
    }
    zeros(&mut bytes, TraceRecord::SIZE);
    Some(bytes)
}

/// Adds zeros to `bytes` until it is `len` long. There is room for them.
fn zeros(bytes: &mut alloc::vec::Vec<u8, Kmalloc>, len: usize) {
    let _ = radix_mm::bytes::lengthen(bytes, len, 0);
}

/// A traced process's thread begins system call `number` with `args`:
/// notes what its record needs from now. `None` if the process no longer
/// follows a trace, or there is no memory for the record.
pub fn begin(user: &UserRef, number: u64, args: &[u64; 10]) -> Option<Begun> {
    let trace = trace_of(&user.process)?;
    let entered_ns = sched::now_ns();
    if trace.flags.contains(TraceFlags::REFUSED) {
        // [`end_refused`] makes the record, if there is to be one.
        return Some(Begun {
            trace,
            number,
            args: *args,
            time_ns: entered_ns,
            noted_ns: 0,
            ran_ns: 0,
            object: NO_OBJECT,
            flags: TraceRecordFlags::NONE,
            bytes: alloc::vec::Vec::new_in(heap()),
        });
    }
    let mut flags = TraceRecordFlags::NONE;
    let mut bytes = new_record(&trace)?;
    let object = object_of(user, number, args);
    if trace.flags.contains(TraceFlags::DATA) {
        flags = copy_inputs(&mut bytes, number, args);
    }
    let time_ns = sched::now_ns();
    Some(Begun {
        trace,
        number,
        args: *args,
        time_ns,
        noted_ns: time_ns - entered_ns,
        ran_ns: sched::ran_ns(time_ns),
        object,
        flags,
        bytes,
    })
}

/// The call [`begin`] noted returned with `status` (0 for success) and
/// `results`: writes its record, waiting for room.
pub fn end(user: &UserRef, begun: Begun, status: u64, results: &[u64; 10]) {
    if begun.trace.flags.contains(TraceFlags::REFUSED) {
        return end_refused(user, begun, Status(status));
    }
    let Begun { trace, number, args, time_ns, noted_ns, ran_ns, object, mut flags, mut bytes } =
        begun;
    let ended_ns = sched::now_ns();
    let duration_ns = ended_ns.saturating_sub(time_ns);
    let ran_ns = sched::ran_ns(ended_ns).saturating_sub(ran_ns);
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
    let caller = if let Some(CallersOf::Calls(code)) = trace.callers_of(&user.process) {
        if status == 0 && rules::maps_to_run(label, &args[2..]) {
            code.moved.store(true, Ordering::Relaxed);
        }
        put_words(&mut bytes, user, code, trace.spent_ns.load(Ordering::Relaxed))
    } else {
        0
    };
    let header = Header {
        event: TraceEvent::Call,
        flags,
        process: user.process.number(),
        thread: running_id(),
        time_ns,
        duration_ns,
        number: number as u32,
        label,
        object,
        data: (data_in, data_out),
        caller,
        status,
        value: duration_ns.saturating_sub(ran_ns),
    };
    header.put(&mut bytes, &args, results);
    write(&user.process, &trace, bytes, true);
    let spent_ns = noted_ns + sched::now_ns().saturating_sub(ended_ns);
    trace.spent_ns.fetch_add(spent_ns, Ordering::Relaxed);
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
        trace.refused_from(&user.process, words, place)
    } else {
        None
    };
    let caller = caller.map_or(0, |registers| put_stack(&mut bytes, user, registers));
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
fn put_stack(
    bytes: &mut alloc::vec::Vec<u8, Kmalloc>,
    user: &UserRef,
    registers: [u64; 3],
) -> usize {
    pad(bytes);
    let Ok(mut part) = radix_mm::bytes::zeroed(TRACE_CALLER_MAX as usize, heap()) else {
        return 0;
    };
    let [_, sp, _] = registers;
    let (header, frames) = part.split_at_mut(TraceCaller::SIZE);
    let (mappings, stack) = crash::put_frames(user, sp, frames, TRACE_STACK_MAX as usize);
    put_caller(header, registers, 0, [mappings, stack, 0]);
    let size = TraceCaller::SIZE + mappings * Mapping::SIZE + stack;
    if radix_mm::bytes::extend(bytes, &part[..size]).is_err() {
        return 0;
    }
    size
}

/// Adds where the running thread of `user` made its call to `bytes`, a
/// record with its data, in a trace of all calls that cost the program
/// `spent_ns` so far: a TraceCaller, then the mappings if they are not as
/// the record before this one said, and the words of the stack that point
/// into `code` or the stack. Returns how many bytes those are: 0, and
/// `bytes` with no more than its padding, without memory for them.
fn put_words(
    bytes: &mut alloc::vec::Vec<u8, Kmalloc>,
    user: &UserRef,
    code: &Code,
    spent_ns: u64,
) -> usize {
    const MOST: usize = TRACE_WORDS_MAX as usize;
    let Some(registers) = Arch::user_registers() else { return 0 };
    let registers = Arch::frame_registers(&registers);
    let [_, sp, _] = registers;
    pad(bytes);
    let at = bytes.len();
    let moved = code.moved.swap(false, Ordering::Relaxed);
    let for_mappings = if moved { MAPPINGS_MAX as usize * Mapping::SIZE } else { 0 };
    if bytes.try_reserve_exact(WORDS_ROOM + for_mappings).is_err() {
        code.moved.fetch_or(moved, Ordering::Relaxed);
        return 0;
    }
    let mut mappings = 0;
    if moved {
        zeros(bytes, at + TraceCaller::SIZE + for_mappings);
        let place = &mut bytes[at + TraceCaller::SIZE..];
        (mappings, _) = crash::put_frames(user, sp, place, 0);
        // They come lowest first.
        let (mapped, _) = place.as_chunks::<{ Mapping::SIZE }>();
        if let [first, ..] = &mapped[..mappings] {
            let last = &mapped[mappings - 1];
            let word = |mapping: &[u8; Mapping::SIZE], offset: usize| {
                mapping[offset..].first_chunk().map_or(0, |bytes| u64::from_le_bytes(*bytes))
            };
            code.start.store(word(first, Mapping::OFFSET_START), Ordering::Relaxed);
            code.end.store(word(last, Mapping::OFFSET_END), Ordering::Relaxed);
        }
    }
    let words_at = at + TraceCaller::SIZE + mappings * Mapping::SIZE;
    bytes.truncate(words_at);
    zeros(bytes, words_at);
    let top = user.space().region_end(sp).unwrap_or(sp);
    let words = Words {
        code: (code.start.load(Ordering::Relaxed), code.end.load(Ordering::Relaxed)),
        stack: (sp, top),
    };
    // It is looked at in whole groups of words, the first of which may begin
    // below the stack pointer, on the same page.
    let mut from = sp - sp % size_of::<Group>() as u64;
    let end = top.min(from.saturating_add(TRACE_STACK_MAX));
    // The words are looked at where they stay, behind those kept before
    // them, for which room was made above.
    zeros(bytes, words_at + (MOST * size_of::<u64>()).min((end - from) as usize) + STACK_PART);
    let (place, _) = bytes[words_at..].as_chunks_mut::<{ size_of::<u64>() }>();
    let mut count = 0;
    let thread = running_id();
    let mut seen = code.take_stack(thread);
    // A stack pointer that is none leads nowhere.
    while sp.is_multiple_of(8) && from < end && count < MOST {
        let part = STACK_PART.min((end - from) as usize);
        let part = &mut place[count..][..part / size_of::<u64>()];
        // The next page may not be there, and then nothing above is needed.
        if !Arch::copy_from_user(part.as_flattened_mut(), from) {
            break;
        }
        count = MOST.min(count + words.keep(&mut seen, from, part));
        from += STACK_PART as u64;
    }
    code.put_stack(thread, seen);
    bytes.truncate(words_at + count * size_of::<u64>());
    put_caller(&mut bytes[at..], registers, spent_ns, [mappings, 0, count]);
    bytes.len() - at
}

/// Writes the TraceCaller of `registers` at the start of `place`, which is
/// all zero there: with what the trace cost so far, and how many mappings,
/// bytes of the stack and words of it follow.
fn put_caller(place: &mut [u8], registers: [u64; 3], spent_ns: u64, follow: [usize; 3]) {
    let mut set = |offset: usize, value: &[u8]| {
        place[offset..offset + value.len()].copy_from_slice(value);
    };
    let [pc, sp, fp] = registers;
    let [mappings, stack, words] = follow.map(|count| (count as u32).to_le_bytes());
    set(TraceCaller::OFFSET_PC, &pc.to_le_bytes());
    set(TraceCaller::OFFSET_SP, &sp.to_le_bytes());
    set(TraceCaller::OFFSET_FP, &fp.to_le_bytes());
    set(TraceCaller::OFFSET_SPENT_NS, &spent_ns.to_le_bytes());
    set(TraceCaller::OFFSET_MAPPINGS, &mappings);
    set(TraceCaller::OFFSET_STACK_LEN, &stack);
    set(TraceCaller::OFFSET_WORDS, &words);
}

/// Adds zeros to `bytes`, whose room is a multiple of 8 bytes, up to the
/// next multiple.
fn pad(bytes: &mut alloc::vec::Vec<u8, Kmalloc>) {
    zeros(bytes, bytes.len().next_multiple_of(8));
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
    // TRACE_RECORD_MAX bytes were reserved.
    let _ = radix_mm::bytes::extend(&mut bytes, data);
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
        if let Some(CallersOf::Calls(code)) = trace.callers_of(process) {
            code.moved.store(true, Ordering::Relaxed);
        }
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
