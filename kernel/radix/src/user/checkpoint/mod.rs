// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Checkpoint and restore of processes and threads (ADR 0954):
//! radix-process(2)'s `save`, `save_thread`, `restore` and
//! `restore_thread`, and `slots_used` on a process other than the
//! caller's, on the processes of a frozen, settled domain.
//!
//! A record is written into a buffer found before any lock is taken, by
//! the `save` of each kind of state beside it (the process object, its
//! POSIX state and tree, its Linux side, its credentials, a thread's
//! signals, Linux words, seccomp and scheduling), then copied to the
//! caller. Numbers are those of the container's number space. A restore
//! reads the whole record first (radix-checkpoint checks each value on
//! its own), then sets each part as the call that sets it on a running
//! process checks it, against what the process may have: its user map,
//! the limits it was started with, the processor.
//!
//! A restored thread is held, as its domain is frozen; its first way to
//! user mode is a system call's return path (`Start::Restored`), so that
//! it takes its pending signals, then runs again the call a settle ended,
//! then goes on at its record's registers.

mod files;
pub mod token;

pub use files::{copy_out, describe, restore as restore_file};

use alloc::vec::Vec;

use radix_abi::checkpoint::{CheckpointRefusal, RecordKind};
use radix_abi::endpoint::NO_SLOT;
use radix_abi::errors::Kernel;
use radix_abi::process;
use radix_abi::signal::{SIGCHLD, SIGKILL};
use radix_cap::Rights;
use radix_checkpoint::check::REGISTERS;
use radix_checkpoint::process::{Leader, ProcessRecord};
use radix_checkpoint::thread::ThreadRecord;
use radix_checkpoint::{MAX, RecordError, Writer, tags};
use radix_hal::{ExtendedError, UserMode};
use radix_linux::credentials::CAP_SYS_ADMIN;
use radix_mm::{Flags, HEAP, Kmalloc};
use radix_posix::signal::bit;
use radix_posix::status::Ended;
use radix_sched::CpuSet;

use super::linux::seccomp::{Filters, WaitingFilters, restore_filters};
use super::methods::{Answer, answer};
use super::numbers::{self, NumbersRef};
use super::objects::{self, Found, Object};
use super::posix::{self, priority::Scheduling, timer};
use super::process::{ProcessObject, ProcessRef, Start};
use super::{Result, UserRef, cap_error, credentials, error};
use crate::Arch;
use crate::sched::{self, Name, Run, ThreadRef};

/// The most bytes of a seccomp program `restore`'s base filter takes.
const BASE_MAX: u64 = (radix_bpf::MAX_INSTRUCTIONS * radix_bpf::INSTRUCTION) as u64;

/// invalid_argument with the tag of the field a record is wrong in.
fn invalid(why: RecordError) -> radix_abi::Status {
    Kernel::InvalidArgument.status(why.tag())
}

/// A zeroed buffer for a record, found before any lock is taken.
fn buffer(len: usize) -> Result<Vec<u8, Kmalloc>> {
    let mut buf = Vec::new_in(HEAP.with(Flags::MAY_SLEEP));
    buf.try_reserve_exact(len).map_err(|_| error(Kernel::NoMemory))?;
    for _ in 0..len {
        // Room was reserved above.
        let _ = buf.push_within_capacity(0u8);
    }
    Ok(buf)
}

/// Checks that `process`'s domain is frozen and its threads settled
/// (`hold::has_settled`), as a save needs: invalid_argument otherwise.
/// A settled thread's user registers are all of its state, but for a
/// vfork parent's, which `refusal` turns away first.
fn check_settled(process: &ProcessObject) -> Result<()> {
    let frozen = process.account().domain().frozen().1;
    let mut all = true;
    process.with_threads(&mut |threads| {
        all = threads.iter().all(|thread| super::hold::has_settled(thread));
    });
    if frozen && all { Ok(()) } else { Err(error(Kernel::InvalidArgument)) }
}

/// SLOTS_USED on `target`, a process other than the caller's, which
/// `found` holds: which of its slots hold capabilities, as a checkpoint
/// reads its descriptors. Only with the read right as well as control
/// (missing_rights otherwise, before the domain is looked at), and as
/// `save`, on a process of a frozen, settled domain: invalid_argument
/// otherwise, so that no one reads what a running process holds.
pub fn slots_used(
    found: &Found,
    target: &ProcessRef,
    label: u32,
    args: &[u64; 8],
) -> Result<Answer> {
    found.cap.check(radix_cap::ObjectKind::Process, Rights::READ).map_err(cap_error)?;
    check_settled(target)?;
    posix::slots_used(target, label, args)
}

