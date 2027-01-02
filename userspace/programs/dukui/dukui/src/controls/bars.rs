// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The bars of a window (section 12 of the design): `info_bar`, which
//! says something in the page, `status_bar!`, the row along the window's
//! foot, and `command_bar!`, the row of commands under its title bar.
//!
//! `info` draws the message on the ground of its kind, `status` places
//! the items of the bar, `command` fits the entries of a command bar into
//! its room and `customize` lets the person arrange them. When a bar reads
//! wrong, compare its node in the accessibility tree with the tests of this
//! module.

mod command;
mod customize;
mod info;
mod status;

#[cfg(all(test, feature = "testing"))]
mod command_golden;
#[cfg(all(test, feature = "testing"))]
mod command_tests;
#[cfg(test)]
mod golden;
#[cfg(all(test, feature = "testing"))]
mod standard_tests;
#[cfg(test)]
mod tests;

pub(crate) use command::ItemKind as BarItem;
pub use command::{CommandBar, IntoBarEntries, KeepVisible, Kept, command_bar_of};
pub(crate) use customize::Bars;
pub use info::{InfoBar, InfoKind, info_bar};
pub(crate) use info::{own_info_bar, strip};
pub use status::status_bar_of;
