// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Holding a domain's threads back from user mode (ADR 0941): a domain
//! frozen through radix-resource-domain(2)'s `set_frozen`, as Hull's
//! `pause` freezes a container, after Linux's cgroup v2 freezer; and a
//! domain throttled for its CPU quota (ADR 0940) until its period ends,
//! as Linux 6.18 throttles a task at its return to user mode.
//!
//! A held thread runs no user code. Its way back to user mode
//! (`super::on_return`) finds its HELD mark and parks here: it waits on
//! its domain's [`Domain::hold_key`] while a domain at or above its own
//! holds it, until it is asked to stop. A freeze holds it until a thaw
//! wakes it; a throttle until the period ends ([`Domain::hold_deadline`]),
//! when it refills the quota and looks again. A thaw that leaves it
//! throttled wakes it all the same, so that it waits on with the period's
//! end as its deadline, which it had none of while frozen. A thread
//! blocked in a call when its domain is frozen stays blocked, and finishes
//! the call before it parks, so no call fails with EINTR for a freeze;
//! signals other than SIGKILL stay pending until the thaw.
//!
//! A freeze marks the domain first, then marks each thread within it and
//! interrupts those running on other CPUs; a thread made meanwhile is
//! marked by `sched::make_thread`, which looks at the domain once the
//! thread is in the registry the freeze walks. A thread that leaves its
//! park clears its mark and looks at its domains again, so a freeze that
//! marks the domain in between holds it all the same. `Hold.tla` in
//! `kernel/radix/tla` checks these orders; that a thaw wakes only the
//! threads no other freeze keeps, so that a domain below a frozen one,
//! frozen and thawed in a loop, cannot keep the frozen one from being
//! reported frozen; and that a thread a thaw leaves throttled is not left
//! parked once its period ends.
//!
//! A domain's server (ADR 0953), the one process of it that answers what
//! its other threads wait on, as a container's linuxd answers their
//! forwarded calls, is never frozen: only a throttle holds its threads.
//! A frozen domain *settles* (`settle`) for a checkpoint: each held thread
//! is marked SETTLE, so a wait it is in ends as a signal's would, with the
//! restart its call asks for, and a wait it would start fails at once;
//! nothing is delivered. Each then parks with nothing half done: its
//! registers and the call it runs again are all of its state, as after
//! SIGSTOP and SIGCONT on Linux. A signal sent to it then wakes it to look
//! whether it may go on, and it stays marked PARKED, so it still counts as
//! settled. A thaw takes the marks away. `Settle.tla` checks that a frozen
//! domain settles while its server answers, and that no thread sleeps on
//! once marked.
//!
//! A machine that goes to sleep freezes every domain at once
//! ([`freeze_all`], ADR 1180), and thaws them as it wakes; a domain frozen
//! on its own account stays so. Servers run on: those they answer are
//! frozen, so they have nothing to do.
//!
//! A parked thread shows as sleeping, its wait `held`, in
//! `/processes/PID/threads`; the `containers-pause` boot test covers
//! freezing, thawing, new threads, stops and signals, and
//! `containers-checkpoint` settling.

use radix_klog::TextBuf;
use radix_sync::barrier;

use crate::domains::{Domain, DomainRef};
use crate::sched::{self, Run, Thread, ThreadRef, wait};
use crate::user::linux::VFORK;

/// The wait a parked thread shows.
const HELD: &str = "held";

/// How often a freeze or a settle looks whether every thread waits.
const FREEZE_POLL_NS: u64 = 1_000_000;

/// Whether `thread` is a process's that is its domain's server (ADR
/// 0953), which no freeze holds. Reads only: a wait's condition may ask.
pub(crate) fn is_server(thread: &Thread) -> bool {
    let server = thread.domain().server();
    server != 0 && thread.user().is_some_and(|user| user.process.number() == server)
}

