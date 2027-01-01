// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Signals (Phase 8, radix-signal(2)): sending them, and delivering them
//! on a thread's way back to user mode.
//!
//! Sending ([`send_process`], [`send_thread`]) does what the signal does at
//! once (SIGCONT continues a stopped process, SIGKILL and a signal whose
//! default ends the process end it), then makes it pending, for the
//! process or for one thread, and picks a thread that does not block it:
//! that thread is marked `signalled` and woken, so that a wait it is in
//! ends as interrupted, or if it runs on another CPU, that CPU is
//! interrupted (`sched::interrupt`), so that a thread spinning in user
//! mode takes it at once. On its way back to user mode ([`deliver`], from
//! `on_return`) the thread takes its signals one at a time: a stop stops
//! the whole process (each of its threads waits in [`deliver`] until
//! SIGCONT), a handler gets a frame on the thread's stack
//! (`UserMode::push_signal_frame`), and a system call the signal
//! interrupted runs again if it may ([`Restart`]).
//!
//! A thread's `signalled` flag is set and cleared with its process's POSIX
//! state and the thread's signals both locked, so a signal sent while the
//! thread decides it has nothing to do is never missed.
//!
//! Spark, whose end stops the kernel, takes only the signals it has a
//! handler for, as Linux's init does: the others, SIGKILL and SIGSTOP
//! included, pass it by ([`spared`]). A fault it has no handler for still
//! ends it.

use core::sync::atomic::Ordering;
use radix_abi::Status;
use radix_abi::errors::File as FileError;
use radix_abi::errors::Kernel;
use radix_abi::process::{self, ClockKind};
use radix_abi::signal::{
    ActionFlags, MaskHow, SIGBUS, SIGCHLD, SIGCONT, SIGFPE, SIGILL, SIGKILL, SIGNALS, SIGSEGV,
    SIGSTOP, SIGTRAP, SIGTTIN, SignalInfo, StackFlags,
};
use radix_abi::trace::TraceSignal;
use radix_checkpoint::thread::{self as checkpoint, ThreadRecord};
use radix_checkpoint::{Signal, Writer, tags};
use radix_hal::{CpuLocal, SignalFrame, SyscallRegs, UserFault, UserFaultKind, UserMode};
use radix_klog::warn;
use radix_posix::clocks::ClockOffsets;
use radix_posix::signal::{
    self as rules, Action, ActionError, Disposition, Info, UNBLOCKABLE, bit,
};
use radix_posix::status;

use super::{
    PendingSignals, PosixState, children_changed, new_pending, signal_key, stop_key, timer,
    with_tree,
};
use crate::Arch;
use crate::fs::trace;
use crate::sched::{self, ThreadRef, wait};
use crate::user::methods::{Answer, answer};
use crate::user::process::{Ending, ProcessObject, ProcessRef};
use crate::user::{EXIT_FAULT, EXIT_STOPPED, Result, UserRef, UserThread, error, exit_current};

/// The wait a thread stopped for job control shows. It is marked as parked
/// meanwhile, which settle (ADR 0953) counts as settled: the thread is on
/// its way back to user mode.
const STOPPED: &str = "stopped";

/// A thread's own signal state.
pub struct ThreadSignals {
    /// The signals it blocks.
    pub mask: u64,
    /// The signals sent to it alone.
    pub pending: PendingSignals,
    /// Its alternate signal stack: lowest address, size and StackFlags.
    pub stack: (u64, u64, u32),
    /// The mask to put back once the handler of the signal that ends a
    /// `signal_suspend` or masked `poll` has run.
    pub saved_mask: Option<u64>,
    /// The system call a signal interrupted, as it was made, and when it
    /// may run again.
    pub restart: Option<(SyscallRegs, Restart)>,
    /// The end that the relative wait of `restart` keeps for when it runs
    /// again ([`relative_deadline`]). Dropped when a handler runs, which
    /// makes that call fail with EINTR.
    pub kept: Option<Kept>,
    /// What a fault that raised a signal for it left: the signal, the
    /// vector, the error code and the address.
    pub trap: Option<(u32, u64, u64, u64)>,
    /// How many of its signal frames were pushed while it was in the vDSO
    /// and have not been returned from: a restore onto another build of
    /// the vDSO is refused while there are any (ADR 0955). A handler that
    /// leaves its frame by `longjmp` leaves the count high, which only
    /// refuses such a move.
    pub vdso_frames: u32,
}

impl ThreadSignals {
    /// A thread's signal state, with `mask` blocked: the mask of the
    /// thread that made it. `None` if there is no memory for it.
    pub fn new(mask: u64) -> Option<ThreadSignals> {
        Some(ThreadSignals {
            mask: mask & !UNBLOCKABLE,
            pending: new_pending()?,
            stack: (0, 0, StackFlags::DISABLED.0),
            saved_mask: None,
            restart: None,
            kept: None,
            trap: None,
            vdso_frames: 0,
        })
    }
}

impl ThreadSignals {
    /// Writes its part of a thread's checkpoint record: its masks, the
    /// signals pending for it alone, its alternate stack, the call it runs
    /// again and the end that call keeps, on CLOCK_MONOTONIC as its
    /// process reads it through `offsets`, and a fault's signal it has yet
    /// to take.
    pub fn save(&self, offsets: &ClockOffsets, writer: &mut Writer<'_>) {
        let ThreadSignals { mask, pending, stack, saved_mask, restart, kept, trap, vdso_frames } =
            self;
        checkpoint::write_masks(writer, *mask, *saved_mask);
        if *vdso_frames != 0 {
            writer.u32(tags::thread::VDSO_FRAMES, *vdso_frames);
        }
        save_pending(pending, writer, tags::thread::PENDING);
        let &(base, size, flags) = stack;
        writer.words(tags::thread::STACK, &[base, size, u64::from(flags)]);
        // A call that never runs again has failed with EINTR already.
        if let Some((regs, kind @ (Restart::Always | Restart::NoHandler))) = restart {
            let SyscallRegs { number, args } = *regs;
            let mut call = [0u64; 11];
            call[0] = number;
            call[1..].copy_from_slice(&args);
            let restart = checkpoint::Restart { call, no_handler: *kind == Restart::NoHandler };
            checkpoint::write_restart(writer, &restart);
        }
        if let (Some((_, Restart::NoHandler)), Some(Kept { asked_ns, deadline })) = (restart, kept)
        {
            let monotonic_ns = offsets.to_process(ClockKind::Monotonic, *deadline);
            checkpoint::Deadline { asked_ns: *asked_ns, monotonic_ns }.write(writer);
        }
        if let &Some((signal, vector, error, address)) = trap {
            checkpoint::write_trap(writer, &checkpoint::Trap { signal, vector, error, address });
        }
    }

