// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The boot programs of a release as the update server serves it:
//! `secure-boot verify-build` and `fetch` (ADR 0966).
//!
//! A signed release's boot programs differ from the build of its commit
//! by their signatures alone, and the release list names them by the hash
//! of the signed file. [`read`] fetches each program of
//! [`SIGNED_BOOT_FILES`] from the server, checks it against the signed
//! list and the CA, and checks that, taken without its signature, it is
//! the program of the local build; it also checks that the whole list is
//! the local build's list but for those four entries' hashes and sizes.
//! So "signed" never hides "different". `verify-build` stops there.
//! `fetch` also puts the served programs into the local tree, which is
//! what the install stick and the ISO carry, so that `medium` finds the
//! files the signed list names.

use std::path::Path;

use authenticode::cert::Certificate;
use authenticode::pe;

use super::SIGNED_BOOT_FILES;
use super::sign::{archive_with_bytes, renamed_live, verified_by};
use crate::list::{Entry, Release, hex};
use crate::repo;

/// Reads release `local.version` as the update server at `base` serves
/// it, from the first root `first`, and gives each signed boot program as
/// served, by its path.
///
/// # Errors
///
/// If the server does not offer the release, its list differs from
/// `local` in more than the signed programs' hashes and sizes, a program
/// is not what the list says or is not signed by the CA `ca`, or is not,
/// without its signature, the program of the tree `tree`.
pub fn read(
    base: &tuf::Url,
    first: &[u8],
    tree: &Path,
    local: &Release,
    ca: &[u8],
) -> Result<Vec<(&'static str, Vec<u8>)>, String> {
    let ca = Certificate::parse(ca).map_err(|err| format!("the CA's certificate: {err}"))?;
    let version = &local.version;
    let path = repo::target_path(version);
    let list = repo::read_served(base, first)?
        .into_iter()
        .find_map(|(served, bytes)| (served == path).then_some(bytes))
        .ok_or_else(|| format!("{base} does not offer Dukovo {version}"))?;
    let served = Release::parse(&list).map_err(|err| format!("{base}: {err}"))?;
    differs_by_signatures_only(&served, local)?;
    let mut programs: Vec<(&'static str, Vec<u8>)> = Vec::new();
    for path in SIGNED_BOOT_FILES {
        let (sha256, size) =
            served.files.iter().find(|entry| entry.path == path).and_then(Entry::file).ok_or_else(
                || format!("the Dukovo {version} that {base} serves lists no file {path}"),
            )?;
        let url =
            base.resolve(&format!("files/{sha256}")).map_err(|err| format!("{base}: {err}"))?;
        let bytes = tuf::fetch::fetch(&url, size).map_err(|err| format!("{url}: {err}"))?;
        if bytes.len() as u64 != size
            || hex(ring::digest::digest(&ring::digest::SHA256, &bytes).as_ref()) != sha256
        {
            return Err(format!("{url} is not the file the signed list names for {path}"));
        }
        verified_by(path, &bytes, &ca)?;
        let built = std::fs::read(tree.join(path))
            .map_err(|err| format!("{}: {err}", tree.join(path).display()))?;
        let mut built = strip(path, &built)?;
        if path == SIGNED_BOOT_FILES[2] {
            // live.efi names Rescue's archive, which holds the boot manager
            // as served: the one program that differs by more than its
            // signature (`sign`).
            let manager = &programs
                .first()
                .ok_or("the boot manager comes before live.efi in SIGNED_BOOT_FILES")?
                .1;
            let archive = archive_with_bytes(tree, local, manager)?;
            built = renamed_live(&built, &archive)?;
        }
        if strip(path, &bytes)? != built {
            return Err(format!(
                "{path} as served, without its signature, is not the program this checkout builds"
            ));
        }
        programs.push((path, bytes));
    }
    Ok(programs)
}

fn strip(path: &str, image: &[u8]) -> Result<Vec<u8>, String> {
    pe::strip(image).map_err(|err| format!("{path}: {err}"))
}

/// Checks that `served` and `local` list the same release but for the
/// hash and size of each signed boot program.
fn differs_by_signatures_only(served: &Release, local: &Release) -> Result<(), String> {
    let same_fields = served.format == local.format
        && served.version == local.version
        && served.commit == local.commit
        && served.toolchain == local.toolchain
        && served.built == local.built
        && served.updates_from == local.updates_from;
    if !same_fields {
        return Err(format!(
            "the release list served for Dukovo {} is not the one this checkout builds: its \
             version, commit, toolchain, build time or oldest update differs",
            local.version
        ));
    }
    if served.files.len() != local.files.len() {
        return Err(format!(
            "the release served lists {} entries and this checkout's build {}",
            served.files.len(),
            local.files.len()
        ));
    }
    for (served, local) in served.files.iter().zip(&local.files) {
        let signed = SIGNED_BOOT_FILES.contains(&served.path.as_str());
        let same = if signed {
            (&served.path, served.kind, &served.mode) == (&local.path, local.kind, &local.mode)
        } else {
            served == local
        };
        if !same {
            return Err(format!(
                "{} differs between the release served and this checkout's build",
                served.path
            ));
        }
    }
    Ok(())
}
