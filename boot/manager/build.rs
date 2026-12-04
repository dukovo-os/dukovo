// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Link arguments for the boot manager: the image says it runs with no page
//! both writable and executable (`/NXCOMPAT`) and may be loaded anywhere
//! (`/DYNAMICBASE`), as firmware that enforces memory protection and
//! Secure Boot's checks expect (design 3.1). `ob` checks the result.

#![forbid(unsafe_code)]

use std::env;

fn main() {
    // The host build of the workspace links nothing with `lld-link`.
    if env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "uefi") {
        println!("cargo:rustc-link-arg-bins=/NXCOMPAT");
        println!("cargo:rustc-link-arg-bins=/DYNAMICBASE");
    }
    println!("cargo:rerun-if-changed=build.rs");
}