/// Waits, on the way back to user mode, while `me`'s domain or one above
/// it holds it back; returns once none does, with `me`'s marks cleared,
/// or at once if `me` is asked to stop, which the caller then ends.
pub(super) fn park(me: &ThreadRef) {
    let domain = me.domain();
    loop {
        if me.should_stop() {
            me.set_parked(false);
            return;
        }
        // Looked at each time: a process made the server while its
        // threads were parked runs on.
        let frozen_too = !is_server(me);
        if !domain.holds_thread(frozen_too) {
            me.clear_held();
            // A freeze marks the domain and then the thread; clearing the
            // mark and then looking at the domain again, in this order,
            // sees one or the other.
            barrier::full();
            if !domain.holds_thread(frozen_too) {
                // A settle marks only held threads of a frozen domain: one
                // left is stale, and would end its next wait for nothing.
                me.set_settle(false);
                return;
            }
            me.set_held();
            continue;
        }
        me.set_parked(true);
        // A wait's condition may only read, so it looks at the marks; the
        // loop's `holds_thread` refills a quota whose period has ended.
        match domain.hold_deadline(frozen_too) {
            // A freeze: until no domain at or above is frozen, as a thaw
            // wakes the threads no other freeze holds (`release`), or the
            // process is made the server (`set_server`).
            None => {
                wait::wait_until(domain.hold_key(), HELD, || {
                    !domain.frozen().1 || me.should_stop() || is_server(me)
                });
            }
            // A throttle: until the marks go or the period ends. Whether it
            // ended in time or not, the loop looks again.
            Some(deadline) => {
                wait::wait_until_or_timeout(domain.hold_key(), HELD, deadline, || {
                    !domain.marks_hold(frozen_too) || me.should_stop()
                });
            }
        }
    }
}

/// Why a freeze or a settle did not wait to its end.
pub(crate) struct Interrupted;

/// Freezes `domain` and the domains below it, and waits up to `wait_ns`
/// until each of their threads is frozen ([`all_frozen`]). Returns
/// whether they all are; the domain stays frozen either way, and also
/// when the caller is interrupted by a signal meanwhile. Servers' threads
/// run on.
pub(crate) fn freeze(domain: &DomainRef, wait_ns: u64) -> Result<bool, Interrupted> {
    domain.set_frozen(true);
    sched::for_each_thread(|thread| {
        if thread.domain().is_within(domain) && !is_server(thread) {
            thread.set_held();
            sched::interrupt_running(thread);
        }
    });
    poll(wait_ns, || (all_frozen(domain), ())).map(|(frozen, ())| frozen)
}

/// The name of a process, as the log has it.
pub(crate) type ProcessName = TextBuf<32>;

/// Freezes the threads of every program but the running one's caller, for
/// a machine that goes to sleep (ADR 1180), and waits up to `wait_ns`
/// until they are, or until `give_up` says so. The domains stay frozen
/// either way, until [`thaw_all`].
///
/// Unlike [`freeze`] it takes no notice of the caller's signals: whoever
/// would act on them is frozen too.
///
/// # Errors
///
/// The name of a process that runs on.
pub(crate) fn freeze_all(wait_ns: u64, give_up: impl Fn() -> bool) -> Result<(), ProcessName> {
    let root = crate::domains::root();
    root.set_frozen(true);
    let me = sched::running().map(|me| me.token());
    sched::for_each_thread(|thread| {
        if thread.user().is_some() && me != Some(thread.token()) && !is_server(thread) {
            thread.set_held();
            sched::interrupt_running(thread);
        }
    });
    let deadline = sched::now_ns().saturating_add(wait_ns);
    while let Some(name) = still_running() {
        let now = sched::now_ns();
        if now >= deadline || give_up() {
            return Err(name);
        }
        sched::block_until(now.saturating_add(FREEZE_POLL_NS).min(deadline), "freezing");
    }
    Ok(())
}

/// Thaws what [`freeze_all`] froze.
pub(crate) fn thaw_all() {
    thaw(&crate::domains::root());
}

/// The name of a process with a thread that is not frozen, as
/// [`all_frozen`] has it, if there is one: of any domain, servers and the
/// caller aside. The kernel's own threads do not count.
fn still_running() -> Option<ProcessName> {
    let me = sched::running().map(|me| me.token());
    let mut found = None;
    sched::for_each_thread(|thread| {
        let Some(user) = thread.user().filter(|_| found.is_none()) else { return };
        let waits = matches!(thread.run(), Run::New | Run::Blocked(_) | Run::Dead);
        if !waits && me != Some(thread.token()) && !is_server(thread) {
            let mut name = ProcessName::new();
            name.push_str(user.process.name().as_str());
            found = Some(name);
        }
    });
    found
}

/// Settles `domain`, frozen, and the domains below it (ADR 0953): marks
/// each held thread SETTLE and wakes it, so that a wait it is in ends as
/// interrupted, and waits up to `wait_ns` until each is parked, stopped
/// for job control, not yet started or exited, servers aside. Returns
/// whether they all are, and how many are not. The marks stay until a
/// thaw; the caller, outside the domain, looks that it is frozen.
pub(crate) fn settle(domain: &DomainRef, wait_ns: u64) -> Result<(bool, u32), Interrupted> {
    sched::for_each_thread(|thread| {
        if thread.is_held() && thread.domain().is_within(domain) && !is_server(thread) {
            thread.set_settle(true);
            sched::interrupt(thread);
        }
    });
    poll(wait_ns, || unsettled(domain))
}

