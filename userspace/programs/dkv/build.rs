// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Says that Radix is a target_os, for ob's build of the crate, where the
//! workspace's lints do not reach.

#![forbid(unsafe_code)]

fn main() {
    // Naming a file keeps Cargo from running this again whenever the
    // newest time among the crate's files differs from its last build's,
    // as it does in a build CI restores (ADR 0928).
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rustc-check-cfg=cfg(target_os, values(\"radix\"))");
}
