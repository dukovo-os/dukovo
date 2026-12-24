// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The methods of the power capability (Phase 9, radix-power(2)): what
//! Spark calls at the end of an ordered shutdown to turn the machine off,
//! restart it or halt it, and how it hears the power button (Phase 11,
//! ADR 0142).
//!
//! [`start`] asks uACPI for the button when it runs the firmware's AML
//! (ADR 0200), or else the platform. Its presses come in an interrupt
//! handler, which counts them and wakes the `power` thread; the
//! thread signals the notification Spark gave `notify_button`, which
//! cannot be done with interrupts masked. The watchdog's methods go to
//! [`crate::watchdog`] (ADR 0143).
//!
//! Spark says when an ordered shutdown begins (`begin_shutdown`, ADR
//! 0932): the kernel log then goes out on every serial console, those a
//! sign-in has open too ([`crate::serial::log_to_open_lines`]), and the
//! last line before a restart or a halt leaves each port before the
//! machine ends.
//!
//! The host of a virtual machine asks it to shut down ([`host_asked`]) as
//! a press of the button, or to restart ([`host_asked_restart`], ADR 0424)
//! through the notification Spark gave `notify_restart`.
//!
//! A thermal zone past its critical trip point ([`overheated`], ADR 0203)
//! reaches Spark as a press of the button, and the thread powers the
//! machine off itself if it is still on [`OVERHEAT_GRACE_NS`] later. A
//! UPS whose battery is low ([`battery_low`], ADR 0741) does the same,
//! with [`BATTERY_GRACE_NS`].
//!
//! While the machine ends, the thread watches that it comes on ([`watch`],
//! ADR 0939): one that hangs, as when a wait is never ended, says where
//! each thread waits and is ended all the same. A server's NMI button has
//! it say so at any time ([`answer_nmi`]). The `stuck-end` boot test covers
//! both.
//!
//! `sleep` puts the machine to sleep ([`crate::sleep`], ADR 1180). A press
//! of the button then wakes it, and does nothing else.

use core::fmt::Write;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use radix_abi::errors::Kernel;
use radix_abi::power::{
    self as abi, BeginShutdownArgs, HaltArgs, NotifyButtonArgs, NotifyRestartArgs, PetWatchdogArgs,
    PowerOffArgs, RestartArgs, SleepArgs, SleepResults, StartWatchdogArgs, StartWatchdogResults,
    StopWatchdogArgs, WakeReason,
};
use radix_abi::process::ClockKind;
use radix_cap::{Capability, ObjectKind, Rights};
use radix_hal::{Cpu, Devices, Platform, Smp, Timer};
use radix_klog::crashlog::Ending;
use radix_klog::{error as log_error, info, warn};
use radix_sync::{Once, SpinLock};

use super::methods::{Answer, answer};
use super::notify::NotificationRef;
use super::objects;
use super::{Result, UserRef, cap_error, error};
use crate::fs::disk;
use crate::sched::{self, Options, Policy, ThreadRef};
use crate::sleep::{self, Refused, Slept};
use crate::{Arch, console, crashlog, watchdog};

/// How long Spark has to power the machine off once a thermal zone is past
/// its critical trip point, before the kernel does, as Linux's
/// `hw_protection_shutdown` waits.
pub const OVERHEAT_GRACE_NS: u64 = 30_000_000_000;
/// How long Spark has to power the machine off once a UPS says its
/// battery is low, before the kernel does: longer than for heat, as the
/// services of a server may take a while to stop, and within the minutes
/// a UPS's low battery still leaves.
pub const BATTERY_GRACE_NS: u64 = 60_000_000_000;
/// How long the end of the machine may go without a step done
/// ([`came_on`]) or a read or write of a disk finished, before the kernel
/// takes it to hang: as long as systemd gives a service to stop, and longer
/// than any step takes that goes well. The longest is a MegaRAID
/// controller's, which has 60 s to write out its cache.
const STUCK_NS: u64 = 90_000_000_000;
/// How often the thread looks whether the end came on.
const LOOK_NS: u64 = 1_000_000_000;
/// How long after its answer to an NMI the thread answers no other, as
/// failing hardware may send them without end.
const NMI_PAUSE_NS: u64 = 60_000_000_000;

