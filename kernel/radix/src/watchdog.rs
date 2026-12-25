// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The machine's hardware watchdog (Phase 11, ADR 0143), which restarts
//! the machine unless it is petted in time.
//!
//! [`find`] asks the platform for one at boot, after the PCI scan, and
//! logs whether it ended the boot before. Spark starts it through the
//! power capability and pets it from its loop, so a Spark that stops
//! responding, or a kernel that stops running it, restarts the machine.
//! Before the machine is powered off or restarted, [`ending`] gives it its
//! longest timeout, up to [`ENDING_SECONDS`], and the `power` thread pets it
//! whenever the end comes on (ADR 0947), so that a long write-back is not
//! cut short but a hung one still ends; before it is halted, it stops.
//! kdb pets it while it waits for a command ([`pet_from_kdb`]).
//! `/kernel/class/watchdog/watchdog0` shows its state, as Linux's sysfs
//! does.
//!
//! On a server the BMC's watchdog (ADR 0661) is taken before the
//! chipset's: it is the one firmware leaves working, where the chipset's
//! may be locked so that it never restarts, and its expiry is written to
//! the BMC's event log. [`crate::ipmi::find`] runs first, so that the BMC
//! is there to ask.
//!
//! The BMC may be busy for seconds, or restart for minutes, and Spark's
//! loop cannot wait for that. So [`pet`] only notes that Spark is alive,
//! and the thread `bmc-watchdog` tells the BMC. It pets for a call that
//! came since the last pet and for nothing else: a Spark that hangs, or a
//! kernel that runs no threads, still restarts the machine. What the BMC did
//! not take, a pet, a start or a stop, the thread tells it again until it
//! does. [`state`] is what the BMC took ([`radix_ipmi::watchdog`]), and is
//! read without a lock.

use core::sync::atomic::{AtomicU32, Ordering};

use radix_hal::{Devices, Watchdog};
use radix_ipmi::watchdog::Timer;
use radix_klog::{info, warn};
use radix_sync::{Mutex, Once};

use crate::{Arch, sched};

/// The longest timeout while the filesystems are written back at the end.
pub const ENDING_SECONDS: u32 = 600;
/// How long a halt, or the machine's sleep, waits at most for the BMC to stop
/// its watchdog, in nanoseconds: a message may take 5 seconds.
const LAST_WAIT_NS: u64 = 15_000_000_000;
/// The bit of [`SHOWN`] that says it runs.
const RUNS: u32 = 1 << 31;
/// And the one that says it may count, though nothing said that it runs.
const MAY_COUNT: u32 = 1 << 30;

/// Which watchdog it is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Provider {
    /// The platform's: the chipset's or the board's, through [`Arch`].
    Platform,
    /// The BMC's, through IPMI.
    Bmc,
}

/// The watchdog found, and whose it is.
static FOUND: Once<(Watchdog, Provider)> = Once::new();

/// Its timeout in seconds, as last set, with [`RUNS`] while it runs and
/// [`MAY_COUNT`] while it may reset the machine. Whoever reads it does not
/// wait for the BMC.
static SHOWN: AtomicU32 = AtomicU32::new(0);

/// The timeout somebody started it with and nobody took back, in seconds; 0
/// for none. It may not run all the same: the BMC did not take it yet.
static WANTED: AtomicU32 = AtomicU32::new(0);

/// The BMC's watchdog. Held while a watchdog is told something, the
/// platform's too, and for as long as the BMC takes to answer.
static TIMER: Mutex<Timer> = Mutex::new(Timer::new());

