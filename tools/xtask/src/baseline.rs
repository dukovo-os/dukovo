// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Linux kernel `ob bench` holds Radix to (ADR 0290).
//!
//! The baseline used to be the CI runner's own kernel, so each Ubuntu
//! kernel update moved the bar with no change of ours: tmpfs open+close
//! went from 0.87 to 1.04 of Linux that way. Now it is one release of the
//! kernel a default install of Ubuntu 26.04 LTS boots, its generic
//! flavour (ADR 1000), pinned by the SHA-256 of its packages as Ubuntu's
//! archive index lists them. The same kernel is the Linux that CI's
//! virtual machine runs, that the lab's machines boot as their Linux twin,
//! and that dukovo.org's performance page compares with. `ob bench`
//! fetches the packages once into `.cache/linux-baseline`, unpacks them
//! without installing them and runs `depmod` on the copy, which Ubuntu's
//! package leaves to its installer, so that the Btrfs module and those it
//! needs can be found. Moving to a newer release is a change of its own
//! (all constants below), whose pull request shows the new bar.
//!
//! A lab machine that starts with Secure Boot on boots the same kernel as
//! Ubuntu signs it ([`fetch_signed`]): the `linux-image` package of the
//! same version, pinned the same way, whose `vmlinuz` Canonical signed and
//! the machine's shim checks.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::process::{self, step};
use crate::{Ctx, Error, Result};

/// The distribution whose default install boots the pinned kernel, as a
/// result file names it (ADR 1001).
pub const DISTRIBUTION: &str = "Ubuntu 26.04 LTS";

/// The pinned kernel's release, as `uname -r` gives it.
pub const RELEASE: &str = "7.0.0-48-generic";

/// Its packages' version, which the signed image has too.
const VERSION: &str = "7.0.0-48.48";

/// Where in the archive its packages are.
const POOL: &str = "pool/main/l/linux";

/// Where in the archive the signed kernel is: Ubuntu builds it from the
/// kernel's own sources in a package of its own, `linux-signed`.
const SIGNED_POOL: &str = "pool/main/l/linux-signed";

/// The signed kernel's package, `linux-image-<release>`, with its SHA-256.
/// It holds `boot/vmlinuz-<release>` alone, the unsigned package's kernel
/// with Canonical's signature, and it depends on the modules package
/// above, which is the same one.
const SIGNED_IMAGE: (&str, &str) =
    ("linux-image", "2dbea377706d1344c0bd9e98d094356e9698311bdc4d7b0aa457b42417e7d109");

/// Its packages, each with its SHA-256: the kernel, and its modules
/// (Btrfs is one). The kernel is the unsigned build of the one a default
/// install boots: the signed package ([`SIGNED_IMAGE`]) holds the same
/// kernel with a signature for Secure Boot, which only a lab machine that
/// starts with Secure Boot on checks.
const PACKAGES: &[(&str, &str)] = &[
    ("linux-image-unsigned", "c995ae110306d1f771496210556af90885080bb851d1b9943d5cead7390eb4cd"),
    ("linux-modules", "0f87d62c2a7204e4e27e7b7f7a3915d39b920fc1fac145fc315564b2d3a0f39b"),
];

/// Ubuntu's archive, then a mirror of it. Superseded kernels stay in the
/// archive's pool, so a pinned one can still be fetched after newer ones
/// come out.
pub(crate) const ARCHIVES: &[&str] =
    &["https://archive.ubuntu.com/ubuntu", "https://mirrors.edge.kernel.org/ubuntu"];

/// The pinned kernel, unpacked.
pub struct Baseline {
    /// Its image, `boot/vmlinuz-<release>`.
    pub kernel: PathBuf,
    /// The directory of its modules, with the `modules.dep` `depmod` wrote.
    pub modules: PathBuf,
}

/// The pinned packages, each as its name and SHA-256, for a result file
/// to name exactly which Linux it measured.
pub(crate) fn packages() -> impl Iterator<Item = (&'static str, &'static str)> {
    PACKAGES.iter().copied()
}

/// The file name of the package `name`.
pub(crate) fn deb_name(name: &str) -> String {
    format!("{name}-{RELEASE}_{VERSION}_amd64.deb")
}

