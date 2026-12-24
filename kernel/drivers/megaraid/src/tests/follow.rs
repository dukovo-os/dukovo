// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! When the controller is asked again, and for what.

use crate::follow::{AGAIN_NS, Follow, IDLE_NS, SETTLE_NS, TASK_NS};

#[test]
fn a_burst_of_events_is_followed_once_it_settles() {
    let mut follow = Follow::default();
    follow.event(1_000, false);
    follow.event(2_000, true);
    follow.event(3_000, false);
    assert_eq!(follow.next(0), 1_000 + SETTLE_NS);
    assert!(follow.looks());
    // One that changes no disks has the report gathered alone.
    let mut follow = Follow::default();
    follow.event(1_000, false);
    assert!(!follow.looks());
}

#[test]
fn without_an_event_the_disks_are_looked_for_while_no_task_runs() {
    let idle = Follow::default();
    assert_eq!((idle.next(7), idle.looks()), (7 + IDLE_NS, true));
    let task = Follow { task: true, ..idle };
    assert_eq!((task.next(7), task.looks()), (7 + TASK_NS, false));
}

#[test]
fn a_look_that_failed_is_repeated_soon_whatever_runs() {
    for task in [false, true] {
        let failed = Follow { failed: 1, task, ..Follow::default() };
        assert_eq!((failed.next(7), failed.looks()), (7 + AGAIN_NS, true), "a task: {task}");
        // Less often each time, but no less than without a failure.
        let failed = Follow { failed: 3, ..failed };
        assert_eq!((failed.next(7), failed.looks()), (7 + 4 * AGAIN_NS, true));
        let failed = Follow { failed: u32::MAX, ..failed };
        let every = if task { TASK_NS } else { IDLE_NS };
        assert_eq!((failed.next(7), failed.looks()), (7 + every, true));
    }
    // Events that come meanwhile do not turn it into a report alone.
    let mut failed = Follow { failed: 1, task: true, ..Follow::default() };
    failed.event(10, false);
    assert_eq!((failed.next(7), failed.looks()), (10 + SETTLE_NS, true));
}
