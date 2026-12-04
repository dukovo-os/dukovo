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
//!
//! The SHA-256 of the speech file `ob` joins is named by
//! `DUKOVO_SPEECH_SHA256` (64 hex digits) and written as `speech_hash.rs`
//! in the output directory for `speech::data`, which names the file the
//! program reads by it; a build without the variable has no speech file.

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
    speech_hash();
}

/// Writes the hash of the speech file the manager reads as a constant of
/// the library: `Some` of its 32 bytes, or `None`.
fn speech_hash() {
    println!("cargo:rerun-if-env-changed=DUKOVO_SPEECH_SHA256");
    let hash = env::var("DUKOVO_SPEECH_SHA256").ok().map(|text| {
        let digits: Vec<u8> =
            text.bytes().map(hex_digit).collect::<Option<_>>().unwrap_or_default();
        assert!(digits.len() == 64, "DUKOVO_SPEECH_SHA256 is {text:?}, not 64 hex digits");
        let bytes: Vec<String> =
            digits.chunks(2).map(|pair| format!("{:#04x}", pair[0] << 4 | pair[1])).collect();
        format!("[{}]", bytes.join(", "))
    });
    let value = hash.map_or_else(|| String::from("None"), |bytes| format!("Some({bytes})"));
    let out =
        PathBuf::from(env::var_os("OUT_DIR").expect("cargo sets OUT_DIR")).join("speech_hash.rs");
    let source = format!(
        "/// The SHA-256 of the `speech.dat` this boot manager reads, from `ob`'s \
         `DUKOVO_SPEECH_SHA256`. A build without it (a plain Cargo build, the host tests) has \
         none, and speaks nothing.\npub const EXPECTED: Option<[u8; 32]> = {value};\n"
    );
    fs::write(&out, source).unwrap_or_else(|why| panic!("{}: {why}", out.display()));
}

/// The value of the hex digit `byte`, as `ob` writes them or in capitals.
fn hex_digit(byte: u8) -> Option<u8> {
    char::from(byte).to_digit(16).and_then(|digit| u8::try_from(digit).ok())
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