    /// Takes a thread record's part, which the record checked: for a
    /// thread that has not run yet, whose signals are as `new` makes them,
    /// in a process whose clocks `offsets` moves.
    ///
    /// # Errors
    ///
    /// As [`load_pending`].
    pub fn load(&mut self, record: &ThreadRecord<'_>, offsets: &ClockOffsets) -> Result<()> {
        let ThreadSignals { mask, pending, stack, saved_mask, restart, kept, trap, vdso_frames } =
            self;
        *mask = record.mask;
        *vdso_frames = record.vdso_frames;
        *saved_mask = record.saved_mask;
        *stack = record.stack;
        *restart = record.restart.map(|restart| {
            let checkpoint::Restart { call, no_handler } = restart;
            let mut args = [0u64; 10];
            args.copy_from_slice(&call[1..]);
            let kind = if no_handler { Restart::NoHandler } else { Restart::Always };
            (SyscallRegs { number: call[0], args }, kind)
        });
        *kept = record.deadline.map(|checkpoint::Deadline { asked_ns, monotonic_ns }| Kept {
            asked_ns,
            deadline: offsets.from_process(ClockKind::Monotonic, monotonic_ns),
        });
        *trap = record.trap.map(|checkpoint::Trap { signal, vector, error, address }| {
            (signal, vector, error, address)
        });
        load_pending(pending, record.pending())
    }
}

/// Writes the signals of `pending` as entries of `tag`, in an order that
/// makes the same set again ([`radix_posix::signal::Pending::each`]).
pub fn save_pending(pending: &PendingSignals, writer: &mut Writer<'_>, tag: u32) {
    for (number, info) in pending.each() {
        Signal { number, info }.write(writer, tag);
    }
}

/// Adds `signals`, a record's, to `pending`.
///
/// # Errors
///
/// invalid_argument for a standard signal twice; no_memory for a
/// real-time one past the queue or the memory it takes.
pub fn load_pending(
    pending: &mut PendingSignals,
    signals: impl Iterator<Item = Signal>,
) -> Result<()> {
    for Signal { number, info } in signals {
        if !pending.add(number, info) {
            let twice = pending.set() & bit(number) != 0 && bit(number) & rules::REAL_TIME == 0;
            return Err(error(if twice { Kernel::InvalidArgument } else { Kernel::NoMemory }));
        }
    }
    Ok(())
}

/// When a system call a signal interrupted runs again, as Linux's
/// ERESTARTSYS, ERESTARTNOHAND and EINTR: the detail of its `interrupted`
/// status.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Restart {
    /// Unless a handler without RESTART runs.
    Always = 0,
    /// Only if no handler runs (a stop and a continue, an ignored signal).
    NoHandler = 1,
    /// Never: the call fails with interrupted.
    Never = 2,
}

/// The status of a call a signal interrupted, which runs again as
/// `restart` says.
pub fn interrupted(restart: Restart) -> Status {
    Kernel::Interrupted.status(restart as u32)
}

/// The end that a relative wait keeps when a signal interrupts it and its
/// call is to run again if no handler runs, as Linux's calls that answer
/// ERESTART_RESTARTBLOCK keep theirs (`nanosleep`, `poll`, a `futex` wait
/// with a timeout): the call that runs again waits until that end, as
/// Linux's `restart_syscall` does, so that a stop and a continue, or a
/// checkpoint and a restore, do not start the wait over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Kept {
    /// The nanoseconds the call asked to wait.
    pub asked_ns: u64,
    /// Where the wait ends, on the kernel's clock.
    pub deadline: u64,
}

/// Where a relative wait of `asked_ns` by `user`'s thread, the running
/// one, ends on the kernel's clock: `asked_ns` from now, or, for the call
/// that runs again after a signal interrupted it ([`keep_deadline`]),
/// which asks the same time, the end that call kept. A kept end never
/// makes the wait longer than one from now, so one left by a call that
/// ran again and failed before its wait can only cut short a later wait
/// that asks the same time. A wait takes the kept end before anything
/// it does can end it, so that it goes with the call that runs again.
pub fn relative_deadline(user: &UserThread, asked_ns: u64) -> u64 {
    let fresh = sched::now_ns().saturating_add(asked_ns);
    match user.signals.lock().kept.take() {
        Some(kept) if kept.asked_ns == asked_ns => kept.deadline.min(fresh),
        _ => fresh,
    }
}

/// Keeps `deadline`, the end of a relative wait of `asked_ns` that
/// failed with `status`, for the call that runs it again
/// ([`relative_deadline`]), if a signal interrupted it and no handler is to
/// run first.
pub fn keep_deadline(user: &UserThread, asked_ns: u64, deadline: u64, status: Status) {
    if status == interrupted(Restart::NoHandler) {
        user.signals.lock().kept = Some(Kept { asked_ns, deadline });
    }
}

/// The system call `number` with `args`, made by `user`'s thread, failed
/// with `status`: if a signal interrupted it, it is kept to run again
/// once the signal has been dealt with on the way back.
pub fn call_failed(
    me: &ThreadRef,
    user: &UserThread,
    number: u64,
    args: &[u64; 10],
    status: Status,
) {
    let interrupted = Kernel::Interrupted.status(0);
    if status.domain() != interrupted.domain() || status.code() != interrupted.code() {
        return;
    }
    let restart = match status.detail() {
        0 => Restart::Always,
        1 => Restart::NoHandler,
        _ => return,
    };
    user.signals.lock().restart = Some((SyscallRegs { number, args: *args }, restart));
    // So that the way back looks, even if another thread took the signal.
    me.set_signalled(true);
}

