// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Timers (Phase 8): the three interval timers of POSIX's `setitimer`
//! each process has (radix-process(2)'s `set_timer`), real time
//! (SIGALRM), user time (SIGVTALRM) and profiling time (SIGPROF); and the
//! POSIX timers of `timer_create` (`timer_create` to `timer_delete`).
//!
//! A timer holds when it expires, on the kernel's clock, on the boot time
//! clock (which goes on while the machine sleeps, ADR 1181) or on its
//! process's CPU time, and its interval. One kernel thread runs them all:
//! it sends the signal of each timer that has expired, then sleeps until
//! it must look again ([`NEXT_LOOK`]): when the next timer on the kernel's
//! clock is due, and for a CPU-time timer once its process could have
//! used what is left of it on every CPU, but no sooner than [`CPU_TICK_NS`],
//! since CPU time is only counted at ticks ([`cpu_look_by`]). The
//! processes with an armed timer are listed in [`ARMED`], by weak
//! references, so a process that has gone drops out of the list.
//!
//! Setting a timer wakes the thread only if the thread would otherwise
//! sleep past the time it must look at the new timer, and turning one off
//! never does (ADR 0650): PHP sets a 30-second CPU-time timer at the start
//! of each request and turns it off at the end, and each of those calls
//! used to wake the thread, often on another CPU. The TLA+ model
//! `kernel/radix/tla/Timers.tla` checks that no set timer is left out of
//! the list or slept through.
//!
//! An interval timer is set again by its interval at once, and an expiry
//! missed while its signal was pending counts once. A timer with an
//! interval on the kernel's clock, the real interval timer or a POSIX one,
//! waits as on Linux until its signal is taken: the thread does not look
//! at one that is due and whose signal is pending, and it is set for the
//! next expiry then ([`taken`]), a POSIX timer's expiries missed meanwhile
//! becoming the signal's overrun. A POSIX timer's signal goes when the
//! timer is deleted; one dropped while pending (ignored, or discarded by
//! SIGCONT or a stop) sets its timer again, no sooner than [`DROPPED_NS`]
//! ([`discarded`]). The two interval timers on CPU time need no such wait:
//! the thread looks at them at ticks alone.

use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use radix_abi::errors::Kernel;
use radix_abi::process::{self, ClockKind, TIMERS_MAX, TimerKind, TimerNotify};
use radix_abi::signal::{SIGALRM, SIGNALS, SIGPROF, SIGVTALRM};
use radix_checkpoint::Writer;
use radix_checkpoint::process::{self as checkpoint, ProcessRecord};
use radix_klog::error;
use radix_mm::Kmalloc;
use radix_posix::signal::{Info, SI_KERNEL, SI_TIMER, bit};
pub use radix_posix::timers::Timer;
use radix_posix::timers::{DROPPED_NS, Look};
use radix_sync::{Mutex, MutexGuard, nospec};

use super::signal::Sent;
use super::{PosixState, cpu_ns, find_thread, kmalloc, signal};
use crate::Arch;
use crate::sched::{self, Options, Policy, wait};
use crate::user::methods::{Answer, answer};
use crate::user::process::{ProcessObject, ProcessRef};
use crate::user::{Result, UserRef, error};

/// How often CPU-time timers are looked at while one is armed.
const CPU_TICK_NS: u64 = 10_000_000;

/// The largest overrun a signal reports (DELAYTIMER_MAX).
const OVERRUN_MAX: u64 = i32::MAX as u64;

/// A POSIX timer (`timer_create`).
#[derive(Clone, Copy, Debug)]
pub struct PosixTimer {
    /// The clock it was made on.
    clock: ClockKind,
    /// What it does when it expires.
    notify: TimerNotify,
    /// Its signal.
    signal: u32,
    /// What its signal carries.
    value: u64,
    /// The thread it signals, for TimerNotify::Thread.
    thread: u64,
    /// When it expires, on the clock it counts ([`posix_now`]).
    timer: Timer,
    /// Whether it counts the boot time clock, as one made on that clock
    /// does and one set to a time of day: the time the machine sleeps
    /// counts for it.
    counts_sleep: bool,
    /// Its signal is pending; with an interval, it waits for the signal
    /// to be taken.
    fired: bool,
    /// The overrun of its signal last taken.
    overrun: u32,
}

impl PosixTimer {
    /// Whether it counts its process's CPU time.
    fn on_cpu_time(&self) -> bool {
        self.clock == ClockKind::Process
    }

    /// Whether its process must stay in [`ARMED`]: it is set, and sends
    /// a signal when it expires.
    fn set(&self) -> bool {
        self.timer.expires != 0 && self.notify != TimerNotify::None
    }

