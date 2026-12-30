// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The rules of POSIX processes that the Radix kernel keeps (Phase 8,
//! docs/design/posix.md).
//!
//! Radix's own model is capabilities: a process belongs to whoever holds
//! its capability. A C library also needs what POSIX promises, and some of
//! it only the kernel can keep, because it spans processes or must happen
//! between two instructions of a program: the tree of parents and children
//! that `wait` reads, process groups and sessions for job control, signals
//! and what each process does with them, and the start of a program that
//! `exec` lays out. This crate holds those rules as plain data and
//! functions, with no locks, no memory of the kernel's and no `unsafe`
//! code, so that its host tests and property tests check them:
//!
//! - [`signal`]: signal sets, the action of each signal, the default
//!   actions, and the signals a thread or process has pending;
//! - [`status`]: wait statuses, encoded as Linux does;
//! - [`tree`]: the process tree, with process groups and sessions, which
//!   `fork`, `wait`, `kill`, `setpgid` and `setsid` change and read;
//! - [`exec`]: the block of arguments and environment `exec` takes, `#!`
//!   lines, and the System V initial stack a program starts with;
//! - [`claims`]: the slots that calls under way are to fill with new
//!   descriptors, as Linux sets a call's descriptor aside (ADR 0611);
//! - [`ipc`]: System V IPC's permissions, keys and numbers, and what a
//!   semaphore operation does (ADR 0490);
//! - [`numbers`]: the numbers a number space gives its processes and
//!   threads, as Linux's PID namespaces do (ADR 0631);
//! - [`clocks`]: how far a number space's clocks are from the machine's,
//!   as Linux's time namespaces have them (ADR 0956);
//! - [`confine`]: what a process that confined itself may still ask
//!   (ADR 1400);
//! - [`timers`]: when a timer that expires again and again does, and when
//!   the kernel's threads must look at it;
//! - [`trace`]: what a trace of refusals records (ADR 1245);
//! - [`watch`]: what a change does to an event queue's watch, and what a
//!   look at one reports, as kqueue's (ADR 0353).
//!
//! The kernel (`radix::user::posix`) holds a [`tree::Tree`] behind a lock,
//! keeps a [`signal::Actions`] in each process and a [`signal::Pending`]
//! in each process and thread, and carries out what these say.

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]
#![feature(vec_push_within_capacity)]
// Kani's own, older nightly has the allocator API unstable still.
#![cfg_attr(kani, feature(allocator_api))]

extern crate alloc;

pub mod claims;
pub mod clocks;
pub mod confine;
pub mod exec;
pub mod ipc;
pub mod numbers;
pub mod signal;
pub mod status;
pub mod timers;
pub mod trace;
pub mod tree;
pub mod watch;

#[cfg(test)]
mod tests;