/// Why the kernel will not checkpoint `process`, if it will not: a traced
/// process, a vfork parent waiting for its child, a process whose number
/// space is inside the container's, or one in another user map than the
/// container's process 1.
fn refusal(process: &ProcessObject, space: &NumbersRef) -> CheckpointRefusal {
    if process.traced() {
        return CheckpointRefusal::Traced;
    }
    let mut waits = false;
    process.with_threads(&mut |threads| {
        waits = threads.iter().any(|thread| thread.run() == Run::Blocked(super::linux::VFORK));
    });
    if waits {
        return CheckpointRefusal::VforkParent;
    }
    let domain = process.account().domain();
    let in_domain = |machine: u64| {
        objects::process_by_number(machine).is_some_and(|p| p.account().domain().is_within(domain))
    };
    let inner = space.parent().is_some_and(|parent| in_domain(parent.first()));
    if inner || process.children_numbers().is_some() {
        return CheckpointRefusal::InnerNumberSpace;
    }
    let map = |process: &ProcessObject| {
        process.credentials().inside.as_ref().map(|inside| inside.map.clone())
    };
    let first = objects::process_by_number(space.first());
    let foreign = match (map(process), first.as_deref().map(map)) {
        (Some(mine), Some(Some(first))) => !alloc::sync::Arc::ptr_eq(&mine, &first),
        (None, Some(None)) | (_, None) => false,
        (Some(_), Some(None)) | (None, Some(Some(_))) => true,
    };
    if foreign {
        return CheckpointRefusal::ForeignCredentials;
    }
    CheckpointRefusal::None
}

/// Copies `record` to the caller's buffer at `address`, `len` bytes, if
/// it fits, and answers its size and no refusal.
fn hand_out(label: u32, record: &[u8], address: u64, len: u64) -> Result<Answer> {
    let size = record.len() as u64;
    if size <= len
        && (!radix_ipc::range::user_bytes(address, size) || !Arch::copy_to_user(address, record))
    {
        return Err(error(Kernel::BadAddress));
    }
    let results = process::SaveResults { size, refused: CheckpointRefusal::None };
    answer(label, process::SaveResults::WORDS, results.encode())
}

/// Answers a refusal: no record.
fn refused(label: u32, why: CheckpointRefusal) -> Result<Answer> {
    let results = process::SaveResults { size: 0, refused: why };
    answer(label, process::SaveResults::WORDS, results.encode())
}

/// SAVE: writes `target`'s record.
pub fn save(target: &ProcessRef, label: u32, args: &[u64; 8]) -> Result<Answer> {
    let a = process::SaveArgs::decode(args)?;
    let space = target.numbers().ok_or(error(Kernel::InvalidArgument))?;
    let why = refusal(target, &space);
    if why != CheckpointRefusal::None {
        return refused(label, why);
    }
    check_settled(target)?;
    let mut buf = buffer(MAX)?;
    let clocks = timer::clocks(target);
    let filters = Filters::of(target).ok_or(error(Kernel::NoMemory))?;
    let image = target.posix.lock().image.clone();
    let terminal = crate::fs::tty::controlling(target);
    let mut writer = Writer::new(&mut buf, RecordKind::Process);
    posix::save_tree(target, &space, &mut writer)?;
    target.save(&mut writer);
    if let Some((path, false)) = image.as_deref().and_then(crate::fs::Opened::path)
        && path.first() == Some(&b'/')
    {
        writer.bytes(tags::process::IMAGE, path);
    }
    if let Some(tty) = terminal {
        writer.u64(tags::process::TERMINAL, token::token(token::Named::Terminal, tty.id()));
    }
    target.linux.save(&mut writer);
    credentials::save(target, &mut writer);
    target.posix.lock().save(target, &clocks, &mut writer);
    filters.save(&mut writer);
    let len = writer.finish().map_err(|_| error(Kernel::NoMemory))?;
    hand_out(label, &buf[..len], a.record.address, a.record.len)
}

/// The registers `thread`, `user`'s, goes on with: those it left at the
/// top of its kernel stack as it parked, or those it starts with.
fn registers_of(
    thread: &ThreadRef,
    user: &super::UserThread,
) -> Option<<Arch as UserMode>::UserRegisters> {
    if thread.run() != Run::New {
        return thread.parked_registers();
    }
    match user.start {
        Start::Fresh([entry, stack, arg]) => Arch::fresh_registers(entry, stack, arg),
        Start::Registers(regs) | Start::Restored(regs, _) => Some(regs),
    }
}

