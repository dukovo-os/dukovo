// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! smbd(8)'s two programs, the listener and the share session (main.rs),
//! and, for the tests of smb(1), the client, the server in their process
//! (feature `testing`).

#![forbid(unsafe_code)]

mod auth;
mod commands;
mod crypto;
mod fs;
#[cfg(test)]
mod fuzz;
mod info;
mod listener;
mod lsa;
mod negotiate;
mod rpc;
mod sd;
mod state;
mod sys;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
#[cfg(test)]
mod tests;
mod wire;
mod worker;

pub use listener::run as listen;
pub use worker::run as work;
