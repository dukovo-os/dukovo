// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `secure-boot sign`: the boot programs of a release tree, signed on a
//! YubiKey (ADR 0966).
//!
//! `ob` builds a tree and signs its boot programs with the test key, so
//! that every build starts with Secure Boot on in QEMU. `ob release sign`
//! then runs [`sign_tree`] on the tree of its third build: each program's
//! test signature is taken off, the program without it must be the one
//! CI's build made, and the YubiKey's signature goes on in its place. What
//! is signed is therefore what two builds in two places agreed on, which
//! anyone can check by taking the signature off again (`secure-boot
//! verify-build`).
//!
//! Nothing is written until every program is signed and checked against
//! the CA, so a touch that times out, or a YubiKey that signs with
//! another key, leaves the tree as it was.

use std::path::Path;

use authenticode::cert::Certificate;
use authenticode::pe::{self, Verified};
use authenticode::{Signer, pkcs7};

use super::SIGNED_BOOT_FILES;
use crate::list::{Release, hex};

/// A program that was signed.
#[derive(Debug, PartialEq, Eq)]
pub struct Signed {
    /// Its path in the tree.
    pub path: &'static str,
    /// The common name of the certificate that signed it.
    pub signer: String,
}

/// Signs each of [`SIGNED_BOOT_FILES`] in the tree `tree` with `signer`,
/// in place, after checking that it is the same program as the one at the
/// same path of `unsigned_from`, CI's tree, once each is stripped of its
/// signatures, and that the new signature verifies against `ca`, the DER
/// of the CA's certificate.
///
/// # Errors
///
/// If a program is missing or is not a file, differs from CI's, cannot be
/// signed, or its signature does not verify against the CA. Then no file
/// is changed. A file that cannot be written after others were is named,
/// with those already signed.
pub fn sign_tree(
    tree: &Path,
    unsigned_from: &Path,
    signer: &dyn Signer,
    ca: &[u8],
) -> Result<Vec<Signed>, String> {
    let ca = Certificate::parse(ca).map_err(|err| format!("the CA's certificate: {err}"))?;
    let mut unsigned = Vec::new();
    for path in SIGNED_BOOT_FILES {
        let (here, ci) =
            (stripped(&tree.join(path), path)?, stripped(&unsigned_from.join(path), path)?);
        if here != ci {
            return Err(format!(
                "{path} is not CI's build: its SHA-256 without the signature is {} here and {} \
                 in {}, so nothing was signed",
                digest(&here),
                digest(&ci),
                unsigned_from.display()
            ));
        }
        unsigned.push(here);
    }
    let mut signed = Vec::new();
    for (path, image) in SIGNED_BOOT_FILES.iter().zip(&unsigned) {
        let sign = || -> Result<Vec<u8>, String> {
            let hash = pe::image_hash(image).map_err(|err| err.to_string())?;
            let signature =
                pkcs7::authenticode(&hash, signer, &[]).map_err(|err| err.to_string())?;
            pe::add_signature(image, &signature).map_err(|err| err.to_string())
        };
        let file = sign().map_err(|err| format!("{path}: {err}"))?;
        let verified = verified_by(path, &file, &ca)?;
        signed.push((file, verified));
    }
    let mut done = Vec::new();
    for (path, (file, verified)) in SIGNED_BOOT_FILES.iter().zip(signed) {
        replace(&tree.join(path), &file).map_err(|err| {
            let names: Vec<&str> = done.iter().map(|s: &Signed| s.path).collect();
            format!(
                "{err}; signed before it: {}",
                if names.is_empty() { "none".into() } else { names.join(", ") }
            )
        })?;
        done.push(Signed { path, signer: verified.signer.unwrap_or_default() });
    }
    Ok(done)
}

/// Checks that `image`, the program at `path`, has a signature that the
/// CA `ca` vouches for, as firmware checks it against db.
///
/// # Errors
///
/// If the program cannot be read, or no signature on it verifies.
pub fn verified_by(path: &str, image: &[u8], ca: &Certificate<'_>) -> Result<Verified, String> {
    pe::verify(image, std::slice::from_ref(ca))
        .map_err(|err| format!("{path} is not signed by the Secure Boot CA: {err}"))
}

/// The program at `path` without its signatures: `name` is its place in
/// the tree, for messages.
fn stripped(path: &Path, name: &str) -> Result<Vec<u8>, String> {
    let kind =
        std::fs::symlink_metadata(path).map_err(|err| format!("{}: {err}", path.display()))?;
    if !kind.is_file() {
        return Err(format!("{} is not a file: {name} is signed where it is", path.display()));
    }
    let bytes = std::fs::read(path).map_err(|err| format!("{}: {err}", path.display()))?;
    pe::strip(&bytes).map_err(|err| format!("{}: {err}", path.display()))
}

fn digest(bytes: &[u8]) -> String {
    hex(ring::digest::digest(&ring::digest::SHA256, bytes).as_ref())
}

/// Writes `bytes` to `path` with the mode the file had: beside it first,
/// then moved over it, so that a failure leaves the old file whole.
pub(crate) fn replace(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let name =
        path.file_name().map_or_else(String::new, |name| name.to_string_lossy().into_owned());
    let beside = path.with_file_name(format!(".{name}.signing"));
    let write = || -> std::io::Result<()> {
        let mode = std::fs::metadata(path)?.permissions();
        std::fs::write(&beside, bytes)?;
        std::fs::set_permissions(&beside, mode)?;
        std::fs::rename(&beside, path)
    };
    write().map_err(|err| {
        let _ = std::fs::remove_file(&beside);
        format!("{}: {err}", path.display())
    })
}

/// Checks that each of [`SIGNED_BOOT_FILES`] that `release` lists is, in
/// the tree `tree` that a medium is made from, signed by the CA `ca`
/// (DER), and gives how many were.
///
/// # Errors
///
/// The first program that is not a file, cannot be read or does not
/// verify.
pub fn check_listed(tree: &Path, release: &Release, ca: &[u8]) -> Result<usize, String> {
    let ca = Certificate::parse(ca).map_err(|err| format!("the CA's certificate: {err}"))?;
    let mut checked = 0;
    for path in SIGNED_BOOT_FILES {
        if !release.files.iter().any(|entry| entry.path == path && entry.file().is_some()) {
            continue;
        }
        let file = tree.join(path);
        let kind =
            std::fs::symlink_metadata(&file).map_err(|err| format!("{}: {err}", file.display()))?;
        if !kind.is_file() {
            return Err(format!("{} is not a file", file.display()));
        }
        let image = std::fs::read(&file).map_err(|err| format!("{}: {err}", file.display()))?;
        verified_by(path, &image, &ca)?;
        checked += 1;
    }
    Ok(checked)
}
