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
// Until PR 2e's `launch` runs an app, only the runtime's tests drive it.
#![cfg_attr(
    not(test),
    expect(dead_code, reason = "the runtime runs an app from PR 2e's launch on")
)]

mod app;
mod carried;
mod chain;
mod changed;
pub mod command;
mod component;
mod context;
mod cx;
mod element;
pub mod gpu;
mod ids;
pub mod image;
mod key;
mod keys;
pub mod layout;
mod log;
mod model;
mod origin;
pub mod outbound;
pub mod par;
mod part;
mod pool;
mod reconcile;
pub mod render;
mod rng;
mod runtime;
pub mod style;
mod subscription;
pub mod task;
#[cfg(test)]
mod test_gate;
#[cfg(feature = "testing")]
pub mod testing;
mod text;
mod time;
mod url;

pub use app::App;
pub use carried::Carried;
pub use changed::Changed;
pub use command::{Attributes, CommandState, Commands, ModelCommands, NewId, Uses};
pub use component::{Component, Declare};
pub use cx::{Cx, ModelCx, Recipient, Sending};
pub use element::{Element, IntoElement, memo};
pub use keys::Keys;
pub use model::{Model, Read, Shared};
pub use origin::{ClientName, Origin};
pub use part::{Part, PartElement, PartField, part};
pub use subscription::{Subscription, Subscriptions, changed_keys, changes};
pub use task::{Priority, Progress, Report, Sender, Spawning, TaskEnd};
pub use text::{Arg, Reason, Text};
pub use time::{DateTime, DateTimeError};
pub use url::{Url, UrlError};