/// The pinned kernel, fetched and unpacked once.
pub fn fetch(ctx: &Ctx) -> Result<Baseline> {
    let cache = ctx.root.join(".cache/linux-baseline");
    let dir = cache.join(RELEASE);
    let done = dir.join(".unpacked");
    let baseline = Baseline {
        kernel: dir.join(format!("boot/vmlinuz-{RELEASE}")),
        modules: dir.join("lib/modules").join(RELEASE),
    };
    if done.exists() && baseline.kernel.exists() && baseline.modules.join("modules.dep").exists() {
        return Ok(baseline);
    }
    let Some(dpkg_deb) = process::find_program("dpkg-deb") else {
        return Err(Error::new(format!(
            "the Linux baseline is Ubuntu's kernel {RELEASE}, and unpacking it takes dpkg-deb"
        ))
        .hint("install dpkg, or give a kernel with --linux-kernel"));
    };
    let depmod = ["/usr/sbin/depmod", "/sbin/depmod"]
        .iter()
        .map(PathBuf::from)
        .find(|path| path.exists())
        .or_else(|| process::find_program("depmod"))
        .ok_or_else(|| {
            Error::new(format!(
                "the Linux baseline is Ubuntu's kernel {RELEASE}, and finding its Btrfs \
                 module takes depmod"
            ))
            .hint("install kmod, or give a kernel with --linux-kernel")
        })?;
    process::create_dir(&cache)?;
    let partial = cache.join(format!("{RELEASE}.partial"));
    for stale in [&partial, &dir] {
        if stale.exists() {
            std::fs::remove_dir_all(stale)
                .map_err(|err| Error::new(format!("removing {}: {err}", stale.display())))?;
        }
    }
    for (name, sha256) in PACKAGES {
        let deb = cache.join(deb_name(name));
        if !deb.exists() || process::sha256(ctx, &deb)? != *sha256 {
            download(
                ctx,
                &format!("{name} {RELEASE}, the Linux baseline"),
                POOL,
                &deb_name(name),
                sha256,
                &deb,
            )
            .map_err(|err| err.hint("give a kernel with --linux-kernel"))?;
        }
        step(&format!("Unpacking {name} {RELEASE}, the Linux baseline"));
        process::run(ctx, Command::new(&dpkg_deb).arg("-x").arg(&deb).arg(&partial))?;
    }
    merge_usr(&partial)?;
    process::run(ctx, Command::new(depmod).arg("-b").arg(&partial).arg(RELEASE))?;
    std::fs::rename(&partial, &dir)
        .map_err(|err| Error::new(format!("moving it to {}: {err}", dir.display())))?;
    std::fs::write(&done, VERSION)
        .map_err(|err| Error::new(format!("writing {}: {err}", done.display())))?;
    Ok(baseline)
}

/// The pinned kernel as Ubuntu signs it, fetched and unpacked once: the
/// path of its `vmlinuz`, which shim accepts where the baseline's own
/// kernel, built without a signature, it refuses.
pub fn fetch_signed(ctx: &Ctx) -> Result<PathBuf> {
    let cache = ctx.root.join(".cache/linux-baseline");
    let dir = cache.join(format!("{RELEASE}-signed"));
    let kernel = dir.join(format!("boot/vmlinuz-{RELEASE}"));
    if dir.join(".unpacked").exists() && kernel.exists() {
        return Ok(kernel);
    }
    let Some(dpkg_deb) = process::find_program("dpkg-deb") else {
        return Err(Error::new(format!(
            "a lab machine that starts with Secure Boot on boots Ubuntu's signed kernel \
             {RELEASE}, and unpacking it takes dpkg-deb"
        ))
        .hint("install dpkg, then ./ob lab again"));
    };
    process::create_dir(&cache)?;
    let partial = cache.join(format!("{RELEASE}-signed.partial"));
    for stale in [&partial, &dir] {
        if stale.exists() {
            std::fs::remove_dir_all(stale)
                .map_err(|err| Error::new(format!("removing {}: {err}", stale.display())))?;
        }
    }
    let (name, sha256) = SIGNED_IMAGE;
    let file = deb_name(name);
    let deb = cache.join(&file);
    if !deb.exists() || process::sha256(ctx, &deb)? != sha256 {
        download(
            ctx,
            &format!("{name} {RELEASE}, Ubuntu's signed kernel"),
            SIGNED_POOL,
            &file,
            sha256,
            &deb,
        )?;
    }
    step(&format!("Unpacking {name} {RELEASE}, Ubuntu's signed kernel"));
    process::run(ctx, Command::new(&dpkg_deb).arg("-x").arg(&deb).arg(&partial))?;
    std::fs::rename(&partial, &dir)
        .map_err(|err| Error::new(format!("moving it to {}: {err}", dir.display())))?;
    std::fs::write(dir.join(".unpacked"), VERSION)
        .map_err(|err| Error::new(format!("writing {}: {err}", dir.join(".unpacked").display())))?;
    Ok(kernel)
}