    /// When the timer thread must look at it, on the kernel's clock, what
    /// it counts reading `now` ([`look_by`]): one that sends no signal,
    /// never.
    fn look_by(&self, now: u64) -> u64 {
        if !self.set() {
            return u64::MAX;
        }
        if self.counts_sleep {
            return sched::now_ns().saturating_add(self.timer.expires.saturating_sub(now));
        }
        look_by(self.timer.expires, self.on_cpu_time().then_some(now))
    }

    /// What its signal carries, before its overrun is known.
    fn info(&self, number: usize) -> Info {
        Info { code: SI_TIMER, errno: 0, pid: number as u64, status: self.value }
    }

    /// For one that does nothing when it expires: set again past `now`,
    /// as if it had expired on time.
    fn catch_up(&mut self, now: u64) {
        if self.notify == TimerNotify::None && self.timer.expires != 0 && now >= self.timer.expires
        {
            self.timer.next_after(now, 0);
        }
    }
}

/// The processes with a timer set, which the thread looks at. Its lock is
/// taken before a process's POSIX state, and never with the tree's held.
static ARMED: Mutex<Option<Vec<Weak<ProcessObject, Kmalloc>, Kmalloc>>> = Mutex::new(None);

/// Moves whenever a timer is set, so that the thread looks again.
static CHANGES: AtomicU64 = AtomicU64::new(0);

/// When the thread looks at the timers next, on the kernel's clock, unless
/// it is woken (`u64::MAX`: only when woken). The thread writes it after
/// each look, before its wait reads [`CHANGES`]; a setter moves `CHANGES`,
/// then reads it ([`changed_by`]). Both are sequentially consistent, so
/// either the thread's wait sees `CHANGES` move and it looks again, or the
/// setter reads the time the thread will sleep until. It starts at 0: the
/// thread looks as soon as it runs.
static NEXT_LOOK: AtomicU64 = AtomicU64::new(0);

/// Whether the thread has been started.
static STARTED: AtomicBool = AtomicBool::new(false);

fn changes_key() -> usize {
    &raw const CHANGES as usize
}

/// The signal interval timer `index` sends.
const ITIMER_SIGNALS: [u32; 3] = [SIGALRM, SIGVTALRM, SIGPROF];

/// What timer `index` of `process` counts now: the kernel's clock, the
/// process's time in user mode, or all its CPU time.
fn now_for(process: &ProcessObject, index: usize) -> u64 {
    match index {
        0 => sched::now_ns(),
        1 => process.cpu_times().0,
        _ => cpu_ns(process),
    }
}

/// What a process's clocks read, taken before its POSIX lock for a
/// checkpoint of its timers ([`save`]).
pub struct Clocks {
    /// What each interval timer counts.
    itimers: [u64; 3],
    /// The kernel's clock.
    kernel: u64,
    /// The boot time clock.
    boot: u64,
    /// The process's CPU time.
    cpu: u64,
}

/// What `process`'s clocks read now.
pub fn clocks(process: &ProcessObject) -> Clocks {
    Clocks {
        itimers: core::array::from_fn(|index| now_for(process, index)),
        kernel: sched::now_ns(),
        boot: crate::sleep::boot_ns(),
        cpu: cpu_ns(process),
    }
}

/// Marks the thread a restored POSIX timer signals until `restore_thread`
/// makes it ([`thread_restored`]): its number in the number space, not a
/// machine number, which never has this bit.
const THREAD_TO_COME: u64 = 1 << 63;

/// What is left of `timer` at `now`, as a checkpoint keeps it.
fn left_of(timer: Timer, now: u64) -> checkpoint::Timer {
    let Timer { expires, interval } = timer;
    if expires == 0 {
        return checkpoint::Timer { set: false, until_ns: 0, interval_ns: 0 };
    }
    let until = i128::from(expires) - i128::from(now);
    let until_ns = i64::try_from(until).unwrap_or(if until < 0 { i64::MIN } else { i64::MAX });
    checkpoint::Timer { set: true, until_ns, interval_ns: interval }
}

/// When a restored timer is next due: as long after now as it was after
/// the checkpoint, and one past due at once.
fn until(timer: &checkpoint::Timer) -> u64 {
    u64::try_from(timer.until_ns).unwrap_or(0).max(1)
}

