// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How an app's folder becomes a Dukovo bundle (ADRs 1241 and 1242).
//!
//! Two programs build apps: `dukovo` on a developer's computer, with an
//! SDK and no source tree, and `ob app` in the tree, with the toolchain the
//! tree has just built. What makes an app what it is stands here once, so
//! that both build the same one: who each crate is to rustc
//! ([`identity`]), which crates Dukovo needs changed and at which version
//! ([`patches`]), what an SDK holds ([`kit`]), the compiler made of it
//! ([`toolchain`]), the build itself ([`cargo`]), and what the bundle is
//! made of: `bundle.toml` ([`bundle`]), the project and its manifest
//! ([`project`]), what the program says of itself ([`facts`]) and the folder
//! that is packed ([`stage`]). A test of what an app was seen to do is
//! written into its project here too ([`recorded`]).
//!
//! All of it runs on Linux, macOS, Windows and Dukovo, and gives the same
//! bytes on each.
#![forbid(unsafe_code)]

pub mod bundle;
pub mod cargo;
mod error;
pub mod facts;
pub mod identity;
pub mod kit;
pub mod lock;
pub mod patches;
pub mod project;
pub mod recorded;
pub mod stage;
pub mod toolchain;

pub use error::{Context, Error, Result};

/// The name of Dukovo's target to Rust.
pub const TARGET: &str = "x86_64-unknown-radix";
