// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The boot programs' workspace, `boot/` (ADR 0960): Dukovo's boot
//! manager and the startup image's stub, UEFI applications, and the
//! libraries they share with `ob`.
//!
//! The programs build for [`TARGET`]; the libraries that make no firmware
//! calls ([`HOST_LIBRARIES`]) are also built and tested on the host, by
//! `ob test unit` and `ob lint`.

use crate::{Ctx, process};

/// The target the boot programs build for.
pub const TARGET: &str = "x86_64-unknown-uefi";

/// The boot workspace's libraries that make no firmware calls, tested on
/// the host.
pub const HOST_LIBRARIES: &[&str] = &["fatmap", "startup-image"];

/// A Cargo command for the boot workspace, with its own output directory.
pub fn cargo(ctx: &Ctx, subcommand: &str) -> std::process::Command {
    let mut cmd = process::cargo(ctx);
    cmd.args([subcommand, "--manifest-path", "boot/Cargo.toml"])
        .arg("--target-dir")
        .arg(ctx.target.join("boot"));
    cmd
}