/// Writes the timers of `posix`, `process`'s, as its checkpoint record's,
/// each by what is left of it at `clocks`. A timer that signals a thread
/// names it by its number in the process's number space.
pub fn save(process: &ProcessObject, posix: &PosixState, clocks: &Clocks, writer: &mut Writer<'_>) {
    let mut itimers = [checkpoint::Timer::default(); 3];
    for ((saved, timer), now) in itimers.iter_mut().zip(&posix.timers).zip(clocks.itimers) {
        *saved = left_of(*timer, now);
    }
    checkpoint::write_itimers(writer, &itimers);
    for (number, timer) in posix.posix_timers.iter().enumerate() {
        let Some(timer) = timer else { continue };
        let PosixTimer {
            clock, notify, signal, value, thread, timer: when, fired, overrun, ..
        } = *timer;
        let now = if timer.on_cpu_time() {
            clocks.cpu
        } else if timer.counts_sleep {
            clocks.boot
        } else {
            clocks.kernel
        };
        // The thread's number, read under the thread list's lock, which
        // comes after the POSIX lock.
        let thread = match notify {
            TimerNotify::Thread => find_thread(process, thread)
                .map_or(0, |(_, user)| u64::from(user.local.load(Ordering::Acquire))),
            TimerNotify::Signal | TimerNotify::None | TimerNotify::Alarm => 0,
        };
        let saved = checkpoint::PosixTimer {
            // At most TIMERS_MAX.
            number: number as u32,
            clock,
            notify,
            signal,
            value,
            thread,
            timer: left_of(when, now),
            fired,
            overrun,
        };
        saved.write(writer);
    }
}

/// Sets a restored process's timers as its checkpoint record has them.
///
/// # Errors
///
/// invalid_argument for a POSIX timer's number twice; no_memory.
pub fn load(process: &ProcessRef, record: &ProcessRecord<'_>) -> Result<()> {
    for (raw, timer) in (0u32..).zip(&record.itimers) {
        if let Some(kind) = TimerKind::from_raw(raw)
            && timer.set
        {
            set(process, kind, until(timer), timer.interval_ns)?;
        }
    }
    for saved in record.posix_timers() {
        let checkpoint::PosixTimer {
            number,
            clock,
            notify,
            signal,
            value,
            thread,
            timer,
            fired,
            overrun,
        } = saved;
        {
            let mut posix = process.posix.lock();
            let timers = &mut posix.posix_timers;
            // Below TIMERS_MAX (checked).
            let at = number as usize;
            if timers.len() <= at {
                timers.try_reserve(at + 1 - timers.len()).map_err(|_| error(Kernel::NoMemory))?;
                while timers.len() <= at {
                    // Room was reserved above.
                    let _ = timers.push_within_capacity(None);
                }
            }
            if timers[at].is_some() {
                return Err(error(Kernel::InvalidArgument));
            }
            let thread = match notify {
                TimerNotify::Thread => THREAD_TO_COME | thread,
                TimerNotify::Signal | TimerNotify::None | TimerNotify::Alarm => thread,
            };
            let made = PosixTimer {
                clock,
                notify,
                signal,
                value,
                thread,
                timer: Timer::OFF,
                counts_sleep: clock == ClockKind::Boottime,
                fired,
                overrun,
            };
            timers[at] = Some(made);
        }
        if timer.set {
            set_posix(process, number, false, until(&timer), timer.interval_ns)?;
            // Setting it starts its count again; the record's goes on.
            let mut posix = process.posix.lock();
            if let Ok(made) = posix_timer(&mut posix, number) {
                (made.fired, made.overrun) = (fired, overrun);
            }
        }
    }
    Ok(())
}

/// Points the restored timers of `process` that signal its thread
/// numbered `local` in its number space at that thread, `machine`, which
/// `restore_thread` has just made.
pub fn thread_restored(process: &ProcessObject, local: u32, machine: u64) {
    let mut posix = process.posix.lock();
    for timer in posix.posix_timers.iter_mut().flatten() {
        if timer.notify == TimerNotify::Thread && timer.thread == THREAD_TO_COME | u64::from(local)
        {
            timer.thread = machine;
        }
    }
}

/// What POSIX timer `timer` of `process` counts now.
fn posix_now(process: &ProcessObject, timer: &PosixTimer) -> u64 {
    if timer.on_cpu_time() {
        cpu_ns(process)
    } else if timer.counts_sleep {
        crate::sleep::boot_ns()
    } else {
        sched::now_ns()
    }
}

