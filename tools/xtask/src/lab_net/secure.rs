// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The signed boot chain of a lab machine that starts with Secure Boot on
//! (release 1.2 step 1b, 11.3): what dnsmasq hands such a machine instead
//! of the network GRUB that `ob lab` builds, which no firmware with
//! Secure Boot on would start.
//!
//! The chain is Ubuntu's own, fetched as packages and unpacked without
//! installing them, each pinned by the SHA-256 of the package as Ubuntu's
//! archive index lists it, as [`crate::baseline`] pins the kernel:
//!
//! - `shimx64.efi`, from `shim-signed`: Microsoft signed it, so the
//!   machine's db needs Microsoft's UEFI CA, which `secureboot enroll
//!   dukovo` adds when the firmware lacks it;
//! - `grubx64.efi`, which is `grubnetx64.efi.signed` of
//!   `grub-efi-amd64-signed`: Canonical signed the network GRUB, and the
//!   shim fetches its second stage by that name from the folder it was
//!   fetched from.
//!
//! The writer's kernel is the third piece, [`crate::baseline::fetch_signed`]:
//! the baseline's own kernel, as Canonical signs it. The shim checks the
//! GRUB, and the GRUB's `linux` command has the shim check the kernel,
//! against the Canonical certificate the shim holds. The writer's
//! initramfs is not checked, as on Ubuntu, and comes over the lab's own
//! network. The files' places in the TFTP folder and the script the signed
//! GRUB reads are the contract of dukovo-lab's docs/net-boot.md. When a
//! download is refused, the error names each address tried.

use std::path::PathBuf;
use std::process::Command;

use crate::process::{self, step};
use crate::{Ctx, Error, Result, baseline};

/// Where Ubuntu's packages that the chain is made of are cached, beside
/// the Linux baseline's.
const CACHE: &str = ".cache/lab-secure-chain";

/// A package of Ubuntu's archive, as pinned.
struct Pinned {
    name: &'static str,
    version: &'static str,
    /// Its folder in the archive.
    pool: &'static str,
    sha256: &'static str,
    /// The file of the unpacked package that the chain uses.
    file: &'static str,
}

/// Microsoft's shim, signed by Microsoft, version 15.8, in Ubuntu 24.04's
/// release pocket. `.latest` is the build that carries the newest SBAT
/// level; `.previous` is the older one for firmware whose revocations
/// have not caught up, which a lab machine with Dukovo's authority
/// enrolled has no need of.
const SHIM: Pinned = Pinned {
    name: "shim-signed",
    version: "1.58+15.8-0ubuntu1",
    pool: "pool/main/s/shim-signed",
    sha256: "ba9b5d80e5d886c30664f2bebfb5c2fcce3b9b40f16fc46cba49c19a91c8059c",
    file: "usr/lib/shim/shimx64.efi.signed.latest",
};

/// Canonical's signed network GRUB, GRUB 2.12 with Ubuntu's patches, from
/// 24.04's updates pocket.
const GRUB: Pinned = Pinned {
    name: "grub-efi-amd64-signed",
    version: "1.202.5+2.12-1ubuntu7.3",
    pool: "pool/main/g/grub2-signed",
    sha256: "8bd5cd99c3af82aab23af0f15f54c91799f343416412e122df661ef36a44a511",
    file: "usr/lib/grub/x86_64-efi-signed/grubnetx64.efi.signed",
};

/// The shim and the network GRUB, fetched and unpacked.
pub struct Chain {
    /// The shim, which dnsmasq names as the boot file.
    pub shim: PathBuf,
    /// The network GRUB, which the shim fetches beside itself.
    pub grub: PathBuf,
}

impl Pinned {
    fn deb(&self) -> String {
        format!("{}_{}_amd64.deb", self.name, self.version)
    }
}

/// Fetches and unpacks the chain's packages once, each into a folder of
/// its own, and gives the files.
pub fn chain(ctx: &Ctx) -> Result<Chain> {
    Ok(Chain { shim: unpacked(ctx, &SHIM)?, grub: unpacked(ctx, &GRUB)? })
}

/// The file of `package` that the chain uses, after fetching the package
/// when it is not in the cache with its pinned hash, and unpacking it.
fn unpacked(ctx: &Ctx, package: &Pinned) -> Result<PathBuf> {
    let cache = ctx.root.join(CACHE);
    let folder = cache.join(format!("{}_{}", package.name, package.version));
    let file = folder.join(package.file);
    if folder.join(".unpacked").exists() && file.exists() {
        return Ok(file);
    }
    let Some(dpkg_deb) = process::find_program("dpkg-deb") else {
        return Err(Error::new(format!(
            "a lab machine that starts with Secure Boot on boots Ubuntu's {} package, and \
             unpacking it takes dpkg-deb",
            package.name
        ))
        .hint("install dpkg, then ./ob lab again"));
    };
    process::create_dir(&cache)?;
    let deb = cache.join(package.deb());
    if !deb.exists() || process::sha256(ctx, &deb)? != package.sha256 {
        let what =
            format!("{} {}, for lab machines with Secure Boot on", package.name, package.version);
        baseline::download(ctx, &what, package.pool, &package.deb(), package.sha256, &deb)?;
    }
    if folder.exists() {
        std::fs::remove_dir_all(&folder)
            .map_err(|err| Error::new(format!("removing {}: {err}", folder.display())))?;
    }
    step(&format!("Unpacking {} {}", package.name, package.version));
    process::run(ctx, Command::new(dpkg_deb).arg("-x").arg(&deb).arg(&folder))?;
    if !file.exists() {
        return Err(Error::new(format!(
            "{} {} holds no {}, which the lab's signed chain takes from it",
            package.name, package.version, package.file
        )));
    }
    std::fs::write(folder.join(".unpacked"), package.version)
        .map_err(|err| Error::new(format!("writing {}: {err}", folder.display())))?;
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_packages_are_named_as_ubuntus_archive_names_them() {
        assert_eq!(SHIM.deb(), "shim-signed_1.58+15.8-0ubuntu1_amd64.deb");
        assert_eq!(GRUB.deb(), "grub-efi-amd64-signed_1.202.5+2.12-1ubuntu7.3_amd64.deb");
    }

    #[test]
    fn each_package_is_pinned_by_a_lower_case_sha256() {
        for package in [&SHIM, &GRUB] {
            assert_eq!(package.sha256.len(), 64, "{}", package.name);
            assert!(
                package.sha256.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()),
                "{}",
                package.name
            );
        }
    }

    #[test]
    fn the_chain_takes_the_signed_builds_of_the_shim_and_the_network_grub() {
        // Not `shimx64.efi`, which holds no Microsoft signature, and not
        // `grubx64.efi.signed`, a GRUB that reads its configuration from
        // the disk and not from the network.
        assert!(SHIM.file.ends_with("shimx64.efi.signed.latest"));
        assert!(GRUB.file.ends_with("grubnetx64.efi.signed"));
    }
}
