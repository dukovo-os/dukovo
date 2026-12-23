// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The server side of MCP, the Model Context Protocol, in every revision
//! Dukovo speaks (ADR 0692). admind's console server and actionsd share
//! it.
//!
//! A server says what it is and what it offers through [`server::Server`],
//! and answers what needs work with a [`protocol::Reply`]. It never asks
//! which revision a client speaks: the crate shapes each answer for the
//! request's era. Nothing here reads a socket, starts a thread or runs a
//! task: the caller gives bytes in and takes messages out.
//!
//! Two front ends share [`protocol`]:
//!
//! - [`server::Exchange`] answers one message or batch that comes and goes
//!   whole, as over HTTPS, and keeps nothing afterwards.
//! - [`connection::Connection`] is a client that stays, as on a pipe
//!   ([`stdio`]): it holds what `initialize` negotiates, the open
//!   requests, their progress and cancels, and the subscriptions.
//!
//! Everything a client can grow has a named maximum, past which it gets an
//! error or is not read from until it has read what waits for it. The unit
//! tests are in each module, and the fuzz target `mcp-messages` gives a
//! connection any bytes and holds it to each maximum.

#![forbid(unsafe_code)]

pub mod cache;
pub mod connection;
pub mod content;
pub mod elicit;
mod listed;
mod outbox;
pub mod overlong;
pub mod page;
pub mod progress;
pub mod prompt;
pub mod protocol;
pub mod resource;
pub mod rpc;
pub mod seal;
pub mod server;
pub mod skills;
pub mod stdio;
pub mod subscribe;
pub mod tasks;
pub mod time;
pub mod tool;

#[cfg(test)]
mod fixtures;