/// Whether the platform hears the power button.
static HEARD: AtomicBool = AtomicBool::new(false);
/// When the kernel powers an overheated machine, or one whose UPS's
/// battery is low, off itself; 0 while none is.
static END_DEADLINE: AtomicU64 = AtomicU64::new(0);
/// Whether the deadline is a UPS's, not heat's.
static BATTERY_LOW: AtomicBool = AtomicBool::new(false);
/// Presses of the button so far, and those passed on.
static PRESSES: AtomicU64 = AtomicU64::new(0);
static PASSED: AtomicU64 = AtomicU64::new(0);
/// Whether the host is behind one of those presses ([`host_asked`]).
static BY_HOST: AtomicBool = AtomicBool::new(false);
/// The notification `notify_button` set, and the bits to set.
static BUTTON: SpinLock<Option<(NotificationRef, u64)>> = SpinLock::new(None);
/// Restarts the host asked for so far, and those passed on.
static RESTARTS: AtomicU64 = AtomicU64::new(0);
static RESTARTS_PASSED: AtomicU64 = AtomicU64::new(0);
/// The notification `notify_restart` set, and the bits to set.
static RESTART: SpinLock<Option<(NotificationRef, u64)>> = SpinLock::new(None);
static THREAD: Once<ThreadRef> = Once::new();
/// The end the machine is coming to, for the thread to watch.
static UNDER_WAY: SpinLock<Option<UnderWay>> = SpinLock::new(None);
/// The steps of an end done so far.
static STEPS: AtomicU64 = AtomicU64::new(0);
/// An NMI nothing expected waits for its answer.
static NMI_CAME: AtomicBool = AtomicBool::new(false);

/// What ends the machine: a method of the power capability.
#[derive(Clone, Copy)]
enum End {
    PowerOff,
    Restart,
    Halt,
}

/// An end that a thread is bringing about.
#[derive(Clone)]
struct UnderWay {
    end: End,
    thread: ThreadRef,
    /// How long it may go without coming on.
    patience_ns: u64,
}

/// Starts the thread, then the power button.
pub fn start() {
    // Held until it is kept, so that a press that comes as it starts
    // wakes it.
    let options = Options::new().held().policy(Policy::Fair { nice: -5 });
    match sched::spawn("power", run, 0, options) {
        Ok(thread) => {
            let _ = THREAD.set(thread.clone());
            sched::release(&thread);
            Arch::set_unexpected_nmi_handler(nmi_came);
        }
        Err(err) => {
            log_error!("Power: could not start the thread that passes the power button on: {err}");
            return;
        }
    }
    // uACPI owns the SCI when it runs, so the platform's own button would
    // fight it for the interrupt.
    let button = if crate::acpi::running() {
        crate::acpi::power_button(pressed)
    } else {
        Arch::start_power_button(pressed).map(|name| {
            let mut line = crate::acpi::devices::Line::new();
            let _ = line.write_str(name);
            line
        })
    };
    match button {
        Some(name) => {
            HEARD.store(true, Ordering::Release);
            info!("Power: {} asks Spark to power the machine off", name.as_str());
        }
        None => info!("Power: no power button the kernel can hear; the firmware keeps it"),
    }
}

/// The host asks the machine to shut down (Hyper-V's shutdown service,
/// ADR 0423, or VMware's Shut Down Guest, ADR 0424): Spark is asked to
/// power it off, as for a press of the power button.
pub fn host_asked() {
    info!("Power: the host asks the machine to shut down; Spark is asked to power it off");
    BY_HOST.store(true, Ordering::Release);
    pressed();
}

/// The host asks the machine to restart (VMware's Restart Guest,
/// ADR 0424): Spark is asked to restart it, as reboot(8) does.
pub fn host_asked_restart() {
    info!("Power: the host asks the machine to restart; Spark is asked to restart it");
    RESTARTS.fetch_add(1, Ordering::AcqRel);
    if let Some(thread) = THREAD.get() {
        sched::wake(thread);
    }
}

