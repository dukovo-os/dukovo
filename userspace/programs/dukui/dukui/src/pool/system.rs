// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the pools ask of Dukovo and Linux: a thread's scheduling class,
//! the CPUs it may run on and the CPU time it used.

use std::io;
use std::time::Duration;

use sysapi::process::{Policy, Who, allowed_cpus, priority, set_policy, set_priority};

use super::Class;

/// Puts the calling thread in `class`, once: no thread may raise its
/// class again.
///
/// # Errors
///
/// When the system refuses.
pub(super) fn enter(class: Class) -> io::Result<()> {
    match class {
        Class::Normal => Ok(()),
        Class::Utility => set_priority(Who::Process(0), 5),
        Class::Idle => set_policy(Policy::Idle).or_else(|_| set_priority(Who::Process(0), 19)),
    }
}

/// The nice value of the calling thread, where it can be read.
pub(super) fn nice() -> Option<i32> {
    priority(Who::Process(0)).ok()
}

/// How many CPUs the calling thread's mask lets it run on, where it can be
/// read.
pub(super) fn allowed() -> Option<usize> {
    allowed_cpus().ok().map(|cpus| cpus.len())
}

/// The CPU time the calling thread has used, where the system tells it:
/// Linux. Radix has no thread clock yet, so the debug lines that need it
/// say nothing there.
pub(super) fn thread_cpu() -> Option<Duration> {
    #[cfg(target_os = "linux")]
    {
        Some(Duration::from_nanos(sysapi::linux::thread_cpu_ns()))
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}