/// Sets `process`'s timer `kind` to expire in `value_ns` (0: never), then
/// every `interval_ns`, and returns what was left of it and its interval.
pub fn set(
    process: &ProcessRef,
    kind: TimerKind,
    value_ns: u64,
    interval_ns: u64,
) -> Result<(u64, u64)> {
    let index = kind as usize;
    if index >= ITIMER_SIGNALS.len() {
        return Err(Kernel::InvalidArgument.status(0));
    }
    // A kind the processor guesses in range, while the check is still to
    // be done, is kind 0 meanwhile (Spectre v1, ADR 0790).
    let index = nospec::index(index, ITIMER_SIGNALS.len());
    let armed = if value_ns != 0 {
        start()?;
        Some(register(process)?)
    } else {
        None
    };
    let now = now_for(process, index);
    let (old, look_by) = {
        let mut posix = process.posix.lock();
        let timer = &mut posix.timers[index];
        let old = *timer;
        *timer = if value_ns == 0 {
            Timer::OFF
        } else {
            Timer { expires: now.saturating_add(value_ns).max(1), interval: interval_ns }
        };
        (old, look_by(timer.expires, (index != 0).then_some(now)))
    };
    drop(armed);
    changed_by(look_by);
    if old.expires == 0 || now < old.expires {
        return Ok((old.expires.saturating_sub(now), old.interval));
    }
    // It was due, and the thread had not sent its signal yet: the thread
    // looks only by the time it must, and CPU time moves at ticks. Its
    // signal goes now, as it would have at its time, and what was left is
    // the time to the expiry after (none for one without an interval).
    // Otherwise `getitimer`, which sets the timer again with what it read,
    // would move a due timer a little way off at each read, and a program
    // reading it over and over would never see it fire.
    let info = Info { code: SI_KERNEL, errno: 0, pid: 0, status: 0 };
    signal::send_process(process, ITIMER_SIGNALS[index], info);
    let mut next = old;
    next.next_after(now, 0);
    let left = if next.expires == 0 { 0 } else { next.expires.saturating_sub(now).max(1) };
    Ok((left, old.interval))
}

/// Has the timer thread look at the timers again at once.
fn changed() {
    changed_by(0);
}

/// Has the timer thread look at the timers again by `look_by`, on the
/// kernel's clock (`u64::MAX`: whenever it next looks, for a timer turned
/// off): the thread is woken only if it would sleep past then
/// ([`NEXT_LOOK`]).
fn changed_by(look_by: u64) {
    CHANGES.fetch_add(1, Ordering::SeqCst);
    if look_by < NEXT_LOOK.load(Ordering::SeqCst) {
        wait::wake_all(changes_key());
    }
}

/// The machine slept (ADR 1181): the timers that count the boot time clock
/// are due sooner on the kernel's, so the thread looks again.
pub fn slept() {
    changed_by(0);
}

/// When the thread must look at a timer that expires at `expires` (0: one
/// turned off, never), on the kernel's clock, or on CPU time when `cpu`
/// holds what its process has used.
fn look_by(expires: u64, cpu: Option<u64>) -> u64 {
    match (expires, cpu) {
        (0, _) => u64::MAX,
        (expires, None) => expires,
        (expires, Some(cpu)) => cpu_look_by(sched::now_ns(), cpu, expires),
    }
}

/// When the thread must look at a timer on CPU time that expires at
/// `expires`, its process's CPU time being `cpu` and the kernel's clock
/// `now`: once the process could have used what is left with every CPU at
/// once, but no sooner than [`CPU_TICK_NS`] from now, since CPU time is
/// counted at ticks. So a timer far off is looked at a few times as it
/// nears rather than at every tick: on two CPUs, a process with one thread
/// has used at most half of what was left at each look.
fn cpu_look_by(now: u64, cpu: u64, expires: u64) -> u64 {
    let cpus = (<Arch as radix_hal::Smp>::cpu_count() as u64).max(1);
    now.saturating_add((expires.saturating_sub(cpu) / cpus).max(CPU_TICK_NS))
}