/// The platform's interrupt handler: one more press.
fn pressed() {
    PRESSES.fetch_add(1, Ordering::AcqRel);
    if let Some(thread) = THREAD.get() {
        sched::wake(thread);
    }
}

/// The platform's interrupt after an NMI nothing expected: once on each CPU
/// it came to.
fn nmi_came() {
    if !NMI_CAME.swap(true, Ordering::AcqRel)
        && let Some(thread) = THREAD.get()
    {
        sched::wake(thread);
    }
}

/// Says where each thread waits if an NMI asks for it, as a person or a test
/// sends one to a machine that seems to hang.
fn answer_nmi() {
    static NEXT_NS: AtomicU64 = AtomicU64::new(0);
    if !NMI_CAME.load(Ordering::Acquire) {
        return;
    }
    if Arch::now_ns() >= NEXT_NS.load(Ordering::Relaxed) {
        warn!("Power: an NMI came that nothing expected; this log says where each thread waits:");
        sched::write_waits(None, &mut |line| warn!("Power: {line}"));
        sched::write_queues(&mut |line| warn!("Power: {line}"));
        warn!("Power: the answer to the NMI ends here");
        NEXT_NS.store(Arch::now_ns().saturating_add(NMI_PAUSE_NS), Ordering::Relaxed);
    }
    // Only now, so that it has answered every CPU's.
    NMI_CAME.store(false, Ordering::Release);
}

/// A thermal zone, `zone`, is past its critical trip point: Spark is asked
/// to power the machine off, as for the power button, and the `power`
/// thread does it if Spark has not within [`OVERHEAT_GRACE_NS`].
pub fn overheated(zone: &str) {
    if set_deadline(OVERHEAT_GRACE_NS) {
        info!("Power: {zone} is too hot; asking Spark to power the machine off");
    }
}

/// The UPS `ups` runs the machine on its battery, which is low: Spark is
/// asked to power the machine off, as for the power button, and the
/// `power` thread does it if Spark has not within [`BATTERY_GRACE_NS`].
pub fn battery_low(ups: &str) {
    if set_deadline(BATTERY_GRACE_NS) {
        BATTERY_LOW.store(true, Ordering::Release);
        info!("Power: {ups}'s battery is low; asking Spark to power the machine off");
    }
}

/// Sets when the kernel powers the machine off itself, `grace` from now,
/// and wakes the thread; false if that is set already.
fn set_deadline(grace: u64) -> bool {
    let deadline = Arch::now_ns().saturating_add(grace).max(1);
    if END_DEADLINE.compare_exchange(0, deadline, Ordering::AcqRel, Ordering::Acquire).is_err() {
        return false;
    }
    if let Some(thread) = THREAD.get() {
        sched::wake(thread);
    }
    true
}

/// Tells Spark of a press of the button. Returns whether it listens.
fn tell_spark() -> bool {
    signal(&BUTTON)
}

/// Signals the notification `listener` holds, if it holds one. Returns
/// whether it did.
fn signal(listener: &SpinLock<Option<(NotificationRef, u64)>>) -> bool {
    let listener = listener.lock().clone();
    match listener {
        Some((notification, badge)) => {
            notification.notify(badge);
            true
        }
        None => false,
    }
}

