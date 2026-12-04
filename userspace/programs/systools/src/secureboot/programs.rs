// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The programs the firmware starts on this machine, read from the EFI
//! system partitions without mounting them, and who signed each: the boot
//! manager, each slot's startup image and memory test, Rescue's, and the
//! Windows Boot Manager where there is one. `secureboot update-dbx`
//! checks a revocation list against them, since a list that names one of
//! them would stop the machine from starting it, and `status` reads the
//! boot manager's signer.
//!
//! When a partition cannot be read here, `boot-setup status` shows what it
//! holds.

use authenticode::{pe, pkcs7};

use crate::probe;
use crate::sysupdate::esp_slot::{Partition, ROOT};
use crate::sysupdate::keep_boot::{FALLBACK, MANAGER};
use crate::sysupdate::place::EFI_SYSTEM;

/// The largest program read: bigger than any this system or Windows
/// puts on a partition.
pub(crate) const MOST: usize = 64 << 20;

/// The Windows Boot Manager, where Windows keeps it.
pub(crate) const WINDOWS: &str = "EFI/Microsoft/Boot/bootmgfw.efi";

/// Where each program the firmware starts is on a partition. The fallback
/// path is Dukovo's boot manager or what another system put there, and is
/// checked either way, since the firmware starts either.
pub(crate) fn paths() -> Vec<String> {
    let mut paths = vec![MANAGER.to_string(), FALLBACK.to_string()];
    for slot in ["a", "b"] {
        paths.push(format!("{ROOT}/{slot}/startup.efi"));
        paths.push(format!("{ROOT}/{slot}/memtest.efi"));
    }
    for rescue in ["boot/rescue", "boot/rescue.old"] {
        paths.push(format!("{rescue}/startup/live.efi"));
        paths.push(format!("{rescue}/startup/memtest"));
    }
    paths.push(WINDOWS.to_string());
    paths
}

/// A program on a partition.
#[derive(Debug)]
pub struct Program {
    /// Where it is, for messages: `vda1: EFI/Dukovo/boot.efi`.
    pub place: String,
    /// Its bytes.
    pub bytes: Vec<u8>,
}

/// The programs `partition` holds, of the paths the firmware starts.
///
/// # Errors
///
/// The reason, when the partition or a file on it cannot be read, or a
/// file is larger than any program of a system.
pub fn on_partition(partition: &dyn Partition) -> Result<Vec<Program>, String> {
    let mut found = Vec::new();
    for path in paths() {
        let place = format!("{}: {path}", partition.name());
        let Some(bytes) =
            partition.read(&path, MOST + 1).map_err(|why| format!("{place}: {why}"))?
        else {
            continue;
        };
        if bytes.len() > MOST {
            return Err(format!("{place} is larger than any program of a system"));
        }
        found.push(Program { place, bytes });
    }
    Ok(found)
}

/// The EFI system partitions among `devices` (each a name and whether it
/// is a partition), whose type `parttype` gives by name.
#[must_use]
pub fn efi_partitions(
    devices: &[(String, bool)],
    parttype: impl Fn(&str) -> Option<String>,
) -> Vec<String> {
    devices
        .iter()
        .filter(|(_, partition)| *partition)
        .filter(|(name, _)| {
            parttype(name)
                .is_some_and(|kind| EFI_SYSTEM.contains(&kind.to_ascii_lowercase().as_str()))
        })
        .map(|(name, _)| name.clone())
        .collect()
}

/// The names of every EFI system partition of this machine, on every
/// disk, not only the disks of the running system: a Windows Boot Manager
/// on another disk is started by the same firmware.
///
/// # Errors
///
/// The reason, when the kernel's list of disks cannot be read.
pub fn all_partitions() -> Result<Vec<String>, String> {
    let devices = probe::devices().map_err(|err| format!("{}: {err}", probe::BLOCKS))?;
    Ok(efi_partitions(&devices, |name| probe::block_text(name, "parttype")))
}

/// The common names of the certificates that signed `image` and whose
/// signature vouches for it: what the firmware would accept as signed.
/// None for an unsigned program.
///
/// # Errors
///
/// The reason, when `image` is not a program the signature format covers.
pub fn signers(image: &[u8]) -> Result<Vec<String>, String> {
    let hash = pe::image_hash(image).map_err(|err| err.to_string())?;
    let signatures = pe::signatures(image).map_err(|err| err.to_string())?;
    Ok(signatures
        .into_iter()
        .filter_map(|content| pkcs7::Signature::parse(content).ok())
        .filter(|signature| signature.image_hash() == hash)
        .filter_map(|signature| {
            let signer = signature.verify().ok()?;
            Some(signer.common_name().unwrap_or_else(|| String::from("an unnamed signer")))
        })
        .collect())
}

#[cfg(test)]
mod tests;