/// SAVE_THREAD: writes the record of `target`'s thread `index`.
pub fn save_thread(target: &ProcessRef, label: u32, args: &[u64; 8]) -> Result<Answer> {
    let a = process::SaveThreadArgs::decode(args)?;
    let space = target.numbers().ok_or(error(Kernel::InvalidArgument))?;
    let why = refusal(target, &space);
    if why != CheckpointRefusal::None {
        return refused(label, why);
    }
    check_settled(target)?;
    let mut thread = None;
    target.with_threads(&mut |threads| thread = threads.get(a.index as usize).cloned());
    let thread = thread.ok_or(error(Kernel::OutOfRange))?;
    let user = thread.user().ok_or(error(Kernel::InvalidArgument))?.clone();
    let mut buf = buffer(MAX)?;
    let mut image = buffer(Arch::extended_image_size())?;
    let filters = Filters::of(target).ok_or(error(Kernel::NoMemory))?;
    let regs = registers_of(&thread, &user).ok_or(error(Kernel::InvalidArgument))?;
    let mut words = [0u64; REGISTERS];
    if Arch::registers_to_words(&regs, &mut words) != REGISTERS {
        return Err(error(Kernel::NotSupported));
    }
    let image_len = thread.extended_image(&mut image);
    let scheduling = *user.scheduling.lock();
    let offsets = target.clock_offsets();
    let mut writer = Writer::new(&mut buf, RecordKind::Thread);
    writer.u64(
        tags::thread::NUMBER,
        u64::from(user.local.load(core::sync::atomic::Ordering::Acquire)),
    );
    writer.bytes(tags::thread::NAME, thread.name().as_str().as_bytes());
    writer.words(tags::thread::REGISTERS, &words);
    if image_len != 0 {
        let components = Arch::extended_components().to_le_bytes();
        let parts = [&components[..], &image[..image_len]];
        writer.parts(tags::thread::EXTENDED, 8 + image_len, parts.into_iter());
    }
    user.signals.lock().save(&offsets, &mut writer);
    user.linux.save(&mut writer);
    if !user.linux.seccomp.save(&filters, &mut writer) {
        return Err(error(Kernel::Busy));
    }
    scheduling.save(&mut writer);
    writer.words(tags::thread::AFFINITY, &thread.requested_cpus().words());
    let len = writer.finish().map_err(|_| error(Kernel::NoMemory))?;
    // What was read must still be what it parked with.
    check_settled(target)?;
    hand_out(label, &buf[..len], a.record.address, a.record.len)
}

/// Copies the caller's `len` bytes at `address`, at most `most`, into a
/// buffer.
fn copied_in(address: u64, len: u64, most: u64) -> Result<Vec<u8, Kmalloc>> {
    if len > most {
        return Err(error(Kernel::InvalidArgument));
    }
    // At most a record's size.
    let mut buf = buffer(len as usize)?;
    if !radix_ipc::range::user_bytes(address, len) || !Arch::copy_from_user(&mut buf, address) {
        return Err(error(Kernel::BadAddress));
    }
    Ok(buf)
}

/// The machine number of process group or session `local` of a restored
/// process: `outside`, the caller's own, for 0, which names one outside
/// `space`; its own for its own number; the process's or the held one
/// that has it in `space`; or one held for it until its leader is
/// restored. A thread's number names no group, and an `outside` in the
/// space would not read as 0 again (invalid_argument, [`Leader::of`]).
fn group_or_session(space: &NumbersRef, local: u32, own: (u32, u64), outside: u64) -> Result<u64> {
    let local = match Leader::of(local, own.0, space.local(outside).is_some()).map_err(invalid)? {
        Leader::Outside => return Ok(outside),
        Leader::Own => return Ok(own.1),
        Leader::Number(local) => local,
    };
    if let Some(machine) = space.leader(local) {
        return Ok(machine);
    }
    if space.machine(u64::from(local)).is_some() {
        return Err(Kernel::InvalidArgument.status(tags::process::NUMBERS));
    }
    let machine = sched::take_number();
    space.set_aside(None)?.claim(local, machine, false, true)?;
    Ok(machine)
}

