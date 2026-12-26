// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukovo mcp`: the developer pages for AI clients, and in an app's folder
//! its check, its tests and the pictures of its previews, over the Model
//! Context Protocol on standard input and output.
//!
//! The client starts the program and speaks to it alone: there is no socket.
//! [`serve`] reads and answers, [`tools`] says what can be called, and
//! [`pages`] answers about the pages. What builds the project is a program
//! of its own for each call ([`job`]), which is this one started as `dukovo
//! mcp work` ([`work`]): what Cargo and the tests write comes to the server
//! through a pipe and never to the client's, and a call that is canceled
//! ends with every program that it started.
//!
//! What is safe about it, and where that is held:
//!
//! - The project is the one of the folder the server was started in
//!   ([`serve::serve`]). No argument of a tool names a folder.
//! - A page is read only when the index names it, from below its folder
//!   ([`crate::docs::pages::Pages::file`]).
//! - Nothing a client writes is an argument of a program but the filter of
//!   the tests, which cannot be an option ([`tools::Asked`]).
//! - A call fetches nothing, starts no machine, uses no key and writes only
//!   in the project's folder for builds ([`crate::Env::confined`],
//!   [`job`]). The code of the project itself does what it likes, as it does
//!   with `cargo test`, and the tools' descriptions say so.

mod job;
mod pages;
mod serve;
mod tools;
mod work;

use crate::cli::Command;

/// `dukovo mcp`.
pub const MCP: Command = Command {
    name: "mcp",
    group: None,
    operands: "",
    brief: "the developer pages, checks and tests for AI clients",
    help: "Speaks the Model Context Protocol on standard input and output, for an AI\n\
           client that starts it: it searches and reads the developer pages, and in an\n\
           app's folder it checks and tests the app and takes pictures of its previews.\n\
           Those build the app, and run its build scripts, macros and tests on this\n\
           computer with your own access and without a sandbox. dukovo(1) says how to\n\
           connect a client.",
    flags: &[],
    words: &[work::WORK],
    run: Some(serve::serve),
};
