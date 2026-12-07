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
//! A parked thread shows as sleeping, its wait `held`, in
//! `/processes/PID/threads`; the `containers-pause` boot test covers
//! freezing, thawing, new threads, stops and signals.

use radix_sync::barrier;

use crate::domains::{Domain, DomainRef};
use crate::sched::{self, Run, ThreadRef, wait};

/// The wait a parked thread shows.
const HELD: &str = "held";

/// How often a freeze looks whether every thread waits.
const FREEZE_POLL_NS: u64 = 1_000_000;

/// Waits, on the way back to user mode, while `me`'s domain or one above
/// it holds it back; returns once none does, with `me`'s mark cleared, or
/// at once if `me` is asked to stop, which the caller then ends.
pub(super) fn park(me: &ThreadRef) {
    let domain = me.domain();
    loop {
        if me.should_stop() {
            return;
        }
        if !domain.holds_thread() {
            me.clear_held();
            // A freeze marks the domain and then the thread; clearing the
            // mark and then looking at the domain again, in this order,
            // sees one or the other.
            barrier::full();
            if !domain.holds_thread() {
                return;
            }
            me.set_held();
            continue;
        }
        // A wait's condition may only read, so it looks at the marks; the
        // loop's `holds_thread` refills a quota whose period has ended.
        match domain.hold_deadline() {
            // A freeze: until no domain at or above is frozen, as a thaw
            // wakes the threads no other freeze holds (`release`).
            None => {
                wait::wait_until(domain.hold_key(), HELD, || {
                    !domain.frozen().1 || me.should_stop()
                });
            }
            // A throttle: until the marks go or the period ends. Whether it
            // ended in time or not, the loop looks again.
            Some(deadline) => {
                wait::wait_until_or_timeout(domain.hold_key(), HELD, deadline, || {
                    !domain.marks_hold() || me.should_stop()
                });
            }
        }
    }
}

/// Why a freeze did not wait to its end.
pub(super) struct Interrupted;

/// Freezes `domain` and the domains below it, and waits up to `wait_ns`
/// until each of their threads is frozen ([`all_frozen`]). Returns
/// whether they all are; the domain stays frozen either way, and also
/// when the caller is interrupted by a signal meanwhile.
pub(super) fn freeze(domain: &DomainRef, wait_ns: u64) -> Result<bool, Interrupted> {
    domain.set_frozen(true);
    sched::for_each_thread(|thread| {
        if thread.domain().is_within(domain) {
            thread.set_held();
            sched::interrupt_running(thread);
        }
    });
    let deadline = sched::now_ns().saturating_add(wait_ns);
    loop {
        if all_frozen(domain) {
            return Ok(true);
        }
        let now = sched::now_ns();
        if now >= deadline {
            return Ok(false);
        }
        if sched::interrupted() {
            return Err(Interrupted);
        }
        sched::block_until(now.saturating_add(FREEZE_POLL_NS).min(deadline), "freezing");
    }
}

/// Thaws `domain`: its threads, and those of the domains below it, run
/// on unless a domain above it is still frozen.
pub(super) fn thaw(domain: &DomainRef) {
    domain.set_frozen(false);
    release(domain);
}

/// Wakes the parked threads within `domain` that no freeze holds now, and
/// only those: a thread a frozen domain above still holds stays asleep.
/// One a throttle holds looks again and waits on with its period's end as
/// the deadline, which it had none of if it parked while frozen. A thread
/// on its way to park is woken too, so its wait ends at once; one held in
/// another wait is left to finish its call.
pub(super) fn release(domain: &Domain) {
    sched::for_each_thread(|thread| {
        if !thread.is_held() || !thread.domain().is_within(domain) {
            return;
        }
        if matches!(thread.run(), Run::Blocked(reason) if reason != HELD) {
            return;
        }
        if !thread.domain().frozen().1 {
            sched::wake(thread);
        }
    });
}

/// Whether every thread within `domain` is frozen: parked, blocked in a
/// call, not yet started or exited. A thread blocked in a call runs no
/// user code, and parks if the call ends while the domain is frozen. The
/// caller counts as frozen if it is within: it parks on its way out.
pub(super) fn all_frozen(domain: &Domain) -> bool {
    let me = sched::running().map(|me| me.token());
    let mut frozen = true;
    sched::for_each_thread(|thread| {
        if !frozen || !thread.domain().is_within(domain) {
            return;
        }
        let waits = matches!(thread.run(), Run::New | Run::Blocked(_) | Run::Dead);
        frozen = waits || me == Some(thread.token());
    });
    frozen
}