/// Asks the BMC, then the platform, for the watchdog, which it leaves
/// stopped.
pub fn find() {
    let (found, provider) = match bmc::find() {
        Some(found) => {
            if let Some(platform) = Arch::find_watchdog() {
                info!("Watchdog: {} is there too; the BMC's is used", platform.name);
            }
            (found, Provider::Bmc)
        }
        None => match Arch::find_watchdog() {
            Some(found) => (found, Provider::Platform),
            None => {
                info!("Watchdog: none the kernel drives");
                return;
            }
        },
    };
    if found.restarted {
        warn!("Watchdog: {} restarted the machine: the boot before this one hung", found.name);
    }
    info!(
        "Watchdog: {}, with timeouts from {} to {} s; Spark starts it",
        found.name, found.min_seconds, found.max_seconds
    );
    let _ = FOUND.set((found, provider));
}

/// The watchdog, if one was found.
pub fn found() -> Option<&'static Watchdog> {
    FOUND.get().map(|(found, _)| found)
}

/// Whether it runs, and its timeout.
pub fn state() -> (bool, u32) {
    let shown = SHOWN.load(Ordering::Acquire);
    (shown & RUNS != 0, shown & !(RUNS | MAY_COUNT))
}

/// Whether it may reset the machine: it runs, or was started and nothing
/// said that it stopped.
fn may_count() -> bool {
    SHOWN.load(Ordering::Acquire) & MAY_COUNT != 0
}

/// Has [`state`] say that it runs with a timeout of `seconds`, or that it is
/// stopped, which leaves the timeout as it was; and [`may_count`] whether it
/// `may_count`. With [`TIMER`] held.
fn show(seconds: Option<u32>, may_count: bool) {
    let shown = match seconds {
        Some(seconds) => seconds | RUNS,
        None => SHOWN.load(Ordering::Acquire) & !(RUNS | MAY_COUNT),
    };
    SHOWN.store(shown | if may_count { MAY_COUNT } else { 0 }, Ordering::Release);
}

/// Has the watchdog of `provider` run with a timeout of `seconds`, or stop
/// with `None`. Returns the timeout it takes; [`state`] says whether it runs
/// with it.
fn tell(provider: Provider, seconds: Option<u32>) -> Option<u32> {
    match provider {
        Provider::Platform => {
            let _told = TIMER.lock();
            let set = seconds.map(Arch::watchdog_start);
            if set.is_none() {
                Arch::watchdog_stop();
            }
            show(set, set.is_some());
            set
        }
        Provider::Bmc => bmc::tell(seconds),
    }
}

/// Stops the watchdog of `provider` before the machine halts or sleeps, when
/// the BMC is told nothing again: waits up to [`LAST_WAIT_NS`] until it has
/// stopped, and returns whether it has.
fn stop_surely(provider: Provider) -> bool {
    let end = sched::now_ns().saturating_add(LAST_WAIT_NS);
    tell(provider, None);
    while may_count() && sched::now_ns() < end {
        sched::sleep_ns(LAST_WAIT_NS / 100);
    }
    !may_count()
}

/// Starts it, or changes its timeout, for `who`; returns the timeout it
/// takes, or `None` without a watchdog. A BMC that does not take it is told
/// again at the next pets.
pub fn start(seconds: u32, who: &str) -> Option<u32> {
    let &(ref found, provider) = FOUND.get()?;
    let before = state();
    let set = tell(provider, Some(seconds))?;
    WANTED.store(set, Ordering::Release);
    let now = state();
    if now.0 && now != before {
        info!(
            "Watchdog: `{who}` started {}: the machine restarts unless petted every {set} s",
            found.name
        );
    }
    Some(set)
}

/// Notes that who started it is alive, and has it petted; false if nobody
/// started it. Does not wait for the BMC.
pub fn pet() -> bool {
    let Some(&(_, provider)) = FOUND.get() else { return false };
    if WANTED.load(Ordering::Acquire) == 0 {
        return false;
    }
    match provider {
        Provider::Platform => {
            let _told = TIMER.lock();
            Arch::watchdog_pet();
        }
        Provider::Bmc => bmc::soon(),
    }
    true
}

