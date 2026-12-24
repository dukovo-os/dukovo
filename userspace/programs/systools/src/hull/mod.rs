// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Hull, Dukovo's OCI container runtime (ADR 0635), with runc's command
//! line.
//!
//! What is decided without touching the system has host tests: the
//! command line ([`cli`]), `config.json` and what each field of it turns
//! into ([`config`], [`plan`]), the state folder and what `state` and
//! `list` print ([`state`]), the features structure ([`features`]), the
//! default `config.json` ([`spec`]), the hooks ([`hooks`]), the view's
//! layout and the kernel calls `create` makes, against a fake system
//! ([`assemble`]), the keeper's protocol ([`keeper`]), and the networks a
//! container's space joins ([`network`]), the CPU and node lists
//! ([`cpuset`]), the statistics line of `events --stats` ([`stats`]),
//! and `hull ps`'s records ([`top`]). [`commands`] carries out each
//! command, and [`exec`] waits for a process `exec` starts.
//!
//! `create` makes process 1 and leaves it unrun, held by the keeper, a
//! process that holds the container's objects for its life; `start` asks
//! the keeper to exec the program in it. There is no `hull-init`: the
//! kernel refuses to exec a native program in a process that waits for a
//! seccomp filter, so nothing of Hull's runs in the container.
//!
//! When `hull create` refuses a container, the line it prints starts
//! `config.json:` and names the field; the table of refusals is in
//! `plan.rs`'s tests. When a container fails after `start`, read
//! `keeper.log` in its state folder.
//!
//! [`image`] unpacks and keeps the images' layers, and [`flaws`] says which
//! known flaws the packages in one have (ADR 0647). [`monitor`] is
//! hull-monitor, which Podman starts as it starts conmon.

pub(crate) mod assemble;
mod checkpoint;
mod cli;
mod commands;
mod config;
mod cpuset;
mod ending;
mod exec;
mod features;
mod flaws;
mod hooks;
// `hull image` unpacks; the snapshot of a container is the image tool's,
// which nothing outside the tests calls yet.
#[allow(dead_code)]
pub(crate) mod image;
mod keeper;
mod lease;
pub mod monitor;
pub(crate) mod network;
pub(crate) mod places;
pub(crate) mod plan;
pub mod seccomp;
mod spec;
mod state;
mod stats;
mod top;
mod unix;

pub use commands::main;
pub(crate) use exec::HANGS_UP;
