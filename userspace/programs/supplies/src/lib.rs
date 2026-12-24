// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The machine's power supplies as the kernel shows them in
//! `/kernel/class/power_supply` (ADR 0741), and the words said of its
//! batteries.
//!
//! [`power`] reads every supply for `hardware power`; [`charge`] takes the
//! batteries together as one charge, which `battery`, the sign-in screen
//! of sessiond(8) and the desktop show; [`estimate`] turns the power
//! drawn into a time left that does not jump about; [`words`] says all of
//! it. [`mode`] is the power mode the desktop offers. Where the files come from is the caller's: a folder like
//! [`POWER_SUPPLY`], so the host tests read a folder they make.
//!
//! When a battery shows nothing or the wrong thing, read the files of its
//! folder (`cat /kernel/class/power_supply/BAT0/*`) and `hardware power`;
//! the files are radix-sysfs(5)'s.

#![forbid(unsafe_code)]

mod charge;
mod estimate;
pub mod mode;
mod power;
pub mod words;

pub use charge::{Charge, State, charge};
pub use estimate::Estimate;
pub use power::{Power, Supply, duration, gather, system};

/// Where the kernel shows the power supplies.
pub const POWER_SUPPLY: &str = "/kernel/class/power_supply";

/// The kernel's count of changes of the power supplies: an adapter going
/// online or offline, a battery's status or whole percent changing, a
/// battery coming or going. A read gives the count, and `poll` says
/// readable once it has moved past what this open file last read.
pub const CHANGES: &str = "/kernel/supply_changes";

/// The charge, in percent, at which a battery that runs down is low: the
/// person is warned (sessiond(8)).
pub const LOW: u8 = 10;

/// The charge, in percent, at which a battery that runs down is very
/// low: the person is warned again, urgently.
pub const VERY_LOW: u8 = 5;