/// The POSIX timer methods of radix-process(2), called by `user`'s
/// thread.
#[inline(never)]
pub fn method(user: &UserRef, label: u32, args: &[u64; 8]) -> Result<Answer> {
    let process = &user.process;
    match label {
        process::TIMER_CREATE => {
            let a = process::TimerCreateArgs::decode(args)?;
            let timer = create(process, a.clock, a.notify, a.signal, a.value, a.thread)?;
            let results = process::TimerCreateResults { timer };
            answer(label, process::TimerCreateResults::WORDS, results.encode())
        }
        process::TIMER_SET => {
            let a = process::TimerSetArgs::decode(args)?;
            let (value_ns, interval_ns) =
                set_posix(process, a.timer, a.absolute, a.value_ns, a.interval_ns)?;
            let results = process::TimerSetResults { value_ns, interval_ns };
            answer(label, process::TimerSetResults::WORDS, results.encode())
        }
        process::TIMER_GET => {
            let a = process::TimerGetArgs::decode(args)?;
            let mut posix = process.posix.lock();
            let timer = posix_timer(&mut posix, a.timer)?;
            let now = posix_now(process, timer);
            let (value_ns, interval_ns) = left(timer, now);
            let results =
                process::TimerGetResults { value_ns, interval_ns, overrun: timer.overrun };
            drop(posix);
            answer(label, process::TimerGetResults::WORDS, results.encode())
        }
        process::TIMER_DELETE => {
            let a = process::TimerDeleteArgs::decode(args)?;
            let mut posix = process.posix.lock();
            posix_timer(&mut posix, a.timer)?;
            delete(process, &mut posix, a.timer as usize);
            drop(posix);
            answer(label, 0, [0; 8])
        }
        _ => Err(error(Kernel::NoSuchMethod)),
    }
}

/// POSIX timer `number` of `posix`'s, if it has one.
fn posix_timer(posix: &mut PosixState, number: u32) -> Result<&mut PosixTimer> {
    let len = posix.posix_timers.len();
    if number as usize >= len {
        return Err(Kernel::InvalidArgument.status(0));
    }
    // A number the processor guesses in range, while the check is still to
    // be done, is timer 0 meanwhile (Spectre v1, ADR 0790).
    posix.posix_timers[nospec::index(number as usize, len)]
        .as_mut()
        .ok_or(Kernel::InvalidArgument.status(0))
}

/// `timer_create`: makes a POSIX timer of `process`'s and returns its
/// number.
fn create(
    process: &ProcessRef,
    clock: ClockKind,
    notify: TimerNotify,
    signal: u32,
    value: u64,
    thread: u64,
) -> Result<u32> {
    // The clocks Linux has timers on, but the thread's CPU time.
    if !matches!(
        clock,
        ClockKind::Realtime | ClockKind::Monotonic | ClockKind::Boottime | ClockKind::Process
    ) {
        return Err(Kernel::InvalidArgument.status(0));
    }
    if matches!(notify, TimerNotify::Signal | TimerNotify::Thread)
        && (signal == 0 || signal > SIGNALS)
    {
        return Err(Kernel::InvalidArgument.status(2));
    }
    if notify == TimerNotify::Thread && find_thread(process, thread).is_none() {
        return Err(Kernel::InvalidArgument.status(4));
    }
    let timer = PosixTimer {
        clock,
        notify,
        signal,
        value,
        thread,
        timer: Timer::OFF,
        counts_sleep: clock == ClockKind::Boottime,
        fired: false,
        overrun: 0,
    };
    let mut posix = process.posix.lock();
    let timers = &mut posix.posix_timers;
    let number = match timers.iter().position(Option::is_none) {
        Some(free) => free,
        None => {
            if timers.len() >= TIMERS_MAX as usize {
                return Err(error(Kernel::WouldBlock));
            }
            timers.try_reserve(1).map_err(|_| error(Kernel::NoMemory))?;
            // Room was reserved above.
            let _ = timers.push_within_capacity(None);
            timers.len() - 1
        }
    };
    timers[number] = Some(match notify {
        TimerNotify::Alarm => PosixTimer {
            notify: TimerNotify::Signal,
            signal: SIGALRM,
            value: number as u64,
            ..timer
        },
        _ => timer,
    });
    Ok(number as u32)
}

/// What is left of `timer` at `now` (0: it is not set), and its interval.
fn left(timer: &mut PosixTimer, now: u64) -> (u64, u64) {
    timer.catch_up(now);
    let mut next = timer.timer;
    if timer.fired {
        // Its next expiry, had it not waited for its signal to be taken.
        next.next_after(now, 0);
    }
    // A timer due now is still a little way off.
    let left = if next.expires == 0 { 0 } else { next.expires.saturating_sub(now).max(1) };
    (left, timer.timer.interval)
}

