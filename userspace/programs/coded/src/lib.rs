// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! coded(8), which starts a code-parser(8) for each app that shows code
//! (ADR 1358).
//!
//! An app cannot start a process that holds less than itself, so it asks
//! coded, at `/system/live/coded/socket`. coded makes a pair of sockets,
//! gives one end to a new process that holds nothing else ([`parser`]) and
//! the other to the app, and is out of it: no text comes here, nor anything
//! that is said of one. Its end of the business is how many there are and
//! how often one is started ([`starts`]), and that a parser goes when its
//! app does ([`serve`]).
//!
//! An app without colors whose log says nothing: `log -s coded` says why a
//! parser could not be started.

#![forbid(unsafe_code)]

pub mod parser;
pub mod serve;
mod starts;
