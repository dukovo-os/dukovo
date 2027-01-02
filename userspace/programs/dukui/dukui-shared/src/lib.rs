// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! DukUI as a library that the system's programs share (ADR 1360).
//!
//! A program of the system has `use dukui_shared as _;` in its `main.rs`
//! and is written against `dukui` as any other. Rust then finds DukUI, the
//! crates it has in it and the standard library here, and puts none of them
//! into the program. The names in the library are those of one build: it
//! serves the programs that were built with it, and no others.

#![forbid(unsafe_code)]

pub use dukui;