/// Pets it from kdb, which stops the CPU Spark may need, and after a
/// panic every CPU: whoever is at the debugger is not a hung machine. It
/// waits for no lock, since a stopped CPU may hold it, and skips a pet
/// that one was in the middle of.
pub fn pet_from_kdb() {
    let Some(&(_, provider)) = FOUND.get() else { return };
    if WANTED.load(Ordering::Acquire) != 0
        && let Some(mut timer) = TIMER.try_lock()
    {
        match provider {
            Provider::Platform => Arch::watchdog_pet(),
            Provider::Bmc => bmc::pet_spinning(&mut timer),
        }
    }
}

/// Stops it, for `who`; false without a watchdog. A BMC that does not take
/// it is told again until it does.
pub fn stop(who: &str) -> bool {
    let Some(&(ref found, provider)) = FOUND.get() else { return false };
    let wanted = WANTED.swap(0, Ordering::AcqRel) != 0;
    if wanted || state().0 {
        tell(provider, None);
        if !state().0 {
            info!("Watchdog: `{who}` stopped {}", found.name);
        }
    }
    true
}

/// Stops a running watchdog while the machine sleeps, when nobody pets it;
/// [`resume`] starts it again. Returns whether it is to.
pub fn pause() -> bool {
    let Some(&(ref found, provider)) = FOUND.get() else { return false };
    let wanted = WANTED.load(Ordering::Acquire) != 0;
    if (wanted || may_count()) && !stop_surely(provider) {
        warn!("Watchdog: {} did not stop; it may restart the machine as it sleeps", found.name);
    }
    wanted
}

/// Starts the watchdog [`pause`] stopped, with the timeout it had.
pub fn resume() {
    let Some(&(_, provider)) = FOUND.get() else { return };
    let seconds = WANTED.load(Ordering::Acquire);
    if seconds != 0 {
        tell(provider, Some(seconds));
    }
}

/// Before the machine ends: when it `halts`, stops the watchdog, so the
/// machine stays halted; otherwise gives a running one its longest
/// timeout, up to [`ENDING_SECONDS`].
pub fn ending(halts: bool) {
    let Some(&(ref found, provider)) = FOUND.get() else { return };
    let wanted = WANTED.load(Ordering::Acquire) != 0;
    if halts {
        WANTED.store(0, Ordering::Release);
        if !wanted && !may_count() {
            return;
        }
        if stop_surely(provider) {
            info!("Watchdog: stopped, so the halted machine stays halted");
        } else {
            warn!("Watchdog: {} did not stop; it may restart the halted machine", found.name);
        }
    } else if wanted {
        // A BMC that does not take it is told again while the filesystems
        // are written back.
        tell(provider, Some(found.max_seconds.min(ENDING_SECONDS)));
    }
}

/// The BMC's watchdog, whose commands and state are [`radix_ipmi::watchdog`]'s.
mod bmc {
    use core::sync::atomic::{AtomicBool, Ordering};

    use radix_hal::Watchdog;
    use radix_ipmi::NETFN_APP;
    use radix_ipmi::watchdog::{Answer, MAX_SECONDS, Tended, Timer, find as find_timer};
    use radix_klog::{info, warn};
    use radix_sync::Once;

    use super::{TIMER, show};
    use crate::ipmi::{self, Failed};
    use crate::sched::{self, Options, Policy, ThreadRef};

    /// How long the thread waits before it tells the BMC again what it did
    /// not take, in nanoseconds.
    const AGAIN_NS: u64 = 3_000_000_000;

    /// The BMC is to be told something: Spark's call came since the last
    /// pet, or the BMC did not take what it was told.
    static DUE: AtomicBool = AtomicBool::new(false);
    /// Whether a command that failed has been logged since the last that
    /// worked, so that a BMC that stops answering is logged once.
    static FAILED: AtomicBool = AtomicBool::new(false);
    static THREAD: Once<ThreadRef> = Once::new();

    fn send(cmd: u8, data: &[u8], answer: &mut Answer) -> Result<usize, Failed> {
        ipmi::request(NETFN_APP, cmd, data, answer)
    }

