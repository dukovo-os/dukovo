// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the `dukui` command shares with `ob`, which depends on this crate
//! by path: how to read what a `Cargo.lock` reaches ([`lock`]), so that
//! `dukui new` and `ob app` name the same patched crates for an app.
#![forbid(unsafe_code)]

pub mod lock;