/// `timer_settime`: sets POSIX timer `number` of `process`'s, as
/// radix-process(2) says, and returns what was left of it and its
/// interval.
fn set_posix(
    process: &ProcessRef,
    number: u32,
    absolute: bool,
    value_ns: u64,
    interval_ns: u64,
) -> Result<(u64, u64)> {
    let armed = if value_ns != 0 {
        start()?;
        Some(register(process)?)
    } else {
        None
    };
    let wall = <Arch as radix_hal::Timer>::wall_clock_ns().unwrap_or(0);
    let offsets = process.clock_offsets();
    let (old, look_by) = {
        let mut posix = process.posix.lock();
        let timer = posix_timer(&mut posix, number)?;
        let now = posix_now(process, timer);
        let old = left(timer, now);
        timer.counts_sleep =
            timer.clock == ClockKind::Boottime || absolute && timer.clock == ClockKind::Realtime;
        let now = posix_now(process, timer);
        let expires = match (absolute, timer.clock) {
            (false, _) => now.saturating_add(value_ns),
            // The wall clock's time, on the boot time clock as it reads now.
            (true, ClockKind::Realtime) => now.saturating_add(value_ns.saturating_sub(wall)),
            // A time on the number space's clock (ADR 0956); CPU time is
            // the process's own.
            (true, clock) => offsets.from_process(clock, value_ns),
        };
        timer.timer = if value_ns == 0 {
            Timer::OFF
        } else {
            Timer { expires: expires.max(1), interval: interval_ns }
        };
        timer.fired = false;
        timer.overrun = 0;
        (old, timer.look_by(now))
    };
    drop(armed);
    changed_by(look_by);
    Ok(old)
}

/// Deletes POSIX timer `number` of `process`'s, whose POSIX state is
/// `posix`, and its signals that are pending (more than one if it was set
/// again while one was).
fn delete(process: &ProcessObject, posix: &mut PosixState, number: usize) {
    let len = posix.posix_timers.len();
    if number >= len {
        return;
    }
    // A number the processor guesses in range is timer 0 meanwhile (Spectre
    // v1, ADR 0790).
    let Some(timer) = posix.posix_timers[nospec::index(number, len)].take() else { return };
    let info = timer.info(number);
    match timer.notify {
        TimerNotify::Signal => while posix.pending.remove(timer.signal, &info) {},
        TimerNotify::Thread => {
            if let Some((_, user)) = find_thread(process, timer.thread) {
                let mut signals = user.signals.lock();
                while signals.pending.remove(timer.signal, &info) {}
            }
        }
        // A timer with no signal, or one made as Signal.
        TimerNotify::None | TimerNotify::Alarm => {}
    }
}

/// Deletes every POSIX timer of `process`'s, whose POSIX state is
/// `posix` (`exec`).
pub fn delete_all(process: &ProcessObject, posix: &mut PosixState) {
    for number in 0..posix.posix_timers.len() {
        delete(process, posix, number);
    }
    posix.posix_timers.clear();
}

/// `signal`, carrying `info`, was taken from `process`, whose POSIX state
/// is `posix`, or from one of its threads: if it is a POSIX timer's, its
/// overrun goes in it, and the timer is set again for the expiry after
/// now, as is the real interval timer if it waited for its signal to be
/// taken. Returns what it carries now. Called with the process's lock held
/// (and no thread's).
pub fn taken(process: &ProcessObject, posix: &mut PosixState, signal: u32, mut info: Info) -> Info {
    if signal == SIGALRM && info.code == SI_KERNEL {
        if let Some(expires) = posix.timers[0].taken(sched::now_ns()) {
            changed_by(expires);
        }
    } else if signal == SIGALRM && posix.timers[0].expires != 0 {
        // Another's SIGALRM stood in its way: the thread looks again, and
        // sends its own if it is due.
        changed_by(posix.timers[0].expires);
    }
    if info.code != SI_TIMER {
        return info;
    }
    let number = info.pid as usize;
    let Some(Some(timer)) = posix.posix_timers.get_mut(number) else { return info };
    if !timer.fired || timer.signal != signal || timer.info(number) != info {
        return info;
    }
    timer.fired = false;
    let mut overrun = 0;
    if timer.timer.expires != 0 {
        let now = posix_now(process, timer);
        overrun = timer.timer.next_after(now, 0).min(OVERRUN_MAX);
        changed_by(timer.look_by(now));
    }
    timer.overrun = overrun as u32;
    info.pid |= overrun << 32;
    info
}