    /// The BMC's watchdog, stopped, if the machine has a BMC that has one,
    /// and the thread that tells it what to do.
    pub fn find() -> Option<Watchdog> {
        ipmi::device()?;
        let restarted = match find_timer(send)? {
            Ok(restarted) => restarted,
            Err(err) => {
                warn!("Watchdog: the BMC's could not be stopped ({err}); it is not used");
                return None;
            }
        };
        let options = Options::new().held().policy(Policy::Fair { nice: -5 });
        match sched::spawn("bmc-watchdog", run, 0, options) {
            Ok(thread) => {
                let _ = THREAD.set(thread.clone());
                sched::release(&thread);
            }
            Err(err) => {
                warn!(
                    "Watchdog: could not start the thread `bmc-watchdog`: {err}; the BMC's is not \
                     used"
                );
                return None;
            }
        }
        Some(Watchdog {
            name: "the BMC's watchdog (IPMI)",
            min_seconds: 1,
            max_seconds: MAX_SECONDS,
            restarted,
        })
    }

    /// Has the thread tell the BMC what is asked of its watchdog: a pet, or
    /// what it did not take before.
    pub fn soon() {
        DUE.store(true, Ordering::Release);
        if let Some(thread) = THREAD.get() {
            sched::wake(thread);
        }
    }

    /// Asks for a timeout of `seconds`, or for the watchdog to stop, and
    /// tells the BMC, waiting for its answer; the thread goes on if it does
    /// not take it. Returns the timeout.
    pub fn tell(seconds: Option<u32>) -> Option<u32> {
        let set = TIMER.lock().ask(seconds);
        if !tend() {
            soon();
        }
        set
    }

    /// Tells the BMC what is asked of its watchdog; returns whether it took
    /// it.
    fn tend() -> bool {
        let (tended, runs) = {
            let mut timer = TIMER.lock();
            let tended = timer.tend(sched::now_ns(), send);
            show(timer.runs(), timer.may_count());
            (tended, timer.runs())
        };
        // Not under the lock: a console the log writes to may take locks.
        match tended {
            Ok(tended) => {
                let failed = FAILED.swap(false, Ordering::Relaxed);
                match (tended, runs) {
                    (Tended::StartedAgain, Some(seconds)) => warn!(
                        "Watchdog: the BMC had lost its watchdog's timeout, as when it restarts; \
                         it runs again, with {seconds} s"
                    ),
                    (_, Some(seconds)) if failed => {
                        info!("Watchdog: the BMC's runs, with a timeout of {seconds} s");
                    }
                    (_, None) if failed => info!("Watchdog: the BMC's is stopped"),
                    _ => {}
                }
                true
            }
            Err(err) => {
                if !FAILED.swap(true, Ordering::Relaxed) {
                    warn!(
                        "Watchdog: the BMC did not take a command for its watchdog: {err}; it is \
                         told again until it does"
                    );
                }
                false
            }
        }
    }

    /// The thread `bmc-watchdog`: tells the BMC what is due.
    fn run(_: usize) {
        loop {
            // Looked at before each sleep: the wake of a call that comes
            // while the thread waits for the BMC ends that wait's sleep.
            if !DUE.swap(false, Ordering::AcqRel) {
                sched::block("bmc-watchdog");
            } else if !tend() {
                DUE.store(true, Ordering::Release);
                sched::block_until(sched::now_ns().saturating_add(AGAIN_NS), "bmc-watchdog");
            }
        }
    }

    /// Has the BMC do what is asked of `timer`, from kdb: skipped if a
    /// message is in progress, and its waits spin.
    pub fn pet_spinning(timer: &mut Timer) {
        let _ = timer.tend(sched::now_ns(), |cmd, data, answer| {
            ipmi::request_spinning(NETFN_APP, cmd, data, answer)
        });
        show(timer.runs(), timer.may_count());
    }
}