/// Whether `user`'s thread has something to do on its way back: with its
/// process's POSIX state and its own signals locked.
fn has_work(posix: &PosixState, signals: &ThreadSignals) -> bool {
    posix.stopped.is_some()
        || (signals.pending.set() | posix.pending.set()) & !signals.mask != 0
        || signals.restart.is_some()
}

/// Marks `thread` as having something to do on its way back, and wakes
/// it, or interrupts the CPU it runs on (`sched::interrupt`). The running
/// thread, signalling itself outside an interrupt, is not between a
/// wait's look at `signalled` and its sleep, so its next wait sees the
/// mark: it needs no wake, whose two locked instructions are most of a
/// signal's cost to itself.
fn kick(thread: &ThreadRef) {
    thread.set_signalled(true);
    if thread.token() != sched::current_token() || Arch::interrupt_depth() != 0 {
        sched::interrupt(thread);
    }
}

/// Whether `process` is past taking signals.
fn ending(process: &ProcessObject) -> bool {
    process.is_ending()
}

/// Whether `signal`, whose action for `process` is `disposition`, passes
/// it by: Spark takes only the signals it handles, and so does a number
/// space's process 1, but for SIGSTOP, which `kill` lets reach it only
/// from outside its space (ADR 0631).
fn spared(process: &ProcessObject, disposition: Disposition, signal: u32) -> bool {
    !matches!(disposition, Disposition::Handle(_))
        && (process.is_vital() || (process.is_space_first() && signal != SIGSTOP))
}

/// `info` as `process` is to see it: its sender's number in `process`'s
/// number space, 0 for one outside it, when `process` is in one (ADR
/// 0631). The number is translated as the signal is queued, as Linux's
/// si_pid is. A POSIX timer's signal has no sender: its timer's number
/// is where the sender's would be, and stays.
fn seen_info(process: &ProcessObject, mut info: Info) -> Info {
    if process.in_space() && info.code != rules::SI_TIMER {
        info.pid = crate::user::numbers::seen_by(process, info.pid).unwrap_or(0);
    }
    info
}

/// Ends `process`, killed by `signal`: its threads stop, as for `exit`.
fn kill_process(process: &ProcessObject, signal: u32) {
    process.posix.lock().ended_by.get_or_insert(signal);
    let code = if rules::is_crash(signal) { EXIT_FAULT } else { EXIT_STOPPED };
    process.exit(code);
}

/// What became of a signal sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sent {
    /// It is pending with what it carries, or it ended the process.
    Queued,
    /// Nothing of it is pending: it is ignored, or the same standard
    /// signal was pending already, or the process is ending.
    Dropped,
    /// A real-time signal for which there was no room (QUEUE_MAX).
    Full,
}

/// What [`Pending::add`] answering `added` for `signal` means.
fn sent(signal: u32, added: bool) -> Sent {
    match (added, bit(signal) & rules::REAL_TIME != 0) {
        (true, _) => Sent::Queued,
        (false, true) => Sent::Full,
        (false, false) => Sent::Dropped,
    }
}

/// Sends `signal` (1 to SIGNALS) to `process`, from `info`.
pub fn send_process(process: &ProcessRef, signal: u32, info: Info) -> Sent {
    if signal == 0 || signal > SIGNALS || ending(process) {
        return Sent::Dropped;
    }
    if signal == SIGKILL {
        if process.is_vital() {
            return Sent::Dropped;
        }
        continue_process(process);
        kill_process(process, signal);
        return Sent::Queued;
    }
    let on = rules::on_send(signal);
    // A stop signal to a process group no shell can continue is dropped.
    if bit(signal) & rules::STOPPING != 0 && signal != SIGSTOP && orphaned(process) {
        return Sent::Dropped;
    }
    if on.resume {
        continue_process(process);
    }
    let mut fatal = false;
    let result;
    {
        let mut posix = process.posix.lock();
        if on.discard != 0 {
            posix.pending.discard(on.discard);
            process.for_each_thread(&mut |_, user| user.signals.lock().pending.discard(on.discard));
            timer::discarded(process, &mut posix, on.discard);
        }
        let disposition = posix.actions.disposition(signal);
        let ignored = posix.actions.ignores(signal) || spared(process, disposition, signal);
        // The thread to take it: the running one if it is the process's
        // and does not block it, as for a signal a program sends itself,
        // which needs neither the thread list nor a reference; otherwise
        // the first thread that does not block it.
        let running = sched::running();
        let me = running.as_deref().filter(|me| {
            me.user().is_some_and(|user| {
                ProcessRef::ptr_eq(&user.process, process)
                    && user.signals.lock().mask & bit(signal) == 0
            })
        });
        let mut other = None;
        if me.is_none() {
            process.for_each_thread(&mut |thread, user| {
                if other.is_none() && user.signals.lock().mask & bit(signal) == 0 {
                    other = Some(thread.clone());
                }
            });
        }
        let target = me.or(other.as_ref());
        // An ignored signal is dropped, unless every thread blocks it (its
        // action may change before it is taken).
        if ignored && target.is_some() {
            return Sent::Dropped;
        }
        if disposition == Disposition::Terminate && target.is_some() {
            // Nothing would run before it ends the process: end it now,
            // even if its threads are in waits a signal cannot cut short.
            fatal = true;
            result = Sent::Queued;
        } else {
            result = sent(signal, posix.pending.add(signal, seen_info(process, info)));
            if result == Sent::Queued
                && let Some(thread) = target
            {
                kick(thread);
            }
        }
    }
    if fatal {
        kill_process(process, signal);
        return result;
    }
    if result == Sent::Queued {
        signal_sent(process);
    }
    result
}

/// A signal was queued for `process` or one of its threads, or a signal
/// file's mask changed: its threads in `signal_wait` and in a signal file's
/// read look again, and so do the polls of its signal files. The count of
/// the waiters is read after the event moves, and a waiter counts itself
/// before it reads the events, each in the single order of sequentially
/// consistent operations, so either the sender sees the waiter or the
/// waiter sees the signal.
pub(crate) fn signal_sent(process: &ProcessObject) {
    process.signal_events.fetch_add(1, Ordering::SeqCst);
    if process.signal_waiters.load(Ordering::SeqCst) > 0 {
        wait::wake_all(signal_key(process));
    }
    process.polled.changed();
}