/// The signals of `set` were dropped where they were pending in
/// `process`, whose POSIX state is `posix`, or in one of its threads: a
/// timer whose signal went is set again, as if it had been taken with
/// nothing missed. Called with the process's lock held (and no thread's).
pub fn discarded(process: &ProcessObject, posix: &mut PosixState, set: u64) {
    if set == 0 {
        return;
    }
    let now = sched::now_ns();
    let alarm = bit(SIGALRM) & set & !posix.pending.set() != 0 && posix.timers[0].expires <= now;
    let mut again = alarm && posix.timers[0].dropped(now).is_some();
    for number in 0..posix.posix_timers.len() {
        let Some(timer) = posix.posix_timers[number] else { continue };
        if !timer.fired || bit(timer.signal) & set == 0 {
            continue;
        }
        let info = timer.info(number);
        let pending = match timer.notify {
            TimerNotify::Thread => find_thread(process, timer.thread)
                .is_some_and(|(_, user)| user.signals.lock().pending.holds(timer.signal, &info)),
            _ => posix.pending.holds(timer.signal, &info),
        };
        if pending {
            continue;
        }
        let now = posix_now(process, &timer);
        if let Some(timer) = posix.posix_timers[number].as_mut() {
            timer.fired = false;
            if timer.timer.expires != 0 {
                timer.timer.next_after(now, now.saturating_add(DROPPED_NS));
                again = true;
            }
        }
    }
    if again {
        changed();
    }
}

/// The list of [`ARMED`], locked.
type ArmedGuard = MutexGuard<'static, Option<Vec<Weak<ProcessObject, Kmalloc>, Kmalloc>>>;

/// Puts `process` in [`ARMED`], unless it is there, and returns the list
/// still locked: the caller sets the timer before letting go of it.
/// Otherwise the timer thread, which takes a process whose timers are
/// all off out of the list under the same lock ([`unregister`]), could
/// look at its timers before the new one is set and take it out after it
/// was put in, and the timer would never expire.
fn register(process: &ProcessRef) -> Result<ArmedGuard> {
    let mut armed = ARMED.lock();
    let list = armed.get_or_insert_with(|| Vec::new_in(kmalloc()));
    if list.iter().any(|weak| core::ptr::eq(weak.as_ptr(), Arc::as_ptr(process))) {
        return Ok(armed);
    }
    list.retain(|weak| weak.strong_count() > 0);
    list.try_reserve(1).map_err(|_| Kernel::NoMemory.status(0))?;
    // Room was reserved above.
    let _ = list.push_within_capacity(Arc::downgrade(process));
    Ok(armed)
}

/// Starts the timer thread, once.
fn start() -> Result<()> {
    // Read first: every setitimer comes here.
    if STARTED.load(Ordering::Acquire) || STARTED.swap(true, Ordering::AcqRel) {
        return Ok(());
    }
    match sched::spawn("timers", run, 0, Options::new().policy(Policy::Fair { nice: -5 })) {
        Ok(_) => Ok(()),
        Err(err) => {
            STARTED.store(false, Ordering::Release);
            error!("User: could not start the timer thread: {err}");
            Err(Kernel::NoMemory.status(0))
        }
    }
}

/// The timer thread.
fn run(_: usize) {
    loop {
        let seen = CHANGES.load(Ordering::SeqCst);
        let deadline = expire_due();
        // Before the wait reads CHANGES ([`NEXT_LOOK`]).
        NEXT_LOOK.store(deadline.unwrap_or(u64::MAX), Ordering::SeqCst);
        let changed = || CHANGES.load(Ordering::SeqCst) != seen;
        match deadline {
            Some(deadline) => {
                wait::wait_until_or_timeout(changes_key(), "timers", deadline, changed);
            }
            None => wait::wait_until(changes_key(), "timers", changed),
        }
    }
}

/// A POSIX timer's signal to send.
#[derive(Clone, Copy)]
struct Fire {
    /// The timer's number.
    number: usize,
    /// Its signal.
    signal: u32,
    /// The thread to send it to, for TimerNotify::Thread.
    thread: Option<u64>,
    /// What the signal carries.
    info: Info,
}

/// How many POSIX timers of one process the thread sends signals for in
/// one look (more are sent at once after).
const FIRES: usize = 8;