fn run(_: usize) {
    let mut end_told = false;
    loop {
        answer_nmi();
        let under_way = UNDER_WAY.lock().clone();
        if let Some(under_way) = under_way {
            watch(&under_way);
        }
        let presses = PRESSES.load(Ordering::Acquire);
        if PASSED.swap(presses, Ordering::AcqRel) != presses {
            // A press that wakes the machine does only that; a host that
            // asks for a shutdown wants one all the same.
            let by_host = BY_HOST.swap(false, Ordering::AcqRel);
            let reason = if by_host { WakeReason::System } else { WakeReason::PowerButton };
            let woke = sleep::wake(reason);
            info!("Power: the power button was pressed");
            if (by_host || !woke) && !tell_spark() {
                warn!("Power: nothing listens for the power button");
            }
        }
        let restarts = RESTARTS.load(Ordering::Acquire);
        if RESTARTS_PASSED.swap(restarts, Ordering::AcqRel) != restarts {
            sleep::wake(WakeReason::System);
            if !signal(&RESTART) {
                warn!("Power: nothing listens for the host's restarts");
            }
        }
        let deadline = END_DEADLINE.load(Ordering::Acquire);
        if deadline == 0 {
            sched::block("power");
            continue;
        }
        if !end_told {
            end_told = true;
            sleep::wake(WakeReason::System);
            if !tell_spark() {
                // The kernel ends the machine itself, so it shows it on
                // every serial console, as Spark has it shown.
                crate::serial::log_to_open_lines();
                log_error!("Power: nothing listens for the power button; powering off at once");
                forced_power_off();
            }
        } else if Arch::now_ns() >= deadline {
            let (grace, why) = if BATTERY_LOW.load(Ordering::Acquire) {
                (BATTERY_GRACE_NS, "its UPS's battery was low")
            } else {
                (OVERHEAT_GRACE_NS, "it overheated")
            };
            crate::serial::log_to_open_lines();
            log_error!(
                "Power: the machine is still on {} s after {why}; powering it off",
                grace / 1_000_000_000
            );
            forced_power_off();
        }
        sched::block_until(deadline, "power");
    }
}

/// Powers an overheated machine, or one whose UPS's battery is low, off
/// without Spark, as the method does once Spark has stopped everything;
/// halts it if the firmware cannot.
fn forced_power_off() -> ! {
    watchdog::ending(false);
    wind_down();
    power_off_or_halt()
}

/// Watches the end `under_way` until its thread gives it up, as when the
/// firmware cannot power the machine off. If it hangs, says where each
/// thread waits, for whoever looks for the cause, and ends the machine
/// without the steps left. A filesystem not written back by then is as a
/// power cut would leave it. The deadline of a machine that is too hot does
/// not count meanwhile, as this end does what the thread would do for it.
fn watch(under_way: &UnderWay) {
    let mut progress = progress_of_the_end();
    let mut came_on_ns = Arch::now_ns();
    while UNDER_WAY.lock().is_some() {
        sched::block_until(Arch::now_ns().saturating_add(LOOK_NS), "power");
        answer_nmi();
        let (progress_now, now) = (progress_of_the_end(), Arch::now_ns());
        if progress_now != progress {
            (progress, came_on_ns) = (progress_now, now);
        } else if now.saturating_sub(came_on_ns) >= under_way.patience_ns {
            end_stuck_machine(under_way);
        }
    }
}

/// A number that changes whenever the end of the machine comes on.
fn progress_of_the_end() -> u64 {
    [&STEPS, &disk::READS, &disk::WRITES].iter().map(|count| count.load(Ordering::Relaxed)).sum()
}

/// A step of the machine's end is done.
pub fn came_on() {
    STEPS.fetch_add(1, Ordering::Relaxed);
}

/// Ends a machine whose end hangs, once the log says where.
fn end_stuck_machine(under_way: &UnderWay) -> ! {
    let what = match under_way.end {
        End::PowerOff => "power-off",
        End::Restart => "restart",
        End::Halt => "halt",
    };
    log_error!(
        "Power: the {what} has come no further for {} s; the machine ends without the rest of it, \
         once this log says where each thread waits",
        under_way.patience_ns / 1_000_000_000
    );
    // The thread that hangs comes last: the next boot's log has only the
    // last lines of this one's.
    sched::write_waits(Some(&under_way.thread), &mut |line| warn!("Power: {line}"));
    sched::write_queues(&mut |line| warn!("Power: {line}"));
    sched::write_wait(&under_way.thread, &mut |line| warn!("Power: {line}"));
    match under_way.end {
        End::PowerOff => power_off_or_halt(),
        // The crash log is not told of a restart, so the next boot's log
        // has this one's last lines.
        End::Restart => restart(),
        End::Halt => halt(),
    }
}

