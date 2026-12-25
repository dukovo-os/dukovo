// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the pools have of a developer's computer that runs macOS or
//! Windows, where an app is shown while it is written: every thread runs
//! in the class it started in, and the standard library counts the CPUs.

use std::io;
use std::time::Duration;

use super::Class;

#[expect(clippy::unnecessary_wraps, reason = "Dukovo and Linux may refuse a class")]
pub(super) fn enter(_class: Class) -> io::Result<()> {
    Ok(())
}

pub(super) fn nice() -> Option<i32> {
    None
}

pub(super) fn allowed() -> Option<usize> {
    None
}

pub(super) fn thread_cpu() -> Option<Duration> {
    None
}