/// Sends the signal of every timer that has expired, sets it again, and
/// returns when the thread must look next (`None`: when a timer is set).
fn expire_due() -> Option<u64> {
    let mut processes = Vec::new_in(kmalloc());
    {
        let mut armed = ARMED.lock();
        let list = armed.as_mut()?;
        list.retain(|weak| weak.strong_count() > 0);
        if processes.try_reserve(list.len()).is_err() {
            // Look again soon.
            return Some(sched::now_ns().saturating_add(CPU_TICK_NS));
        }
        for process in list.iter().filter_map(Weak::upgrade) {
            // Room was reserved above.
            let _ = processes.push_within_capacity(process);
        }
    }
    let mut next = u64::MAX;
    for process in &processes {
        let (real, boot) = (sched::now_ns(), crate::sleep::boot_ns());
        let cpu = cpu_ns(process);
        let user = process.cpu_times().0;
        let mut fired = [false; 3];
        // When the real interval timer that fires expires after that.
        let mut real_next = u64::MAX;
        let mut fires = [None; FIRES];
        let mut count = 0;
        let mut armed = false;
        {
            let mut posix = process.posix.lock();
            let pending = posix.pending.set() & bit(SIGALRM) != 0;
            match posix.timers[0].look(real, pending) {
                Look::Off | Look::Held => {}
                Look::At(expires) => next = next.min(expires),
                Look::Fire => {
                    fired[0] = true;
                    real_next = look_by(posix.timers[0].expires, None);
                }
            }
            armed |= posix.timers[0].expires != 0;
            for (index, timer) in posix.timers.iter_mut().enumerate().skip(1) {
                if timer.expires == 0 {
                    continue;
                }
                let now = [real, user, cpu][index];
                if now >= timer.expires {
                    fired[index] = true;
                    // Missed expiries count once.
                    timer.next_after(now, 0);
                }
                if timer.expires != 0 {
                    armed = true;
                    next = next.min(cpu_look_by(real, now, timer.expires));
                }
            }
            for (number, slot) in posix.posix_timers.iter_mut().enumerate() {
                let Some(timer) = slot.as_mut().filter(|timer| timer.set()) else { continue };
                // One that waits for its signal to be taken is set again
                // then, and watched again.
                armed = true;
                if timer.fired {
                    continue;
                }
                let now = if timer.on_cpu_time() {
                    cpu
                } else if timer.counts_sleep {
                    boot
                } else {
                    real
                };
                if now >= timer.timer.expires && count < FIRES {
                    timer.fired = true;
                    if timer.timer.interval == 0 {
                        timer.timer = Timer::OFF;
                    }
                    let thread = (timer.notify == TimerNotify::Thread).then_some(timer.thread);
                    fires[count] = Some(Fire {
                        number,
                        signal: timer.signal,
                        thread,
                        info: timer.info(number),
                    });
                    count += 1;
                } else if now >= timer.timer.expires {
                    // No room to send it this time: at once, next time.
                    next = real;
                } else {
                    next = next.min(timer.look_by(now));
                }
            }
        }
        for (index, _) in fired.iter().enumerate().filter(|(_, fired)| **fired) {
            let info = Info { code: SI_KERNEL, errno: 0, pid: 0, status: 0 };
            let sent = signal::send_process(process, ITIMER_SIGNALS[index], info);
            if index == 0 && sent != Sent::Queued {
                let again = process.posix.lock().timers[0].dropped(sched::now_ns());
                real_next = again.unwrap_or(u64::MAX);
            }
        }
        next = next.min(real_next);
        for fire in fires.iter().flatten() {
            if send(process, fire) != Sent::Queued {
                dropped(process, fire.number);
                next = next.min(sched::now_ns().saturating_add(DROPPED_NS));
            }
        }
        if !armed {
            unregister(process);
        }
    }
    (next != u64::MAX).then_some(next)
}

/// Sends the signal of `fire`, a POSIX timer of `process`'s.
fn send(process: &ProcessRef, fire: &Fire) -> Sent {
    match fire.thread {
        None => signal::send_process(process, fire.signal, fire.info),
        Some(number) => match find_thread(process, number) {
            Some((thread, user)) => signal::send_thread(&thread, &user, fire.signal, fire.info),
            None => Sent::Dropped,
        },
    }
}

/// The signal of `process`'s POSIX timer `number` was not queued: the
/// timer is set again, as if it had been taken with nothing missed.
fn dropped(process: &ProcessRef, number: usize) {
    let mut posix = process.posix.lock();
    let Some(Some(timer)) = posix.posix_timers.get(number).copied() else { return };
    if !timer.fired {
        return;
    }
    let now = posix_now(process, &timer);
    if let Some(Some(timer)) = posix.posix_timers.get_mut(number) {
        timer.fired = false;
        if timer.timer.expires != 0 {
            timer.timer.next_after(now, now.saturating_add(DROPPED_NS));
        }
    }
}

/// Takes `process` out of [`ARMED`], unless a timer of its was set again
/// meanwhile.
fn unregister(process: &ProcessRef) {
    let mut armed = ARMED.lock();
    let Some(list) = armed.as_mut() else { return };
    {
        let posix = process.posix.lock();
        if posix.timers.iter().any(|timer| timer.expires != 0)
            || posix.posix_timers.iter().flatten().any(PosixTimer::set)
        {
            return;
        }
    }
    list.retain(|weak| !core::ptr::eq(weak.as_ptr(), Arc::as_ptr(process)));
}