/// Brings the machine to `end`: writes the filesystems back, quiets the
/// devices and ends it, while the `power` thread watches that it comes on.
/// Returns only if the machine cannot be powered off.
fn bring_about(end: End, patience_ns: u64) {
    if let (Some(thread), Some(watcher)) = (sched::current(), THREAD.get()) {
        *UNDER_WAY.lock() = Some(UnderWay { end, thread, patience_ns });
        sched::wake(watcher);
    }
    watchdog::ending(matches!(end, End::Halt));
    wind_down();
    match end {
        End::PowerOff => power_off(),
        End::Restart => {
            crashlog::set_ending(Ending::Restarted);
            restart()
        }
        End::Halt => halt(),
    }
    *UNDER_WAY.lock() = None;
}

/// Writes the filesystems back and quiets the disks and USB, before the
/// machine ends.
fn wind_down() {
    if let Some(vfs) = crate::fs::vfs()
        && let Err(err) = vfs.sync_all()
    {
        warn!("Power: a filesystem could not write back its changes: {err}");
    }
    came_on();
    disk::shutdown();
    crate::usb::shutdown();
    crate::input::shutdown_mouse();
    // The screens are the log's again, whatever program held them, so the
    // last lines show.
    crate::display::shutdown();
    console::give_back();
    // As do the serial ports besides COM1, which a thread sends to.
    crate::serial::flush();
    came_on();
}

/// Powers the machine off, through the firmware or else the platform.
/// Returns only if neither can.
fn power_off() {
    crate::acpi::power_off();
    Arch::power_off();
}

fn power_off_or_halt() -> ! {
    power_off();
    log_error!("Power: this machine cannot be powered off by the kernel; halting it");
    halt()
}

fn restart() -> ! {
    info!("Power: restarting");
    // The serial thread sends no more, and a reset drops what a port has
    // not sent.
    crate::serial::flush();
    Arch::reset()
}

fn halt() -> ! {
    info!("Power: the system is halted; it is safe to turn the machine off");
    // No thread runs from here on, so a screen that is sent the log is
    // sent this line now.
    crate::display::draw_log();
    crate::serial::flush();
    Arch::stop_other_cpus();
    Arch::halt()
}

/// `selftest=stuck-end`: powers the machine off while a thread keeps the
/// list of disks for good, as one does whose wake-up is lost.
pub fn selftest() {
    /// How long the test's end may go without coming on.
    const PATIENCE_NS: u64 = 3_000_000_000;
    static KEPT: AtomicBool = AtomicBool::new(false);

    fn keep_the_disks(_: usize) {
        disk::for_each(|_| {
            KEPT.store(true, Ordering::Release);
            loop {
                sched::block("stuck-end");
            }
        });
    }

    if let Err(err) = sched::spawn("stuck-end", keep_the_disks, 0, Options::new()) {
        log_error!("selftest stuck-end: failed; its thread did not start: {err}");
        return;
    }
    let deadline = Arch::now_ns().saturating_add(PATIENCE_NS);
    while !KEPT.load(Ordering::Acquire) {
        if Arch::now_ns() >= deadline {
            log_error!("selftest stuck-end: failed; there is no disk to keep");
            return;
        }
        sched::sleep_ns(1_000_000);
    }
    info!("selftest stuck-end: powering off while a thread keeps the list of disks for good");
    bring_about(End::PowerOff, PATIENCE_NS);
    log_error!("selftest stuck-end: failed; the machine is still on");
}

/// `sleep`: puts the machine to sleep for `user`'s program (ADR 1180).
#[inline(never)]
fn put_to_sleep(user: &UserRef, a: SleepArgs) -> Result<Answer> {
    info!("Power: `{}` asked to put the machine to sleep", user.process.name());
    let until = match a.until_ns {
        0 => 0,
        until => user.process.clock_offsets().from_process(ClockKind::Boottime, until).max(1),
    };
    let slept = sleep::sleep(until, a.low_percent).map_err(|refused| {
        error(match refused {
            Refused::NotSupported => Kernel::NotSupported,
            Refused::UnderWay => Kernel::Busy,
            Refused::NotFrozen => Kernel::WouldBlock,
        })
    })?;
    let Slept { reason, slept_ns, stood_ns } = slept;
    answer(abi::SLEEP, SleepResults::WORDS, SleepResults { reason, slept_ns, stood_ns }.encode())
}