/// Links `lib` to `usr/lib` in the unpacked packages at `root`, as a
/// merged-`/usr` system such as Ubuntu 26.04 does, when the modules
/// package put its modules in `usr/lib/modules` and nothing is in `lib`.
/// The host's `depmod -b` and [`Baseline::modules`] look for them in
/// `lib/modules`.
fn merge_usr(root: &Path) -> Result<()> {
    let lib = root.join("lib");
    if lib.exists() || !root.join("usr/lib/modules").is_dir() {
        return Ok(());
    }
    std::os::unix::fs::symlink("usr/lib", &lib)
        .map_err(|err| Error::new(format!("linking {} to usr/lib: {err}", lib.display())))
}

/// Downloads the package `file` of `pool`, which `what` names in the
/// messages, to `deb`, from the first of [`ARCHIVES`] that serves it whole
/// with the SHA-256 `sha256`.
pub(crate) fn download(
    ctx: &Ctx,
    what: &str,
    pool: &str,
    file: &str,
    sha256: &str,
    deb: &Path,
) -> Result<()> {
    let partial = deb.with_extension("partial");
    let mut failed = Vec::new();
    for archive in ARCHIVES {
        let url = format!("{archive}/{pool}/{file}");
        step(&format!("Fetching {what}, from {url}"));
        let mut cmd = Command::new("curl");
        cmd.args(process::CURL_DOWNLOAD).arg("-o").arg(&partial).arg(&url);
        if let Err(err) = process::run(ctx, &mut cmd) {
            failed.push(format!("{url}: {err}"));
            continue;
        }
        let sum = process::sha256(ctx, &partial)?;
        if sum == sha256 {
            return std::fs::rename(&partial, deb)
                .map_err(|err| Error::new(format!("moving it to {}: {err}", deb.display())));
        }
        failed.push(format!("{url} has SHA-256 {sum}, not the pinned {sha256}"));
    }
    let _ = std::fs::remove_file(&partial);
    Err(Error::new(format!("no copy of {what} would do: {}", failed.join("; "))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_packages_are_of_the_pinned_release() {
        let release = RELEASE.strip_suffix("-generic").unwrap();
        assert!(VERSION.starts_with(&format!("{release}.")));
        assert_eq!(
            deb_name("linux-modules"),
            "linux-modules-7.0.0-48-generic_7.0.0-48.48_amd64.deb"
        );
        // The signed kernel is of the same release, in a package of its own.
        assert_eq!(deb_name(SIGNED_IMAGE.0), "linux-image-7.0.0-48-generic_7.0.0-48.48_amd64.deb");
        for (_, sha256) in PACKAGES.iter().chain([&SIGNED_IMAGE]) {
            assert_eq!(sha256.len(), 64);
            assert!(sha256.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()));
        }
    }

    #[test]
    fn modules_under_usr_are_found_in_lib() {
        let root = std::env::temp_dir().join(format!("ob-merge-usr-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("usr/lib/modules/7.0.0-48-generic")).unwrap();
        merge_usr(&root).unwrap();
        assert!(root.join("lib/modules/7.0.0-48-generic").is_dir());
        // A second call, or packages that already have `lib`, change nothing.
        merge_usr(&root).unwrap();
        std::fs::remove_dir_all(&root).unwrap();
    }
}
