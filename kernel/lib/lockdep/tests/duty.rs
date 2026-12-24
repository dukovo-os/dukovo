// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The checker told of locks and duties by `radix_sync` itself, through the
//! hooks, which a process sets once: hence a test program of its own.

#![forbid(unsafe_code)]

use radix_lockdep::{Checker, Context, Problem};
use radix_sync::{Acquire, Duty, Hooks, LockSite, Mutex};

const THREAD: Context = Context { cpu: 0, irq_depth: 0, irqs_enabled: true };

static CHECKER: Checker<1> = Checker::new();

/// One thread on one CPU, so that the order of its steps is the test's.
struct OneThread;

impl Hooks for OneThread {
    fn lock_acquire(&self, lock: Acquire<'_>) {
        CHECKER.acquire(THREAD, &lock);
    }

    fn lock_release(&self, _site: &LockSite, addr: usize) {
        CHECKER.release(THREAD.cpu, addr);
    }
}

#[test]
fn a_wait_for_a_thread_that_takes_a_lock_the_waiter_holds_is_reported() {
    static DISKS: Mutex<u32> = Mutex::new(0);
    static SERVING: Duty = Duty::new();
    CHECKER.set_enabled(true);
    CHECKER.expect_reports(true);
    radix_sync::set_hooks(&OneThread);

    // A disk's thread looks at the list of disks between two requests.
    let serving = SERVING.on();
    *DISKS.lock() += 1;
    drop(serving);
    // Whoever waits for a request with the list let go is no trouble, nor is
    // the thread once it has nothing to do.
    *DISKS.lock() += 1;
    SERVING.awaited();
    *DISKS.lock() += 1;
    assert_eq!(CHECKER.reports(), 0);

    // The two never meet here, and yet it is found.
    let disks = DISKS.lock();
    SERVING.awaited();
    drop(disks);
    assert_eq!((CHECKER.reports(), CHECKER.last_problem()), (1, Some(Problem::Inversion)));

    // A thread that waits for its own work waits for good.
    let _serving = SERVING.on();
    SERVING.awaited();
    assert_eq!((CHECKER.reports(), CHECKER.last_problem()), (2, Some(Problem::Recursion)));
}