/// Asks `look` every [`FREEZE_POLL_NS`], for up to `wait_ns`, until it
/// says done; returns its last answer, with what it counted.
fn poll<T>(wait_ns: u64, mut look: impl FnMut() -> (bool, T)) -> Result<(bool, T), Interrupted> {
    let deadline = sched::now_ns().saturating_add(wait_ns);
    loop {
        let seen = look();
        if seen.0 {
            return Ok(seen);
        }
        let now = sched::now_ns();
        if now >= deadline {
            return Ok(seen);
        }
        if sched::interrupted() {
            return Err(Interrupted);
        }
        sched::block_until(now.saturating_add(FREEZE_POLL_NS).min(deadline), "freezing");
    }
}

/// Thaws `domain`: its threads, and those of the domains below it, run
/// on unless a domain above it is still frozen.
pub(crate) fn thaw(domain: &DomainRef) {
    domain.set_frozen(false);
    release(domain);
}

/// Wakes the parked threads within `domain` that no freeze holds now, and
/// only those: a thread a frozen domain above still holds stays asleep.
/// One a throttle holds looks again and waits on with its period's end as
/// the deadline, which it had none of if it parked while frozen. A thread
/// on its way to park is woken too, so its wait ends at once; one held in
/// another wait is left to finish its call. The settle marks of the
/// threads no freeze holds go, so that no wait of theirs ends for one.
pub(super) fn release(domain: &Domain) {
    sched::for_each_thread(|thread| {
        if !thread.domain().is_within(domain) {
            return;
        }
        let frozen = thread.domain().frozen().1 && !is_server(thread);
        if !frozen && thread.settles() {
            thread.set_settle(false);
        }
        if frozen || !thread.is_held() {
            return;
        }
        if matches!(thread.run(), Run::Blocked(reason) if reason != HELD) {
            return;
        }
        sched::wake(thread);
    });
}

/// Makes `number`, a process of `domain` itself, its server (ADR 0953):
/// false if the domain has another. Its threads a freeze holds run on.
pub(super) fn set_server(domain: &DomainRef, number: u64) -> bool {
    if !domain.set_server(number) {
        return false;
    }
    release(domain);
    true
}

/// Whether every thread within `domain` is frozen: parked, blocked in a
/// call, not yet started or exited, servers aside. A thread blocked in a
/// call runs no user code, and parks if the call ends while the domain is
/// frozen. The caller counts as frozen if it is within: it parks on its
/// way out.
pub(crate) fn all_frozen(domain: &Domain) -> bool {
    let me = sched::running().map(|me| me.token());
    let mut frozen = true;
    sched::for_each_thread(|thread| {
        if !frozen || !thread.domain().is_within(domain) || is_server(thread) {
            return;
        }
        let waits = matches!(thread.run(), Run::New | Run::Blocked(_) | Run::Dead);
        frozen = waits || thread.is_parked() || me == Some(thread.token());
    });
    frozen
}

/// Whether every thread within `domain` has settled ([`settle`]), servers
/// aside: what a checkpoint reads a domain's processes in.
pub(crate) fn settled(domain: &Domain) -> bool {
    unsettled(domain).0
}

/// Whether every thread within `domain` has settled, servers aside, and
/// how many have not ([`has_settled`]).
fn unsettled(domain: &Domain) -> (bool, u32) {
    let mut count = 0u32;
    sched::for_each_thread(|thread| {
        if !thread.domain().is_within(domain) || is_server(thread) {
            return;
        }
        count += u32::from(!has_settled(thread));
    });
    (count == 0, count)
}

/// Whether `thread` of a frozen domain has settled: parked on its way
/// back to user mode, held or stopped for job control, not yet started or
/// ended; or a vfork parent's, which waits for a child the freeze holds before
/// its `exec`, so that no settle would end. That one is halfway through
/// its call, and radix-process(2)'s `save` refuses its process by name
/// (`VforkParent`), which a settle that never ended would hide.
///
/// A signal wakes a parked thread, which looks whether it may go on and
/// sleeps again. It has settled all the while, so its mark says that it is
/// parked and not its state: a save that came at such a moment would fail.
pub(crate) fn has_settled(thread: &Thread) -> bool {
    thread.is_parked() || matches!(thread.run(), Run::New | Run::Dead | Run::Blocked(VFORK))
}