/// RESTORE: makes `target`, made in a frozen domain and not started, the
/// process its record describes.
pub fn restore(user: &UserRef, target: &ProcessRef, label: u32, args: &[u64; 8]) -> Result<Answer> {
    let a = process::RestoreArgs::decode(args)?;
    let bytes = copied_in(a.record.address, a.record.len, MAX as u64)?;
    let base = copied_in(a.base_filter.address, a.base_filter.len, BASE_MAX)?;
    let record = ProcessRecord::read(&bytes).map_err(invalid)?;
    if !target.not_started() || target.thread_count() != 0 {
        return Err(error(Kernel::Busy));
    }
    if !target.account().domain().frozen().1 {
        return Err(error(Kernel::InvalidArgument));
    }
    let space = numbers::space_at(user, a.numbers, Rights::CONTROL)?;
    let (_, Object::Process(parent)) =
        objects::lookup(user.cspace, a.parent, radix_cap::ObjectKind::Process, Rights::CONTROL)?
    else {
        return Err(error(Kernel::Gone));
    };
    let own = ProcessRef::ptr_eq(&parent, &user.process);
    if !own && !posix::same_domain(&parent, target) {
        return Err(error(Kernel::InvalidArgument));
    }
    // Its parent's number in the space, 0 for one outside it.
    let parent_local = space.local(parent.number()).unwrap_or(0);
    if parent_local != record.numbers.parent {
        return Err(Kernel::InvalidArgument.status(tags::process::NUMBERS));
    }
    // The number held for its group or session until now is its own:
    // the join takes the held number's place, so that the members restored
    // before it keep their group's number if the join fails. The held
    // numbers in the spaces above go once the tree names it in their
    // place (`posix::restore_tree`).
    let held = space.held(record.numbers.pid);
    target.join_numbers_at(&space, record.numbers.pid)?;
    let me = (record.numbers.pid, target.number());
    // A group or session outside the space is the one the container's
    // process 1 was started in, its keeper's, as a fork leaves a child in
    // its parent's: the caller's own, whatever the restored process's
    // parent in the space has joined since.
    let (_, outside_group, outside_session) = posix::ids_of(&user.process)?;
    let group = group_or_session(&space, record.numbers.group, me, outside_group)?;
    let session = group_or_session(&space, record.numbers.session, me, outside_session)?;
    // As its keeper gave it to the process, before the record's narrows it.
    let admin = target
        .credentials()
        .inside
        .as_ref()
        .is_some_and(|inside| inside.credentials.bounding & (1 << CAP_SYS_ADMIN) != 0);
    if let Some(block) = record.credentials {
        credentials::load(target, block)?;
    }
    target.load(&record)?;
    target.linux.load(&record);
    {
        let mut posix = target.posix.lock();
        posix.load(&record)?;
        target.set_file_size_limit(posix.limits.get(process::LimitKind::FileSize).current);
    }
    if !record.directory.is_empty() && !posix::set_directory(target, record.directory) {
        return Err(error(Kernel::NoMemory));
    }
    // The controlling terminal comes back with the terminal's own record
    // (`files::restore`), which names its session.
    if record.image.first() == Some(&b'/') && !posix::set_image(target, record.image) {
        return Err(error(Kernel::NoMemory));
    }
    let filters = restore_filters(&record, &base, admin)?;
    let waiting = WaitingFilters::Restored(filters);
    let replaced = core::mem::replace(&mut *target.linux.waiting_filters.lock(), waiting);
    drop(replaced);
    posix::restore_tree(target, &parent, &record, (group, session), held)?;
    if let Some(held) = held {
        space.let_go_held(held);
    }
    if record.stopped.is_some() {
        target.stopped.store(true, core::sync::atomic::Ordering::Release);
    }
    timer::load(target, &record)?;
    if let Some(ending) = record.ended {
        end(target, &parent, ending.ended, ending.times);
    }
    answer(label, 0, [0; 8])
}

/// Makes `target`, restored, a zombie that ended as `ended`, having used
/// `times`, for `parent` to wait for. Its end does not send `parent` a
/// SIGCHLD its record did not have pending: that one was taken before the
/// checkpoint.
fn end(target: &ProcessRef, parent: &ProcessRef, ended: Ended, times: (u64, u64)) {
    let had = parent.posix.lock().pending.set() & bit(SIGCHLD) != 0;
    let code = {
        let mut posix = target.posix.lock();
        // A zombie has no CPU time of its own after a restore: its
        // children's is where its parent reads it from.
        posix.children_ns = times;
        match ended {
            Ended::Exited(code) => code,
            Ended::Killed(signal) => {
                posix.ended_by = Some(signal);
                if signal == SIGKILL { process::EXIT_STOPPED } else { process::EXIT_FAULT }
            }
        }
    };
    target.exit(code);
    if !had {
        parent.posix.lock().pending.discard(bit(SIGCHLD));
    }
}

