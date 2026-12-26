// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukovo docs` and `dukovo mcp` as the program itself, on a computer made
//! for the test: what a person reads in the terminal, and what an AI client
//! is told through pipes.
#![forbid(unsafe_code)]

mod client;
mod computer;
mod docs;
mod mcp;
/// A stand-in for Cargo is a script of a shell.
#[cfg(unix)]
mod project;
