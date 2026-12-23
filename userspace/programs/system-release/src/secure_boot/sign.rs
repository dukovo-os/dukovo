// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `secure-boot sign`: the boot programs of a release tree, signed on a
//! YubiKey (ADR 0966).
//!
//! `ob` builds a tree and signs its boot programs with the test key, so
//! that every build starts with Secure Boot on in QEMU. `ob release sign`
//! then runs [`sign_tree`] on the tree of its third build, once the three
//! builds' release lists are the same: each program must be the file that
//! list names, its test signature is taken off, and the YubiKey's goes on
//! in its place. What is signed is therefore what three builds in two
//! places agreed on, which anyone can check by taking the signature off
//! again (`secure-boot verify-build`).
//!
//! One program changes by more than its signature. Rescue's boot archive
//! is made of the release's files, the boot manager among them, and
//! `startup/live.efi` names the archive by its SHA-256 ([`crate::rescue`]):
//! once the boot manager is signed, the archive is another, and live.efi
//! names it anew ([`renamed_live`]) before it is signed. Everything else
//! in live.efi stays as built, so `verify-build` makes the same change and
//! compares.
//!
//! Nothing is written until every program is signed and checked against
//! the CA, so a touch that times out, or a YubiKey that signs with
//! another key, leaves the tree as it was.

use std::path::{Path, PathBuf};

use authenticode::cert::Certificate;
use authenticode::pe::{self, Verified};
use authenticode::{Signer, pkcs7};

use super::SIGNED_BOOT_FILES;
use crate::list::{Entry, Release, hex};
use crate::rescue;

/// The boot manager's path in the tree, which Rescue's archive holds.
const MANAGER: &str = SIGNED_BOOT_FILES[0];

/// The slot's startup image.
const SLOT: &str = SIGNED_BOOT_FILES[1];

/// Rescue's startup image, which names its archive.
const LIVE: &str = SIGNED_BOOT_FILES[2];

/// The memory test.
const MEMTEST: &str = SIGNED_BOOT_FILES[3];

/// The word a startup image names its boot archive by.
const BOOTFS: &str = "bootfs";

/// A program that was signed.
#[derive(Debug, PartialEq, Eq)]
pub struct Signed {
    /// Its path in the tree.
    pub path: &'static str,
    /// The common name of the certificate that signed it.
    pub signer: String,
}

/// Signs each of [`SIGNED_BOOT_FILES`] in the tree `tree` with `signer`,
/// in place, after checking that each is the file `list` names, the list
/// the three builds agreed on, and that `live.efi` names Rescue's archive
/// of that list. `live.efi` is made to name the archive with the signed
/// boot manager in it. Each new signature must verify against `ca`, the
/// DER of the CA's certificate.
///
/// # Errors
///
/// If a program is missing, is not a file or is not the one `list` names,
/// `live.efi` does not name the tree's archive, a program cannot be
/// signed, or its signature does not verify against the CA. Then no file
/// is changed. A file that cannot be written after others were is named,
/// with those already signed.
pub fn sign_tree(
    tree: &Path,
    list: &Release,
    signer: &dyn Signer,
    ca: &[u8],
) -> Result<Vec<Signed>, String> {
    let ca = Certificate::parse(ca).map_err(|err| format!("the CA's certificate: {err}"))?;
    let [manager, slot, live, memtest] = SIGNED_BOOT_FILES.map(|path| {
        let bytes = listed(tree, list, path)?;
        pe::strip(&bytes).map_err(|err| format!("{path}: {err}"))
    });
    let (manager, slot, live, memtest) = (manager?, slot?, live?, memtest?);
    // The tree's archive must be the one live.efi names, or the list is
    // not the tree's and the archive made below would not be the release's.
    let built =
        rescue::archive(list, &|entry: &Entry| tree.join(&entry.path), &mut std::io::sink())?;
    if named_archive(&live)? != built.sha256 {
        return Err(format!(
            "{LIVE} does not name Rescue's archive of the tree as the list has it, so the list is \
             not this tree's build; nothing was signed"
        ));
    }
    let sign = |path: &str, image: &[u8]| -> Result<(Vec<u8>, Verified), String> {
        let file = signed(image, signer).map_err(|err| format!("{path}: {err}"))?;
        let verified = verified_by(path, &file, &ca)?;
        Ok((file, verified))
    };
    // Everything but live.efi first, within one touch of the YubiKey.
    let (manager, slot, memtest) =
        (sign(MANAGER, &manager)?, sign(SLOT, &slot)?, sign(MEMTEST, &memtest)?);
    // The signed boot manager waits beside the old one, where Rescue's
    // archive is read from it.
    let waiting = Waiting::write(&tree.join(MANAGER), &manager.0)?;
    let archive = archive_with(tree, list, &manager.0, waiting.path())?;
    let live = sign(LIVE, &renamed_live(&live, &archive)?)?;
    let done = [manager, slot, live, memtest];
    let mut written: Vec<Signed> = Vec::new();
    for (path, (file, verified)) in SIGNED_BOOT_FILES.iter().zip(done) {
        let put = if *path == MANAGER { waiting.keep() } else { replace(&tree.join(path), &file) };
        put.map_err(|err| {
            let names: Vec<&str> = written.iter().map(|program| program.path).collect();
            format!(
                "{err}; signed before it: {}",
                if names.is_empty() { "none".into() } else { names.join(", ") }
            )
        })?;
        written.push(Signed { path, signer: verified.signer.unwrap_or_default() });
    }
    Ok(written)
}

/// `image`, unsigned, with an Authenticode signature by `signer` added.
fn signed(image: &[u8], signer: &dyn Signer) -> Result<Vec<u8>, String> {
    let hash = pe::image_hash(image).map_err(|err| err.to_string())?;
    let signature = pkcs7::authenticode(&hash, signer, &[]).map_err(|err| err.to_string())?;
    pe::add_signature(image, &signature).map_err(|err| err.to_string())
}