/// Takes the first signal of `set` pending for the running thread, whose
/// program side is `user`: one sent to the thread alone before one sent to
/// its process, and for a POSIX timer's signal with its overrun
/// ([`timer::taken`]). `signal_wait` and signal files (`fs::signal_file`)
/// take signals so.
pub fn take_pending(user: &UserThread, set: u64) -> Option<(u32, Info)> {
    let process = &user.process;
    let mut posix = process.posix.lock();
    let mut signals = user.signals.lock();
    let taken = signals.pending.take(set).or_else(|| posix.pending.take(set));
    if let Some(me) = sched::running() {
        me.set_signalled(has_work(&posix, &signals));
    }
    drop(signals);
    taken.map(|(signal, info)| (signal, timer::taken(process, &mut posix, signal, info)))
}

/// The signals of the running thread, whose program side is `user`, that
/// are pending, whether blocked or not: those sent to it and to its
/// process.
pub fn pending_set(user: &UserThread) -> u64 {
    let posix = user.process.posix.lock();
    let signals = user.signals.lock();
    signals.pending.set() | posix.pending.set()
}

/// Counts the running thread among its process's threads in
/// `signal_wait` while it lives.
pub(crate) struct Waiting<'a>(&'a ProcessObject);

impl<'a> Waiting<'a> {
    pub(crate) fn new(process: &'a ProcessObject) -> Waiting<'a> {
        process.signal_waiters.fetch_add(1, Ordering::SeqCst);
        Waiting(process)
    }
}

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        self.0.signal_waiters.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Sends `signal` to `thread`, `user`'s, alone: a fault's, `signal_thread`'s
/// or a timer's.
pub fn send_thread(thread: &ThreadRef, user: &UserThread, signal: u32, info: Info) -> Sent {
    let process = &user.process;
    if signal == 0 || signal > SIGNALS || ending(process) {
        return Sent::Dropped;
    }
    if signal == SIGKILL {
        if process.is_vital() {
            return Sent::Dropped;
        }
        continue_process(process);
        kill_process(process, signal);
        return Sent::Queued;
    }
    let on = rules::on_send(signal);
    if on.resume {
        continue_process(process);
    }
    // Before the locks: the process's number space is kept under its
    // state's lock, which comes before a thread's signals.
    let info = seen_info(process, info);
    let result = {
        let mut posix = process.posix.lock();
        let mut signals = user.signals.lock();
        signals.pending.discard(on.discard);
        let blocked = signals.mask & bit(signal) != 0;
        let disposition = posix.actions.disposition(signal);
        if (posix.actions.ignores(signal) || spared(process, disposition, signal)) && !blocked {
            drop(signals);
            timer::discarded(process, &mut posix, on.discard);
            return Sent::Dropped;
        }
        if disposition == Disposition::Terminate && !blocked {
            None
        } else {
            let result = sent(signal, signals.pending.add(signal, info));
            if result == Sent::Queued && !blocked {
                kick(thread);
            }
            drop(signals);
            timer::discarded(process, &mut posix, on.discard);
            Some(result)
        }
    };
    let Some(result) = result else {
        kill_process(process, signal);
        return Sent::Queued;
    };
    if result == Sent::Queued {
        signal_sent(process);
    }
    result
}

/// Raises `signal` for the running thread, as the kernel does for a
/// write to a pipe no end reads (SIGPIPE).
pub fn raise_current(signal: u32) {
    let Some(me) = sched::current() else { return };
    let Some(user) = me.user() else { return };
    let info = Info { code: rules::SI_USER, errno: 0, pid: user.process.number(), status: 0 };
    send_thread(&me, user, signal, info);
}

/// Job control on a terminal (radix-terminal(2)): `user`'s thread, of
/// background process group `group`, reads its controlling terminal
/// (`signal` SIGTTIN) or writes to it or changes it (SIGTTOU). If the
/// thread ignores or blocks the signal, a read fails with io and a write
/// or change goes ahead; if the process group is orphaned, or the process
/// confined, both fail with io; otherwise the process group gets the signal, and the call runs
/// again once it continues.
pub fn job_control(user: &UserThread, group: u64, signal: u32) -> core::result::Result<(), Status> {
    let (ignored, blocked) = {
        let posix = user.process.posix.lock();
        let blocked = user.signals.lock().mask & bit(signal) != 0;
        (posix.actions.ignores(signal), blocked)
    };
    if ignored || blocked {
        return if signal == SIGTTIN { Err(FileError::Io.status(0)) } else { Ok(()) };
    }
    // A confined process signals nobody else (ADR 1400), so it is told as
    // a process of an orphaned group is, which nobody would continue.
    if user.process.confinement().confined() || with_tree(|tree| tree.orphaned(group)) {
        return Err(FileError::Io.status(0));
    }
    send_group(group, signal, Info { code: rules::SI_KERNEL, errno: 0, pid: 0, status: 0 });
    Err(interrupted(Restart::Always))
}

/// Puts `mask` in place of the calling thread's signal mask for a wait
/// (`signal_suspend`, a masked `poll`): the old mask comes back once the
/// handler of the signal that ends the wait has run, or at
/// [`end_masked_wait`] if the wait ends otherwise.
pub fn begin_masked_wait(user: &UserThread, mask: u64) {
    let posix = user.process.posix.lock();
    let mut signals = user.signals.lock();
    if signals.saved_mask.is_none() {
        signals.saved_mask = Some(signals.mask);
    }
    signals.mask = mask & !UNBLOCKABLE;
    if let Some(me) = sched::running() {
        me.set_signalled(has_work(&posix, &signals));
    }
}

/// A wait [`begin_masked_wait`] began ended without a signal: the old
/// mask is back.
pub fn end_masked_wait(user: &UserThread) {
    let posix = user.process.posix.lock();
    let mut signals = user.signals.lock();
    if let Some(mask) = signals.saved_mask.take() {
        signals.mask = mask;
    }
    if let Some(me) = sched::running() {
        me.set_signalled(has_work(&posix, &signals));
    }
}

/// Sends `signal` to every process of process group `group`.
pub fn send_group(group: u64, signal: u32, info: Info) {
    let mut targets = alloc::vec::Vec::new_in(super::kmalloc());
    with_tree(|tree| {
        // Named by the group (pid 0) rather than by -group, which for group
        // 1 would be -1: every process.
        tree.targets(0, group, 0, &mut |member| {
            if !matches!(member.life, radix_posix::tree::Life::Zombie { .. })
                && targets.try_reserve(1).is_ok()
            {
                let _ = targets.push_within_capacity(member.handle.clone());
            }
        });
    });
    for target in &targets {
        send_process(target, signal, info);
    }
}

/// Whether `process`'s process group is orphaned.
fn orphaned(process: &ProcessObject) -> bool {
    with_tree(|tree| tree.get(process.number()).is_some_and(|me| tree.orphaned(me.group)))
}

/// Continues `process` if a signal stopped it: its threads go on, and its
/// parent hears of it.
fn continue_process(process: &ProcessObject) {
    let was = process.posix.lock().stopped.take();
    if was.is_none() {
        return;
    }
    process.stopped.store(false, Ordering::Release);
    wait::wake_all(stop_key(process));
    let parent = with_tree(|tree| {
        let parent = tree.continued(process.number())?;
        super::find(tree, parent)
    });
    if let Some(parent) = parent {
        let wants = !parent.posix.lock().actions.get(SIGCHLD).has(ActionFlags::NO_CHILD_STOP);
        if wants {
            let info = Info {
                code: rules::CLD_CONTINUED,
                errno: 0,
                pid: process.number(),
                status: u64::from(SIGCONT),
            };
            send_process(&parent, SIGCHLD, info);
        }
        children_changed(&parent);
    }
}

/// Stops `process` with `signal`, unless it is stopped already: each of
/// its threads stops on its way back, and its parent hears of it.
fn stop_process(process: &ProcessObject, signal: u32) {
    {
        let mut posix = process.posix.lock();
        if posix.stopped.is_some() {
            return;
        }
        posix.stopped = Some(signal);
        process.stopped.store(true, Ordering::Release);
        process.for_each_thread(&mut |thread, _| kick(thread));
    }
    let parent = with_tree(|tree| {
        let parent = tree.stopped(process.number(), signal)?;
        super::find(tree, parent)
    });
    if let Some(parent) = parent {
        let wants = !parent.posix.lock().actions.get(SIGCHLD).has(ActionFlags::NO_CHILD_STOP);
        if wants {
            let info = Info {
                code: rules::CLD_STOPPED,
                errno: 0,
                pid: process.number(),
                status: u64::from(signal),
            };
            send_process(&parent, SIGCHLD, info);
        }
        children_changed(&parent);
    }
}

/// The signal a fault in user mode raises, and its `si_code`.
fn fault_signal(fault: &UserFault) -> (u32, i32, u64) {
    match fault.kind {
        UserFaultKind::Page { address, present, .. } => {
            (SIGSEGV, if present { rules::SEGV_ACCERR } else { rules::SEGV_MAPERR }, address)
        }
        UserFaultKind::Protection => (SIGSEGV, rules::SI_KERNEL, 0),
        UserFaultKind::InvalidOpcode => (SIGILL, rules::ILL_ILLOPN, fault.pc),
        UserFaultKind::Breakpoint => (SIGTRAP, rules::TRAP_BRKPT, fault.pc),
        UserFaultKind::Divide => (SIGFPE, rules::FPE_INTDIV, fault.pc),
        UserFaultKind::FloatingPoint => (SIGFPE, rules::SI_KERNEL, fault.pc),
        UserFaultKind::Alignment => (SIGBUS, rules::BUS_ADRALN, fault.pc),
        UserFaultKind::Memory(_) => (SIGBUS, rules::BUS_MCEERR_AR, 0),
        UserFaultKind::Other(_) => (SIGSEGV, rules::SI_KERNEL, 0),
    }
}

/// The x86-64 vector a fault came with, for the signal frame.
fn vector_of(fault: &UserFault) -> u64 {
    match fault.kind {
        UserFaultKind::Divide => 0,
        UserFaultKind::Breakpoint => 3,
        UserFaultKind::InvalidOpcode => 6,
        UserFaultKind::Protection => 13,
        UserFaultKind::Page { .. } => 14,
        UserFaultKind::FloatingPoint => 16,
        UserFaultKind::Alignment => 17,
        UserFaultKind::Memory(_) => 18,
        UserFaultKind::Other(vector) => u64::from(vector),
    }
}

/// A fault in user mode that no page resolves, by `user`'s thread:
/// raises its signal for the thread, if a handler of its will run;
/// otherwise the process ends, killed by it. Returns whether the thread
/// goes on (to its handler). `bus` makes it SIGBUS, with that `si_code`
/// and address.
pub fn fault(
    me: &ThreadRef,
    user: &UserThread,
    fault: &UserFault,
    bus: Option<(i32, u64)>,
) -> bool {
    let (signal, code, address) = match bus {
        Some((code, address)) => (SIGBUS, code, address),
        None => fault_signal(fault),
    };
    // Memory that went bad is named to the page (`si_addr_lsb`).
    let lsb = if code == rules::BUS_MCEERR_AR { 12 } else { 0 };
    let process = &user.process;
    let handled = {
        let posix = process.posix.lock();
        let mut signals = user.signals.lock();
        let blocked = signals.mask & bit(signal) != 0;
        let handler = matches!(posix.actions.disposition(signal), Disposition::Handle(_));
        if handler && !blocked {
            signals.pending.add(signal, Info { code, errno: 0, pid: address, status: lsb });
            signals.trap = Some((signal, vector_of(fault), fault.code, address));
            me.set_signalled(true);
            true
        } else {
            false
        }
    };
    if !handled {
        warn!("User: thread {} ({}) ended: {fault}", me.id(), me.name());
        crate::user::crash::keep(me, user, signal, code, address);
        process.posix.lock().ended_by.get_or_insert(signal);
    }
    handled
}

/// Sends `signal` with `info` to the running thread for what it just did,
/// as Linux's `force_sig_info` sends it: the program's handler runs, if
/// the thread has one and does not block the signal. Returns whether it
/// will; if not (the signal is blocked, ignored, or has its default
/// action), the caller ends the process with [`kill_current`], as Linux
/// resets the signal to its default action, which ends it. The SIGSYS of a
/// seccomp filter's TRAP (ADR 0623).
pub fn force(me: &ThreadRef, user: &UserThread, signal: u32, info: Info) -> bool {
    let posix = user.process.posix.lock();
    let mut signals = user.signals.lock();
    if signals.mask & bit(signal) != 0
        || !matches!(posix.actions.disposition(signal), Disposition::Handle(_))
    {
        return false;
    }
    signals.pending.add(signal, info);
    me.set_signalled(true);
    true
}

/// Ends the running thread's process, killed by `signal` with `info`, and
/// keeps a crash record for a signal that dumps core: what a seccomp
/// filter's KILL does (ADR 0623). Does not return.
pub fn kill_current(me: &ThreadRef, user: &UserRef, signal: u32, info: Info) -> ! {
    let process = &user.process;
    trace::signal(process, me.id(), signal, TraceSignal::Ended);
    if rules::is_crash(signal) {
        warn!("User: process {} ended by signal {signal}", process.number());
        crate::user::crash::keep(me, user, signal, info.code, info.pid);
    }
    kill_process(process, signal);
    exit_current(user.clone(), EXIT_STOPPED, Ending::Stop)
}

/// The bytes of a SignalInfo for `signal` from `info`.
fn info_bytes(signal: u32, info: &Info) -> [u8; SignalInfo::SIZE] {
    let mut bytes = [0u8; SignalInfo::SIZE];
    bytes[SignalInfo::OFFSET_SIGNAL..][..4].copy_from_slice(&(signal as i32).to_le_bytes());
    bytes[SignalInfo::OFFSET_ERROR..][..4].copy_from_slice(&info.errno.to_le_bytes());
    bytes[SignalInfo::OFFSET_CODE..][..4].copy_from_slice(&info.code.to_le_bytes());
    bytes[SignalInfo::OFFSET_PID..][..8].copy_from_slice(&info.pid.to_le_bytes());
    bytes[SignalInfo::OFFSET_STATUS..][..8].copy_from_slice(&info.status.to_le_bytes());
    bytes
}

/// What the way back does for one signal, decided with the locks held.
enum Step {
    /// The process is stopped: wait until it continues.
    Park,
    /// Stop the process with this signal.
    Stop(u32),
    /// End the process, killed by this signal, which came with this.
    Kill(u32, Info),
    /// Run a handler.
    Handle { signal: u32, info: Info, action: Action, handling: Handling },
    /// Nothing: look for the next signal.
    Next,
    /// Nothing: the signal was ignored. Only a traced process stops for
    /// it, to note it.
    Ignored(u32),
}

/// Delivers what `me`, `user`'s thread, has pending on its way back to
/// user mode: stops for job control, ends the process for a signal that
/// ends it, or makes the thread run a handler; and makes an interrupted
/// system call run again when it may. Called with interrupts on; returns
/// with the thread ready for user mode, or never. Returns whether the
/// thread runs a handler next.
pub fn deliver(me: &ThreadRef, user: &UserRef) -> bool {
    let process = &user.process;
    loop {
        if me.should_stop() {
            return false;
        }
        // A thread held while stopped for job control, then continued,
        // runs no handler until the hold ends (ADR 0941).
        if me.is_held() {
            crate::user::hold::park(me);
            continue;
        }
        let step = {
            let mut posix = process.posix.lock();
            let mut signals = user.signals.lock();
            if posix.stopped.is_some() {
                Step::Park
            } else {
                let allowed = !signals.mask;
                let taken = signals.pending.take(allowed).or_else(|| posix.pending.take(allowed));
                match taken {
                    None => {
                        let restart = signals.restart.take();
                        if let Some(mask) = signals.saved_mask.take() {
                            signals.mask = mask;
                        }
                        me.set_signalled(has_work(&posix, &signals));
                        drop(signals);
                        drop(posix);
                        if let Some((regs, _)) = restart {
                            // Nothing handled the interruption: the call
                            // runs again.
                            Arch::restart_syscall(&regs);
                        }
                        return false;
                    }
                    Some((signal, info)) => {
                        let mut step = match posix.actions.disposition(signal) {
                            Disposition::Ignore if process.traced() => Step::Ignored(signal),
                            Disposition::Ignore => Step::Next,
                            // Queued while blocked; Spark takes only what
                            // it handles, and so does a number space's
                            // process 1, but SIGSTOP from outside.
                            Disposition::Stop | Disposition::Terminate
                                if spared(process, Disposition::Terminate, signal) =>
                            {
                                Step::Next
                            }
                            Disposition::Stop => Step::Stop(signal),
                            Disposition::Terminate => Step::Kill(signal, info),
                            Disposition::Handle(action) => {
                                // What its frame needs of the thread's
                                // signals is taken under this one hold of
                                // the locks. One handler at a time: the
                                // next signal comes on the next way back,
                                // inside this one's handler.
                                let handling = Handling::take(&mut signals, signal, &action);
                                me.set_signalled(has_work(&posix, &signals));
                                Step::Handle { signal, info, action, handling }
                            }
                        };
                        // A timer's signal: the timer is set again, with
                        // its process's lock (and not the thread's) held.
                        drop(signals);
                        let taken = timer::taken(process, &mut posix, signal, info);
                        if let Step::Handle { info, .. } = &mut step {
                            *info = taken;
                            posix.actions.handled(signal);
                        }
                        step
                    }
                }
            }
        };
        match step {
            Step::Next => {}
            Step::Park => {
                me.set_parked(true);
                wait::wait_until(stop_key(process), STOPPED, || {
                    !process.stopped.load(Ordering::Acquire) || me.should_stop()
                });
                me.set_parked(false);
            }
            Step::Ignored(signal) => {
                // SIGCONT's default is to be ignored, once it has
                // continued the process as it was sent.
                let what =
                    if signal == SIGCONT { TraceSignal::Continued } else { TraceSignal::Ignored };
                trace::signal(process, me.id(), signal, what);
            }
            Step::Stop(signal) => {
                trace::signal(process, me.id(), signal, TraceSignal::Stopped);
                stop_process(process, signal);
            }
            Step::Kill(signal, info) => {
                trace::signal(process, me.id(), signal, TraceSignal::Ended);
                if rules::is_crash(signal) {
                    warn!("User: process {} ended by signal {signal}", process.number());
                    // The address is a fault's only when the kernel sent
                    // it for one; a sender's number is no address.
                    let address = if info.code > 0 { info.pid } else { 0 };
                    crate::user::crash::keep(me, user, signal, info.code, address);
                }
                kill_process(process, signal);
                exit_current(user.clone(), EXIT_STOPPED, Ending::Stop);
            }
            Step::Handle { signal, info, action, handling } => {
                trace::signal(process, me.id(), signal, TraceSignal::Handled);
                // Looked at before the frame moves it to the handler.
                let in_vdso = in_vdso(user);
                if !run_handler(signal, &info, &action, &handling) {
                    // No room for the frame: the process cannot go on.
                    warn!(
                        "User: thread {} ({}) has no stack for signal {signal}'s handler",
                        me.id(),
                        me.name()
                    );
                    crate::user::crash::keep(me, user, SIGSEGV, rules::SI_KERNEL, 0);
                    kill_process(process, SIGSEGV);
                    exit_current(user.clone(), EXIT_FAULT, Ending::Stop);
                }
                if in_vdso {
                    let mut signals = user.signals.lock();
                    signals.vdso_frames = signals.vdso_frames.saturating_add(1);
                }
                return true;
            }
        }
    }
}

/// Whether `user`'s thread, the running one, goes on in its process's
/// vDSO when it returns to user mode.
fn in_vdso(user: &UserRef) -> bool {
    crate::user::vdso::holds(user.space(), Arch::user_instruction_pointer())
}

/// What a handler's frame keeps of its thread's signals.
#[derive(Clone, Copy)]
struct Handling {
    /// The mask the frame puts back.
    mask: u64,
    /// The alternate signal stack, as [`ThreadSignals::stack`].
    stack: (u64, u64, u32),
    /// What the fault that raised the signal left, as
    /// [`ThreadSignals::trap`].
    trap: Option<(u32, u64, u64, u64)>,
}

impl Handling {
    /// The running thread, whose signals are `signals`, is to run
    /// `action`'s handler for `signal`: takes what its frame needs, makes
    /// the system call it interrupted run again if the handler allows,
    /// and blocks the handler's mask.
    fn take(signals: &mut ThreadSignals, signal: u32, action: &Action) -> Handling {
        let mask = signals.saved_mask.take().unwrap_or(signals.mask);
        // A call that keeps its end runs again only if no handler runs.
        signals.kept = None;
        if let Some((regs, Restart::Always)) = signals.restart.take()
            && action.has(ActionFlags::RESTART)
        {
            Arch::restart_syscall(&regs);
        }
        let trap = signals.trap.take().filter(|trap| trap.0 == signal);
        let mut blocked = mask | action.mask;
        if !action.has(ActionFlags::NO_DEFER) {
            blocked |= bit(signal);
        }
        signals.mask = blocked & !UNBLOCKABLE;
        Handling { mask, stack: signals.stack, trap }
    }
}

/// Makes the running thread run `action`'s handler for `signal`, with the
/// frame [`Handling::take`] prepared. Returns `false` if the frame could
/// not be written.
fn run_handler(signal: u32, info: &Info, action: &Action, handling: &Handling) -> bool {
    let Handling { mask, stack, trap } = *handling;
    let (base, size, flags) = stack;
    let sp = Arch::user_stack_pointer();
    let enabled = flags & StackFlags::DISABLED.0 == 0 && size > 0;
    let on_it = enabled && sp > base && sp <= base + size;
    let alternate =
        (action.has(ActionFlags::ON_STACK) && enabled && !on_it).then_some((base, size));
    let state = if on_it { StackFlags::ON_STACK.0 } else { flags };
    let bytes = info_bytes(signal, info);
    let frame = SignalFrame {
        signal,
        info: &bytes,
        handler: action.handler,
        restorer: action.restorer,
        mask,
        stack: alternate,
        altstack: (base, state, size),
        trap: trap.map(|(_, vector, code, address)| (vector, code, address)),
    };
    Arch::push_signal_frame(&frame)
}

/// The signal methods of radix-process(2), on the calling thread.
#[inline(never)]
pub fn method(user: &UserRef, label: u32, args: &[u64; 8]) -> Result<Answer> {
    let process = &user.process;
    match label {
        process::SIGNAL_ACTION => {
            let a = process::SignalActionArgs::decode(args)?;
            if !rules::valid(a.signal) {
                return Err(Kernel::InvalidArgument.status(0));
            }
            let old = {
                let mut posix = process.posix.lock();
                if a.set {
                    let action = Action {
                        handler: a.handler,
                        flags: a.flags,
                        mask: a.mask,
                        restorer: a.restorer,
                    };
                    // DEFAULT and IGNORE are below every address.
                    if action.handler >= radix_abi::address_space::USER_TOP {
                        return Err(Kernel::InvalidArgument.status(2));
                    }
                    let old = posix.actions.set(a.signal, action).map_err(|err| match err {
                        ActionError::NoSuchSignal | ActionError::Unchangeable => {
                            Kernel::InvalidArgument.status(0)
                        }
                    })?;
                    // A signal now ignored is dropped where it is pending.
                    if posix.actions.ignores(a.signal) {
                        posix.pending.discard(bit(a.signal));
                        process.for_each_thread(&mut |_, user| {
                            user.signals.lock().pending.discard(bit(a.signal));
                        });
                        timer::discarded(process, &mut posix, bit(a.signal));
                    }
                    old
                } else {
                    posix.actions.get(a.signal)
                }
            };
            let results = process::SignalActionResults {
                handler: old.handler,
                flags: old.flags,
                mask: old.mask,
                restorer: old.restorer,
            };
            answer(label, process::SignalActionResults::WORDS, results.encode())
        }
        process::SIGNAL_RETURN => {
            let a = process::SignalReturnArgs::decode(args)?;
            let mut regs = SyscallRegs::default();
            let mask =
                Arch::pop_signal_frame(a.context, &mut regs).ok_or(error(Kernel::BadAddress))?;
            let back_in_vdso = in_vdso(user);
            let posix = process.posix.lock();
            let mut signals = user.signals.lock();
            signals.mask = mask & !UNBLOCKABLE;
            signals.restart = None;
            signals.kept = None;
            if back_in_vdso {
                signals.vdso_frames = signals.vdso_frames.saturating_sub(1);
            }
            if let Some(me) = sched::running() {
                me.set_signalled(has_work(&posix, &signals));
            }
            Ok(Answer::Restore(regs))
        }
        process::SIGNAL_MASK => {
            let a = process::SignalMaskArgs::decode(args)?;
            let posix = process.posix.lock();
            let mut signals = user.signals.lock();
            let old = signals.mask;
            signals.mask = match a.how {
                MaskHow::Block => old | a.set,
                MaskHow::Unblock => old & !a.set,
                MaskHow::Set => a.set,
                MaskHow::Query => old,
            } & !UNBLOCKABLE;
            if let Some(me) = sched::running() {
                me.set_signalled(has_work(&posix, &signals));
            }
            answer(
                label,
                process::SignalMaskResults::WORDS,
                process::SignalMaskResults { old }.encode(),
            )
        }
        process::SIGNAL_PENDING => {
            process::SignalPendingArgs::decode(args)?;
            let posix = process.posix.lock();
            let signals = user.signals.lock();
            let set = (signals.pending.set() | posix.pending.set()) & signals.mask;
            answer(
                label,
                process::SignalPendingResults::WORDS,
                process::SignalPendingResults { set }.encode(),
            )
        }
        process::SIGNAL_STACK => {
            let a = process::SignalStackArgs::decode(args)?;
            let mut signals = user.signals.lock();
            let (base, size, flags) = signals.stack;
            let sp = Arch::user_stack_pointer();
            let enabled = flags & StackFlags::DISABLED.0 == 0 && size > 0;
            let on_it = enabled && sp > base && sp <= base + size;
            if a.set {
                if on_it {
                    return Err(error(Kernel::NotPermitted));
                }
                if a.flags.contains(StackFlags::DISABLED) {
                    signals.stack = (0, 0, StackFlags::DISABLED.0);
                } else {
                    // MINSIGSTKSZ, as Linux's.
                    if a.size < 2048
                        || a.address
                            .checked_add(a.size)
                            .is_none_or(|end| end > radix_abi::address_space::USER_TOP)
                    {
                        return Err(Kernel::InvalidArgument.status(3));
                    }
                    if a.flags.0 & !StackFlags::DISABLED.0 != 0 {
                        return Err(Kernel::InvalidArgument.status(2));
                    }
                    signals.stack = (a.address, a.size, 0);
                }
            }
            let state = if on_it { StackFlags::ON_STACK } else { StackFlags(flags) };
            let results = process::SignalStackResults { address: base, flags: state, size };
            answer(label, process::SignalStackResults::WORDS, results.encode())
        }
        process::SIGNAL_SUSPEND => {
            let a = process::SignalSuspendArgs::decode(args)?;
            begin_masked_wait(user, a.mask);
            wait::wait_until(signal_key(process), "signal", sched::interrupted);
            // A handler runs, then the old mask is back; if none runs (a
            // stop and a continue), the call waits again.
            Err(interrupted(Restart::NoHandler))
        }
        process::SIGNAL_WAIT => {
            let a = process::SignalWaitArgs::decode(args)?;
            let set = a.set & !UNBLOCKABLE;
            let deadline = (!a.forever).then(|| relative_deadline(user, a.timeout_ns));
            let _waiting = Waiting::new(process);
            loop {
                let seen = process.signal_events.load(Ordering::SeqCst);
                if let Some((signal, info)) = take_pending(user, set) {
                    let results = process::SignalWaitResults {
                        signal,
                        code: info.code,
                        pid: info.pid,
                        status: info.status,
                    };
                    return answer(label, process::SignalWaitResults::WORDS, results.encode());
                }
                if sched::interrupted() {
                    let status = interrupted(Restart::NoHandler);
                    if let Some(deadline) = deadline {
                        keep_deadline(user, a.timeout_ns, deadline, status);
                    }
                    return Err(status);
                }
                let changed = || {
                    process.signal_events.load(Ordering::Acquire) != seen || sched::interrupted()
                };
                match deadline {
                    None => wait::wait_until(signal_key(process), "signal", changed),
                    Some(deadline) => {
                        if !wait::wait_until_or_timeout(
                            signal_key(process),
                            "signal",
                            deadline,
                            changed,
                        ) {
                            return Err(error(Kernel::TimedOut));
                        }
                    }
                }
            }
        }
        process::SIGNAL_THREAD => {
            let a = process::SignalThreadArgs::decode(args)?;
            if a.signal > SIGNALS {
                return Err(Kernel::InvalidArgument.status(1));
            }
            // The last match: a thread that ran exec, ending, has the
            // number of the thread that runs the new program.
            let mut found = None;
            process.for_each_thread(&mut |thread, user| {
                if thread.id() == a.thread {
                    found = Some((thread.clone(), user.clone()));
                }
            });
            let (thread, target) = found.ok_or(error(Kernel::NoSuchProcess))?;
            // A number space's process 1 is spared SIGKILL and SIGSTOP
            // from inside its space, its own threads' too (ADR 0631).
            let shielded = process.is_space_first() && (a.signal == SIGKILL || a.signal == SIGSTOP);
            if a.signal != 0 && !shielded {
                let info =
                    Info { code: rules::SI_TKILL, errno: 0, pid: process.number(), status: 0 };
                send_thread(&thread, &target, a.signal, info);
            }
            answer(label, 0, [0; 8])
        }
        _ => Err(error(Kernel::NoSuchMethod)),
    }
}

/// Whether a wait status says the process stopped (for the tests).
#[allow(dead_code)]
fn is_stop(wait_status: u32) -> bool {
    wait_status & 0xff == 0x7f && wait_status != status::CONTINUED
}
