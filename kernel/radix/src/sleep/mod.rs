// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Putting the machine to sleep and waking it (ADR 1180): what the power
//! capability's `sleep` does, which Spark calls.
//!
//! The machine sleeps by doing nothing, as thoroughly as it can
//! (suspend-to-idle, which laptops are sold with as Modern Standby):
//! memory and every device stay powered, no program runs, and every CPU
//! rests in its deepest state with the kernel's clock standing still, so
//! that no timer wakes it. It takes no help from the firmware, works on
//! every machine, and wakes in the time a CPU needs to leave its idle
//! state. ACPI's S3, where memory alone stays powered, saves more, and
//! needs a graphics driver that can light the screen again afterwards.
//!
//! [`sleep`] runs on the thread that asks. It writes the filesystems back,
//! freezes every program ([`hold::freeze_all`]), has the devices rest
//! ([`devices`]), and then asks for one round of the clock standing still
//! after another (`radix_hal::standstill`, ADR 1181), until something
//! wakes the machine. An interrupt that is no reason to wake, such as a
//! battery's report that it has a percent less, ends a round, is handled
//! as ever, and the next round follows. Then all of it is undone in
//! reverse.
//!
//! Whatever is a reason to wake calls [`wake`] from its driver's thread:
//! the power button, the lid, a key ([`key`]), a UPS or a thermal zone
//! that wants the machine off. One that comes before the machine is asleep
//! calls the sleep off.
//!
//! The clock stops only once nothing is due for [`GATHER_NS`], as a wait
//! that short is a driver's in the middle of talking to its device, and
//! while no thread holds a [`Busy`], as those that run the firmware's AML
//! do. After [`PATIENCE`] rounds that did not come to it, short waits no
//! longer count: a thread that looks at something every few milliseconds
//! would keep the clock running all night.
//!
//! The log says `Power: going to sleep` and `Power: woken by`, with how
//! long the machine slept and for how much of it the clock stood. When
//! the two are far apart, something kept waking it: the interrupt counts
//! in `/kernel/interrupts` before and after say what.

pub mod devices;

use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};

use radix_abi::power::WakeReason;
use radix_hal::{Standstill, Timer};
use radix_klog::{info, warn};

use crate::acpi::devices as batteries;
use crate::sched::{self, wait};
use crate::user::hold;
use crate::user::memory::futex;
use crate::{Arch, fs, watchdog};

/// How long a round has to gather the CPUs, and how far off whatever is
/// due next must be for a CPU to join it.
const GATHER_NS: u64 = 50_000_000;
/// How many rounds in a row may fail to stop the clock before short waits
/// no longer count.
const PATIENCE: u32 = 20;
/// How long the programs have to stop.
const FREEZE_NS: u64 = 10_000_000_000;
/// How often the batteries are read while the machine sleeps, if it is to
/// wake for a low one: in ten minutes a sleeping laptop uses about a
/// percent.
const BATTERY_NS: u64 = 600_000_000_000;

/// Why the machine wakes: a [`WakeReason`], [`NO_REASON`] while it sleeps
/// on or is about to sleep, and [`AWAKE`] while nobody has asked it to. One
/// word, so that no reason is lost between the machine being asked and
/// what wakes it counting.
static WOKEN: AtomicU32 = AtomicU32::new(AWAKE);
const NO_REASON: u32 = u32::MAX;
const AWAKE: u32 = u32::MAX - 1;
/// The charge in percent at which a discharging battery wakes the machine
/// that sleeps, 0 for none.
static LOW_PERCENT: AtomicU32 = AtomicU32::new(0);
/// The round of the clock standing still that was last asked for.
static ROUND: AtomicU32 = AtomicU32::new(0);
/// Whether the round takes CPUs with something due soon.
static HURRIED: AtomicBool = AtomicBool::new(false);
/// How many times the machine has slept.
static TIMES: AtomicU64 = AtomicU64::new(0);
/// How many [`Busy`] there are.
static BUSY: AtomicUsize = AtomicUsize::new(0);

/// Why the machine did not go to sleep.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// Its clock cannot stand still.
    NotSupported,
    /// It is asleep, or on its way there, for another caller.
    UnderWay,
    /// A program did not stop within [`FREEZE_NS`].
    NotFrozen,
}

