// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The names of the system's own commands, which no app can add: a Dukovo
//! refuses to install one that would, and a developer is to hear that
//! before anybody has the app.

/// They, one to a line. The build of the system's image holds the list to the
/// programs it puts into `/system/commands` (tools/xtask/src/manuals.rs).
const NAMES: &str = include_str!("system-commands.txt");

/// Whether the system has a command called `name`.
#[must_use]
pub fn has(name: &str) -> bool {
    NAMES.lines().any(|line| line == name)
}
