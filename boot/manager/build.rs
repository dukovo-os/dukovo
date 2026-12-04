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
//!
//! The lowest generation of a startup image's stub that the manager starts
//! is `ob`'s `STUB_SBAT_GENERATION`, named by `DUKOVO_STUB_SBAT_GENERATION`
//! and written as `sbat_level.rs` in the output directory for `sbat`; a
//! build without the variable starts every generation.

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
    stub_generation();
}

/// Writes the lowest stub generation the manager starts as a constant of
/// the library.
fn stub_generation() {
    println!("cargo:rerun-if-env-changed=DUKOVO_STUB_SBAT_GENERATION");
    let generation = match env::var("DUKOVO_STUB_SBAT_GENERATION") {
        Ok(text) => text.parse::<u32>().unwrap_or_else(|why| {
            panic!("DUKOVO_STUB_SBAT_GENERATION is {text:?}, not a generation: {why}")
        }),
        Err(_) => 0,
    };
    let out =
        PathBuf::from(env::var_os("OUT_DIR").expect("cargo sets OUT_DIR")).join("sbat_level.rs");
    let source = format!(
        "/// The lowest generation of a startup image's stub the manager starts, from \
         `ob`'s `STUB_SBAT_GENERATION`.\npub const MIN_STUB_GENERATION: u32 = {generation};\n"
    );
    fs::write(&out, source).unwrap_or_else(|why| panic!("{}: {why}", out.display()));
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
