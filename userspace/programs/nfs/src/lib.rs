// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A client of NFS 4.1 and 4.2: a folder a Linux or other Unix machine
//! shares, as the files of a place of `folder-server` (ADR 0344, ADR 1231),
//! for nfs(1) and for other programs that show such a folder.
//!
//! [`connect`] finds a [`Target`]'s folder on its server, as [`Options`]
//! say, and [`NfsFs`] serves it. Where to start when it misbehaves:
//! [`ConnectError`]'s message for a folder that is not reached, and the
//! tests against nfsd(8) in `tests.rs`.
//!
//! - `client.rs` keeps the session with the server and sends each call,
//!   over `rpc.rs`, with Kerberos's contexts from `security.rs`.
//! - `fs.rs` turns what is asked of files into calls; `attrs.rs` and
//!   `ids.rs` are the files' attributes and their owners.

#![forbid(unsafe_code)]

mod attrs;
mod client;
mod connect;
mod fs;
mod ids;
mod options;
mod rpc;
mod security;
#[cfg(test)]
mod tests;

pub use client::Client;
pub use connect::{ConnectError, caller, connect};
pub use fs::NfsFs;
pub use options::{Options, Target};
pub use rpc::Cred;