/// The SHA-256 of the boot archive the unsigned startup image `image`
/// names.
fn named_archive(image: &[u8]) -> Result<[u8; 32], String> {
    let read = crate::image::read(image).map_err(|why| format!("{LIVE}: {why}"))?;
    read.modules
        .modules
        .iter()
        .find(|module| module.word == BOOTFS)
        .map(|module| module.file.sha256)
        .ok_or_else(|| format!("{LIVE} names no {BOOTFS} archive"))
}

/// `live`, Rescue's unsigned startup image, naming the archive whose
/// SHA-256 is `archive`; everything else in it is as it was.
///
/// # Errors
///
/// If `live` is not an unsigned startup image that names a boot archive.
pub fn renamed_live(live: &[u8], archive: &[u8; 32]) -> Result<Vec<u8>, String> {
    startup_image::modules::with_hash(live, BOOTFS, archive).map_err(|err| format!("{LIVE}: {err}"))
}

/// The SHA-256 of Rescue's archive of the release `list` lists, with the
/// boot manager `manager`, whose bytes are in the file `manager_file`, in
/// place of the one the list names, and the rest of the files from `tree`.
///
/// # Errors
///
/// If a file is not the one the list names, or cannot be read.
fn archive_with(
    tree: &Path,
    list: &Release,
    manager: &[u8],
    manager_file: &Path,
) -> Result<[u8; 32], String> {
    let mut list = list.clone();
    let entry = list
        .files
        .iter_mut()
        .find(|entry| entry.path == MANAGER)
        .ok_or_else(|| format!("the release lists no {MANAGER}"))?;
    entry.sha256 = Some(hex(ring::digest::digest(&ring::digest::SHA256, manager).as_ref()));
    entry.size = Some(manager.len() as u64);
    let file = |entry: &Entry| {
        if entry.path == MANAGER { manager_file.to_path_buf() } else { tree.join(&entry.path) }
    };
    Ok(rescue::archive(&list, &file, &mut std::io::sink())?.sha256)
}

/// [`archive_with`] for the boot manager `manager` held in memory: it
/// waits in a hidden file beside the tree's own while the archive is
/// read, and is gone after.
///
/// # Errors
///
/// As [`archive_with`], and if the file cannot be written.
pub fn archive_with_bytes(tree: &Path, list: &Release, manager: &[u8]) -> Result<[u8; 32], String> {
    let waiting = Waiting::write(&tree.join(MANAGER), manager)?;
    archive_with(tree, list, manager, waiting.path())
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

/// The bytes of the file at `path` of `tree`, which must be a file and the
/// one `list` names.
fn listed(tree: &Path, list: &Release, path: &str) -> Result<Vec<u8>, String> {
    let (sha256, size) = list
        .files
        .iter()
        .find(|entry| entry.path == path)
        .and_then(Entry::file)
        .ok_or_else(|| format!("the release lists no file {path}"))?;
    let file = tree.join(path);
    let kind =
        std::fs::symlink_metadata(&file).map_err(|err| format!("{}: {err}", file.display()))?;
    if !kind.is_file() {
        return Err(format!("{} is not a file: {path} is signed where it is", file.display()));
    }
    let bytes = std::fs::read(&file).map_err(|err| format!("{}: {err}", file.display()))?;
    let held = hex(ring::digest::digest(&ring::digest::SHA256, &bytes).as_ref());
    if held != sha256 || bytes.len() as u64 != size {
        return Err(format!(
            "{path} is not the file the builds agreed on: its SHA-256 is {held} here and {sha256} \
             in the release list, so nothing was signed"
        ));
    }
    Ok(bytes)
}

/// A signed file written beside the one it replaces, which [`Waiting::keep`]
/// moves over it; dropped without that, it is removed.
struct Waiting {
    path: PathBuf,
    target: PathBuf,
    kept: std::cell::Cell<bool>,
}

impl Waiting {
    /// Writes `bytes` beside `target`, with its mode.
    fn write(target: &Path, bytes: &[u8]) -> Result<Waiting, String> {
        let waiting = Waiting {
            path: beside(target),
            target: target.to_path_buf(),
            kept: std::cell::Cell::new(false),
        };
        let write = || -> std::io::Result<()> {
            let mode = std::fs::metadata(target)?.permissions();
            std::fs::write(&waiting.path, bytes)?;
            std::fs::set_permissions(&waiting.path, mode)
        };
        write().map_err(|err| format!("{}: {err}", waiting.path.display()))?;
        Ok(waiting)
    }

    fn path(&self) -> &Path {
        &self.path
    }

    /// Moves the file over the one it replaces.
    fn keep(&self) -> Result<(), String> {
        std::fs::rename(&self.path, &self.target)
            .map_err(|err| format!("{}: {err}", self.target.display()))?;
        self.kept.set(true);
        Ok(())
    }
}

impl Drop for Waiting {
    fn drop(&mut self) {
        if !self.kept.get() {
            // Nothing else names the file, and a failure here leaves a
            // hidden file the next signing writes over.
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

/// Where a file's replacement waits: a hidden name beside it.
fn beside(path: &Path) -> PathBuf {
    let name =
        path.file_name().map_or_else(String::new, |name| name.to_string_lossy().into_owned());
    path.with_file_name(format!(".{name}.signing"))
}

/// Writes `bytes` to `path` with the mode the file had: beside it first,
/// then moved over it, so that a failure leaves the old file whole.
pub(crate) fn replace(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let waiting = Waiting::write(path, bytes)?;
    waiting.keep()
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
