// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The client against servers of the tests' own, on this computer, many of
//! which mean harm; no test reaches the internet. What needs no bytes on a
//! wire is tested with recorded answers.

mod app;
mod chance;
mod fresh;
mod kind;
mod limits;
mod pages;
mod recorded;
mod secrets;
mod server;
mod sign_in;
mod tls;
