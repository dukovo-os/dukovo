// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! DukUI, Dukovo's UI kit: the one crate an app depends on (section 34 of
//! the design, ADR 1022).
//!
//! An app is components and models of plain state. Each changes only in
//! its `run`, and only through a command: a named, typed verb that says
//! what it acts on ([`Commands`]), the same whether a person, a script or
//! a client sent it. Who began each chain of commands travels with it as
//! its [`Origin`], so the system can hold what a client's request sets
//! going to what the person allowed (section 42.3).
//!
//! The values commands carry are here as well: what a person reads
//! ([`Text`], [`Reason`]), whether a command can run ([`CommandState`]),
//! a selection's keys ([`Keys`]), a task's result that cannot be cloned
//! ([`Carried`]), and the instant a command ran at ([`DateTime`]).

#![forbid(unsafe_code)]

mod carried;
mod changed;
pub mod command;
mod keys;
mod origin;
pub mod task;
mod text;
mod time;
mod url;

pub use carried::Carried;
pub use changed::Changed;
pub use command::{Attributes, CommandState, Commands, ModelCommands, NewId, Uses};
pub use keys::Keys;
pub use origin::{ClientName, Origin};
pub use task::{Priority, Report, TaskEnd};
pub use text::{Arg, Reason, Text};
pub use time::{DateTime, DateTimeError};
pub use url::{Url, UrlError};
