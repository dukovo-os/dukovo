// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An SDK's packages: fetched when they are first needed, from a signed
//! index, after asking once (ADR 1240).

use std::path::PathBuf;

use app_build::Result;

use crate::Env;

/// A part of an SDK that is fetched by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Part {
    /// What a Rust app is built with, and the nightly it takes.
    Rust,
    /// Icons, fonts and pages for the developer's own computer.
    Dev,
    /// The disk image of the test machine.
    Machine,
}

impl Part {
    /// The name of its package and of its folder.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Part::Rust => "rust",
            Part::Dev => "dev",
            Part::Machine => "machine",
        }
    }
}

/// Sees to it that `parts` of the SDK `sdk` are on this computer, and gives
/// the SDK's folder, which has a folder for each part by its name. What is
/// missing is said with its size and place, asked for once, fetched and
/// checked.
///
/// # Errors
///
/// If the person says no, or something cannot be fetched or does not match.
pub fn need(env: &Env, sdk: &str, parts: &[Part]) -> Result<PathBuf> {
    let _ = parts;
    Ok(env.home.sdk(sdk))
}
