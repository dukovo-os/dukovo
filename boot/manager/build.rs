// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Link arguments for the boot manager: the image says it runs with no page
//! both writable and executable (`/NXCOMPAT`) and may be loaded anywhere
//! (`/DYNAMICBASE`), as firmware that enforces memory protection and
//! Secure Boot's checks expect (design 3.1), and carries no time of its
//! link (`/Brepro`) and no debug record (`/DEBUG:NONE`), so that two builds
//! are the same bytes. `ob` checks the result.
//!
//! It also gives the program the menu's letters: the file `ob` draws,
//! named by `DUKOVO_BOOT_ASSETS`, is copied to `letters.bin` in the output
//! directory, which the program includes. Without the variable (a plain
//! `cargo clippy`) the file is empty and the program draws text only.

#![forbid(unsafe_code)]

use std::path::PathBuf;
use std::{env, fs};

fn main() {
    // The host build of the workspace links nothing with `lld-link`.
    if env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "uefi") {
        println!("cargo:rustc-link-arg-bins=/NXCOMPAT");
        println!("cargo:rustc-link-arg-bins=/DYNAMICBASE");
        // The COFF header's time stamp is a hash of the image, not the time
        // of the link, so that two builds of one commit are the same bytes
        // (ADR 0535). The image carries no debug record either: its ID is a
        // hash of the PDB, which names the build's own folders.
        println!("cargo:rustc-link-arg-bins=/Brepro");
        println!("cargo:rustc-link-arg-bins=/DEBUG:NONE");
    }
    println!("cargo:rerun-if-changed=build.rs");
    letters();
}

/// Puts the letters' file, or an empty one, where the program reads it.
fn letters() {
    println!("cargo:rerun-if-env-changed=DUKOVO_BOOT_ASSETS");
    let out =
        PathBuf::from(env::var_os("OUT_DIR").expect("cargo sets OUT_DIR")).join("letters.bin");
    let bytes = match env::var_os("DUKOVO_BOOT_ASSETS") {
        Some(path) => {
            println!("cargo:rerun-if-changed={}", PathBuf::from(&path).display());
            fs::read(&path)
                .unwrap_or_else(|why| panic!("{}: {why}", PathBuf::from(&path).display()))
        }
        None => Vec::new(),
    };
    fs::write(&out, bytes).unwrap_or_else(|why| panic!("{}: {why}", out.display()));
}