/// Maps an extended state the processor cannot take to the call's error.
fn extended_error(why: ExtendedError) -> radix_abi::Status {
    match why {
        ExtendedError::NotSupported => error(Kernel::NotSupported),
        ExtendedError::Invalid => Kernel::InvalidArgument.status(tags::thread::EXTENDED),
    }
}

/// RESTORE_THREAD: makes a thread of `target`, which `restore` made, from
/// its record.
pub fn restore_thread(target: &ProcessRef, label: u32, args: &[u64; 8]) -> Result<Answer> {
    let a = process::RestoreThreadArgs::decode(args)?;
    let bytes = copied_in(a.record.address, a.record.len, MAX as u64)?;
    let record = ThreadRecord::read(&bytes).map_err(invalid)?;
    if !target.account().domain().frozen().1 || target.numbers().is_none() {
        return Err(error(Kernel::InvalidArgument));
    }
    let regs = Arch::registers_from_words(&record.registers).ok_or(error(Kernel::NotSupported))?;
    // Onto another build of the vDSO, only its table is the same code:
    // a thread inside the old one elsewhere, or with a handler's frame
    // that returns there, cannot go on (ADR 0955).
    let space = target.space().ok_or(error(Kernel::Gone))?;
    let resumes_at = Arch::frame_registers(&regs)[0];
    if !crate::user::vdso::may_resume_at(&space, resumes_at)
        || (space.vdso_moved().is_some() && record.vdso_frames != 0)
    {
        return Err(Kernel::NotSupported.status(1));
    }
    // A vDSO the keeper mapped after the process joined its number space
    // reads that space's clocks from here on (ADR 0956).
    crate::user::vdso::set_offsets(&space, target.numbers().as_ref())?;
    let name = core::str::from_utf8(record.name).map_err(|_| error(Kernel::InvalidArgument))?;
    let limits = *target.posix.lock().limits;
    let scheduling = match &record.scheduling {
        Some(saved) => Scheduling::load(*saved, &limits)?,
        None => Scheduling::DEFAULT,
    };
    let cpus = record.affinity().map(|words| {
        let mut cpus = CpuSet::EMPTY;
        for (at, word) in words.enumerate() {
            for bit in (0..64).filter(|bit| word & (1 << bit) != 0) {
                cpus.insert(at * 64 + bit);
            }
        }
        cpus
    });
    let offsets = target.clock_offsets();
    let restored = target.linux.waiting_filters.lock();
    // The filters of a process `restore` made, until one of its threads
    // runs (`restore_over`): no other process takes a thread from a record.
    let WaitingFilters::Restored(filters) = &*restored else {
        return Err(Kernel::InvalidArgument.status(tags::thread::SECCOMP));
    };
    let mut prepare = |thread: &ThreadRef| -> Result<()> {
        let user = thread.user().ok_or(error(Kernel::Gone))?;
        thread.set_thread_pointer(Arch::thread_pointer(&regs));
        if let Some((_, image)) = record.extended {
            thread.set_extended_image(image).map_err(extended_error)?;
        }
        user.signals.lock().load(&record, &offsets)?;
        user.linux.load(&record);
        user.linux.seccomp.load(&record.seccomp, filters)?;
        *user.scheduling.lock() = scheduling;
        sched::set_policy(thread, scheduling.policy())
            .map_err(|_| Kernel::InvalidArgument.status(tags::thread::SCHEDULING))?;
        if let Some(cpus) = cpus
            && !cpus.is_empty()
        {
            // It fails when the domain has none of those CPUs, on a machine
            // with fewer: the thread then runs on any its domain has, as one
            // whose domain loses the CPUs it asked for does (ADR 0942).
            let _ = sched::set_affinity(thread, cpus);
        }
        thread.set_name(Name::new(name));
        // Its way back looks for signals and the call to run again.
        thread.set_signalled(true);
        Ok(())
    };
    let start = Start::Restored(regs, record.number);
    let thread =
        ProcessObject::start(target, start, NO_SLOT, None, None, record.mask, &mut prepare)?;
    drop(restored);
    timer::thread_restored(target, record.number, thread.id());
    let results = process::RestoreThreadResults { number: u64::from(record.number) };
    answer(label, process::RestoreThreadResults::WORDS, results.encode())
}

/// Ends the restore of `process` as a thread `restore_thread` made for it
/// leaves its hold to run: its record's filters go, so that a thread made
/// after takes none of them, whatever a keeper restores into it later.
pub fn restore_over(process: &ProcessObject) {
    process.linux.forget_filters();
}
