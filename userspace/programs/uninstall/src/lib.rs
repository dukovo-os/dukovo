// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Uninstalling an app as the desktop and Atlas do it (ADR 1235).
//!
//! An app's folder that goes behind the back of bundled(8) leaves the app's
//! commands and services, so a person who would delete one is asked the
//! Super menu's question instead. [`Question`] is that question, for a
//! dialog of the program's own: what it says at each stage, and its
//! choice. [`facts`], [`remove`] and [`remove_for_everyone`] have bundled
//! do the work. Each of these waits for an answer, and is not for the
//! thread that draws.

#![forbid(unsafe_code)]

mod bundled;
mod question;

pub use crate::bundled::{
    Data, ELEVATE, Facts, SOCKET, bundle_of, facts, remove, remove_for_everyone,
};
pub use crate::question::{Question, Stage, was_removed};
