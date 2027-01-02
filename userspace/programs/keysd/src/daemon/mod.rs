// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! keysd itself, without its socket and its process, so that the tests run
//! all of it over a socket pair with devices in software.

pub mod bus;
mod card;
pub mod connection;
mod key;
pub mod people;
pub mod server;
#[cfg(test)]
mod tests;
mod words;
pub mod worker;