/// How the machine slept.
#[derive(Clone, Copy, Debug)]
pub struct Slept {
    pub reason: WakeReason,
    /// From when it was asked to until its programs run again, on the boot
    /// time clock: 0 if it was woken before they were frozen.
    pub slept_ns: u64,
    /// For how much of it the clock stood still.
    pub stood_ns: u64,
}

/// The boot time clock: the kernel's clock and the time it stood still.
pub fn boot_ns() -> u64 {
    sched::now_ns().saturating_add(Arch::stood_ns())
}

/// How many times the machine has slept, and what a wait for a time on a
/// clock that goes on meanwhile waits on, to be woken when that changes.
pub fn times() -> (u64, usize) {
    (TIMES.load(Ordering::Acquire), &raw const TIMES as usize)
}

/// Something is under way that the clock must not stop in the middle of,
/// for as long as this lives.
pub struct Busy(());

impl Busy {
    pub fn new() -> Busy {
        BUSY.fetch_add(1, Ordering::AcqRel);
        Busy(())
    }
}

impl Drop for Busy {
    fn drop(&mut self) {
        BUSY.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Whether the machine sleeps, or is on its way there or back.
pub fn is_asleep() -> bool {
    WOKEN.load(Ordering::Acquire) != AWAKE
}

/// `reason` is a reason to wake the machine. Returns whether it slept, or
/// was about to: what woke it has then done its work, and a press of the
/// power button does not turn the machine off as well. From a thread.
pub fn wake(reason: WakeReason) -> bool {
    // The first reason is the one that is reported.
    match WOKEN.compare_exchange(NO_REASON, reason as u32, Ordering::AcqRel, Ordering::Acquire) {
        Ok(_) => {
            wait::wake_all(key());
            true
        }
        Err(now) => now != AWAKE,
    }
}

/// A battery or an adapter was read anew, as one of them reported a
/// change: wakes the machine if it sleeps and is to wake for a battery so
/// low. From a thread.
pub fn supplies_were_read() {
    let low_percent = LOW_PERCENT.load(Ordering::Acquire);
    if low_percent > 0 && batteries::on_low_battery(low_percent) {
        wake(WakeReason::Battery);
    }
}

/// Why the machine is to wake, if it is.
fn woken() -> Option<WakeReason> {
    WakeReason::from_raw(WOKEN.load(Ordering::Acquire))
}

/// What the thread that sleeps waits on.
fn key() -> usize {
    &raw const ROUND as usize
}

/// Has this CPU, about to rest in its idle loop, join the round that
/// gathers, unless something is under way. Returns whether it did
/// (`Standstill::join_standstill`). With interrupts masked.
pub fn join() -> bool {
    BUSY.load(Ordering::Acquire) == 0 && Arch::join_standstill(HURRIED.load(Ordering::Relaxed))
}

/// Called by the idle loop of a CPU that found a round gathering, once it
/// no longer rests: lets the thread that asked for the round know if it is
/// over.
pub fn look() {
    if Arch::is_standstill_over(ROUND.load(Ordering::Acquire)) {
        wait::wake_all(key());
    }
}

/// Puts the machine to sleep until `until_ns` on the boot time clock (0
/// for no end), or until something wakes it: a battery that discharges and
/// has at most `low_percent` left among the reasons, unless that is 0.
/// Returns once every program runs again.
pub fn sleep(until_ns: u64, low_percent: u32) -> Result<Slept, Refused> {
    if !Arch::can_stand_still() {
        return Err(Refused::NotSupported);
    }
    let asked = WOKEN.compare_exchange(AWAKE, NO_REASON, Ordering::AcqRel, Ordering::Acquire);
    if asked.is_err() {
        return Err(Refused::UnderWay);
    }
    // Before anything that takes long: Spark, which pets the watchdog,
    // waits in this call.
    let watched = watchdog::pause();
    LOW_PERCENT.store(low_percent, Ordering::Release);
    let result = asleep(until_ns, low_percent);
    LOW_PERCENT.store(0, Ordering::Release);
    if watched {
        watchdog::resume();
    }
    WOKEN.store(AWAKE, Ordering::Release);
    result
}

/// [`sleep`], once nothing else can call it.
fn asleep(until_ns: u64, low_percent: u32) -> Result<Slept, Refused> {
    let (began, stood_before) = (boot_ns(), Arch::stood_ns());
    info!("Power: going to sleep");
    if let Some(vfs) = fs::vfs()
        && let Err(err) = vfs.sync_all()
    {
        warn!("Power: a filesystem could not write back its changes: {err}");
    }
    if let Err(name) = hold::freeze_all(FREEZE_NS, || woken().is_some()) {
        hold::thaw_all();
        if let Some(reason) = woken() {
            info!("Power: woken by {} before it slept", describe(reason));
            return Ok(Slept { reason, slept_ns: 0, stood_ns: 0 });
        }
        warn!(
            "Power: not asleep: `{}` did not stop within {} s",
            name.as_str(),
            FREEZE_NS / 1_000_000_000
        );
        return Err(Refused::NotFrozen);
    }
    devices::rest();
    let reason = rounds(until_ns, low_percent);
    devices::wake();
    let slept = Slept {
        reason,
        slept_ns: boot_ns().saturating_sub(began),
        stood_ns: Arch::stood_ns().saturating_sub(stood_before),
    };
    // The time of day and the boot time clock have moved on under the
    // timers and the waits set on them.
    TIMES.fetch_add(1, Ordering::AcqRel);
    wait::wake_all(times().1);
    futex::end_timed();
    fs::timer_file::clock_was_set();
    crate::user::posix::timer::slept();
    hold::thaw_all();
    info!(
        "Power: woken by {} after {} s of sleep; the clock stood for {} s of it",
        describe(reason),
        Seconds(slept.slept_ns),
        Seconds(slept.stood_ns)
    );
    Ok(slept)
}

/// Rests, round after round, until there is a reason to wake up.
fn rounds(until_ns: u64, low_percent: u32) -> WakeReason {
    let mut read_at = boot_ns().saturating_add(BATTERY_NS);
    let mut failed = 0;
    loop {
        if let Some(reason) = woken() {
            return reason;
        }
        let now = boot_ns();
        if until_ns != 0 && now >= until_ns {
            return WakeReason::Timer;
        }
        if low_percent > 0 {
            if now >= read_at {
                batteries::read_batteries_again();
                read_at = boot_ns().saturating_add(BATTERY_NS);
            }
            // What one reports of itself comes to `supplies_were_read`.
            if batteries::on_low_battery(low_percent) {
                return WakeReason::Battery;
            }
        }
        let due = [
            (until_ns != 0).then_some(until_ns),
            (low_percent > 0).then_some(read_at),
            crate::acpi::hook::due_ns(),
        ];
        let due = due.into_iter().flatten().min().unwrap_or(u64::MAX);
        let most = if due == u64::MAX { due } else { due.saturating_sub(now) };
        failed = if round(most, failed >= PATIENCE) { 0 } else { failed + 1 };
        crate::acpi::hook::run_due();
    }
}

/// Asks for one round of the clock standing still, for at most `most_ns`,
/// and waits until it is over. `hurried` has CPUs join it whatever is due
/// on them. Returns whether the clock stood.
fn round(most_ns: u64, hurried: bool) -> bool {
    let stood = Arch::stood_ns();
    HURRIED.store(hurried, Ordering::Relaxed);
    // The CPU that leads the round comes to its idle loop after it was
    // asked for: this thread runs on it until it waits.
    let were = <Arch as radix_hal::Cpu>::disable_interrupts();
    let round = Arch::ask_standstill(GATHER_NS, most_ns);
    ROUND.store(round, Ordering::Release);
    <Arch as radix_hal::Cpu>::restore_interrupts(were);
    wait::wait_until(key(), "asleep", || {
        Arch::is_standstill_over(round) || WOKEN.load(Ordering::Acquire) != NO_REASON
    });
    Arch::give_up_standstill(round);
    Arch::stood_ns() != stood
}

/// `reason`, as the log says it.
fn describe(reason: WakeReason) -> &'static str {
    match reason {
        WakeReason::Timer => "its timer",
        WakeReason::PowerButton => "the power button",
        WakeReason::Lid => "the lid",
        WakeReason::Key => "a key",
        WakeReason::Battery => "a low battery",
        WakeReason::System => "the machine",
    }
}

/// Nanoseconds as seconds with a tenth.
struct Seconds(u64);

impl core::fmt::Display for Seconds {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let tenths = self.0 / 100_000_000;
        write!(f, "{}.{}", tenths / 10, tenths % 10)
    }
}