/// A method of the power capability `cap`, called by `user`'s thread,
/// kept out of line, as [`super::methods::call`] says.
#[inline(never)]
pub fn method(user: &UserRef, cap: &Capability, label: u32, args: &[u64; 8]) -> Result<Answer> {
    let end = match label {
        abi::NOTIFY_BUTTON => {
            let a = NotifyButtonArgs::decode(args)?;
            cap.check(ObjectKind::Power, Rights::CONTROL).map_err(cap_error)?;
            let (notified, notification) =
                objects::notification(user.cspace, a.notification, Rights::SEND)?;
            if !HEARD.load(Ordering::Acquire) {
                return Err(error(Kernel::NotSupported));
            }
            *BUTTON.lock() = Some((notification, notified.badge()));
            return answer(label, 0, [0; 8]);
        }
        abi::NOTIFY_RESTART => {
            let a = NotifyRestartArgs::decode(args)?;
            cap.check(ObjectKind::Power, Rights::CONTROL).map_err(cap_error)?;
            let (notified, notification) =
                objects::notification(user.cspace, a.notification, Rights::SEND)?;
            *RESTART.lock() = Some((notification, notified.badge()));
            return answer(label, 0, [0; 8]);
        }
        abi::START_WATCHDOG => {
            let a = StartWatchdogArgs::decode(args)?;
            cap.check(ObjectKind::Power, Rights::CONTROL).map_err(cap_error)?;
            let name = user.process.name();
            let seconds = watchdog::start(a.seconds, name.as_str())
                .ok_or_else(|| error(Kernel::NotSupported))?;
            let restarted = watchdog::found().is_some_and(|found| found.restarted);
            let results = StartWatchdogResults { seconds, restarted };
            return answer(label, StartWatchdogResults::WORDS, results.encode());
        }
        abi::PET_WATCHDOG => {
            PetWatchdogArgs::decode(args)?;
            cap.check(ObjectKind::Power, Rights::CONTROL).map_err(cap_error)?;
            if !watchdog::pet() {
                return Err(error(Kernel::NotSupported));
            }
            return answer(label, 0, [0; 8]);
        }
        abi::STOP_WATCHDOG => {
            StopWatchdogArgs::decode(args)?;
            cap.check(ObjectKind::Power, Rights::CONTROL).map_err(cap_error)?;
            if !watchdog::stop(user.process.name().as_str()) {
                return Err(error(Kernel::NotSupported));
            }
            return answer(label, 0, [0; 8]);
        }
        abi::BEGIN_SHUTDOWN => {
            BeginShutdownArgs::decode(args)?;
            cap.check(ObjectKind::Power, Rights::CONTROL).map_err(cap_error)?;
            crate::serial::log_to_open_lines();
            return answer(label, 0, [0; 8]);
        }
        abi::SLEEP => {
            let a = SleepArgs::decode(args)?;
            cap.check(ObjectKind::Power, Rights::CONTROL).map_err(cap_error)?;
            return put_to_sleep(user, a);
        }
        abi::POWER_OFF => {
            PowerOffArgs::decode(args)?;
            End::PowerOff
        }
        abi::RESTART => {
            RestartArgs::decode(args)?;
            End::Restart
        }
        abi::HALT => {
            HaltArgs::decode(args)?;
            End::Halt
        }
        _ => return Err(error(Kernel::NoSuchMethod)),
    };
    cap.check(ObjectKind::Power, Rights::CONTROL).map_err(cap_error)?;
    let verb = match end {
        End::PowerOff => "power off",
        End::Restart => "restart",
        End::Halt => "halt",
    };
    info!("Power: `{}` asked to {verb} the machine; syncing the filesystems", user.process.name());
    bring_about(end, STUCK_NS);
    // The firmware gave no way to: the caller restarts or halts.
    warn!("Power: this machine cannot be powered off by the kernel");
    Err(error(Kernel::NotSupported))
}
