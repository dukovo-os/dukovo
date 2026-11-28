// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A thread that hands on keeps the thread it wakes (ADR 0831): boots 4
//! CPUs with *selftest=sched-hand-on*, which has two threads take turns
//! on two of them, each waking the other and then waiting, 100 times
//! each. They must come to share one CPU, the woken thread kept by its
//! waker in at least half of the wake-ups, where without the rule each
//! wake-up would bring the other CPU out of its sleep. Then one of the
//! two goes on working for a millisecond after each wake-up: the first
//! thread it keeps must be given to the idle CPU when its grace is over,
//! and from the third wake-up or so the kernel must no longer keep the
//! woken thread back, which runs beside its waker. Last, both wait again
//! and must share a CPU again, with the lock checker on throughout.

use super::super::*;

pub const CASE: Case = Case {
    name: "sched-hand-on",
    about: "a waker that then waits keeps its wakee on its CPU; one that goes on lets it go",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "qemu-exit lockdep selftest=sched-hand-on",
    cpus: 4,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: &[],
    script: sched_hand_on,
    disks: &[],
    second: None,
};

/// The `sched-hand-on` case.
fn sched_hand_on(vm: &mut Vm, case: &Case) -> Result<(), String> {
    sched_case(vm, case, "sched-hand-on", "two threads that take turns shared a CPU in ")
}
