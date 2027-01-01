// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The catalog's compilers build programs on Dukovo (ADR 1442): LLVM's
//! Clang and LLD for C and C++, and Rust with Cargo, with the CMake,
//! Ninja, Meson and GNU Make that run them. Dukovo's root is on a disk with
//! room after it, and a second disk holds their `.dkv` files, which
//! only `ob ports --compilers` builds, and a script of checks, the lab's
//! too (lab/tests/services/compilers.sh). Alice grows the root over the room,
//! then installs each for herself; each one's first run asks, with a
//! warning, whether it may run with her access, is allowed always, and says
//! its version. The script then builds and runs small programs of every
//! kind Dukovo is made of, and counts the checks that held: programs in C
//! and C++ that hold their libraries and that load them, threads,
//! exceptions and link-time optimization; objects taken apart and put
//! together; programs for no system at all, for three processors, and for
//! UEFI; programs and libraries in Rust, by rustc and by Cargo, with a
//! build script, a procedural macro, tests, documentation and Clippy; and
//! Rust's core built for a kernel's own target. The power button ends it.
//!
//! The compilers take hours to build, so only a run that names this test
//! takes it, as `.github/workflows/compilers.yml` does.

use super::super::*;
use super::go_commands::shows_within;
use super::go_toolchain::succeeds;

/// The disk of bundles' label.
const LABEL: &str = "COMPILERS";

/// Where Spark mounts it: the second virtio disk's name.
const VOLUME: &str = "/volumes/vdb";

/// The checks, which the lab's test of the compilers runs too.
const CHECKS: &str = include_str!("../../../../../lab/tests/services/compilers.sh");

/// The start of the names of the compilers' bundle files: they are on this
/// test's disk alone ([`COMPILERS_FILES`]).
pub(in crate::test) const BUNDLE_PREFIXES: [&str; 2] = ["org.llvm.llvm-", "org.rust-lang.rust-"];

/// The bundle files, those the compilers are run by first, and what each
/// command's first run prints of its version.
const BUNDLES: &[(&str, &str, &str)] = &[
    ("org.gnu.make-4.4.1.dkv", "make --version", "GNU Make 4.4.1"),
    ("io.github.pkgconf.pkgconf-3.0.11.dkv", "pkg-config --version", "3.0.11"),
    (super::python::FILE, "python3 --version", "Python 3.15.3"),
    ("org.ninja-build.ninja-1.13.2.dkv", "ninja --version", "1.13.2"),
    ("org.cmake.cmake-4.5.2.dkv", "cmake --version", "cmake version 4.5.2"),
    ("com.mesonbuild.meson-1.13.1.dkv", "meson --version", "1.13.1"),
    ("org.llvm.llvm-23.1.3.dkv", "cc --version", "clang version 23.1.3"),
    ("org.rust-lang.rust-1.101.0-nightly.20261015.dkv", "rustc --version", "rustc 1.101.0-nightly"),
];

/// Each part of the checks, and how many it makes.
const PARTS: &[(&str, u32)] = &[("c", 24), ("cxx", 11), ("bare", 9), ("rustc", 12), ("cargo", 14), ("names", 48)];

/// How long a step may take under emulation: a bundle of some hundreds of
/// MiB unpacked, or a part's compilers run in turn.
const SECONDS: u64 = 900;

/// Dukovo's root on a copy of the test image with room after it, for the
/// bundles, about 1.5 GiB unpacked, and what they build; and the bundles.
const DISKS: &[Disk] = &[
    Disk {
        label: image::ROOT_LABEL,
        kib: 3584 * 1024,
        ..btrfs_disk(Bus::Virtio, 512, ROOT_ROOM, root_checked)
    },
    Disk { fat: COMPILERS_FILES, ..bundle_files_disk(768 * 1024, LABEL) },
];

/// The test.
pub const CASE: Case = Case {
    name: "compilers",
    about: "the catalog's compilers build programs on Dukovo (ADR 1442): LLVM's Clang and LLD and Rust with Cargo, installed for one person from their .dkv files with CMake, Ninja, Meson, GNU Make, pkgconf and Python on a root grown to 4 GiB, each asking at its first run whether it may run with her access; programs in C and C++ that hold their libraries or load them run, with threads, exceptions and link-time optimization; LLVM's tools take objects apart; CMake, Meson and make find the compilers; kernels for three processors and a UEFI program link; rustc makes programs and libraries that C loads; Cargo builds, runs, tests, documents and checks a workspace with a build script and a procedural macro, and builds Rust's core for a kernel's own target. Only a run that names it takes it, as the compilers take hours to build",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    // As a normal boot: Spark starts the services, bundled among them.
    cmdline: "lockdep",
    cpus: 2,
    memory: "3G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: &[],
    script: compilers,
    disks: DISKS,
    second: None,
};

/// Makes the disk of bundles: the `.dkv` files of [`BUNDLES`], and the
/// script of checks, `compilers.sh`.
pub fn make_disk(ctx: &Ctx, disk: &Disk, path: &Path) -> Result<(), String> {
    make_bundle_disk(ctx, disk, path, |name| BUNDLES.iter().any(|&(file, ..)| name == file))?;
    add_disk_files(path, &[("compilers.sh", CHECKS)])
}

fn compilers(vm: &mut Vm, case: &Case) -> Result<(), String> {
    owner_signs_in(vm, case)?;
    vm.expect_anywhere("bundled: 0 bundles installed; answering at /system/live/bundled/socket")?;
    vm.expect_anywhere(&format!("spark: mounted the FAT filesystem of vdb at {VOLUME}"))?;
    // The root grows over the disk's room, in use: its partition, then its
    // Btrfs, named by a folder on it.
    unlock(vm)?;
    answer_prompt(vm, "$", "clear; elevate rdisk --grow /devices/vda")?;
    vm.expect_screen(&["/devices/vda3 grows from 512 MiB to 4 GiB."])?;
    answer_prompt(vm, "$", "clear; elevate device resize max /system/settings")?;
    vm.expect_screen(&["Resized device id 1 of '/system/settings' to "])?;

    // For herself, in ~/applications; each runs with her access, so its
    // first run asks, with a warning, and is allowed always. The tools
    // then run each other without a question.
    for (n, &(file, version, says)) in BUNDLES.iter().enumerate() {
        let name = format!("install{n}");
        succeeds(vm, &name, &format!("bundle install --yes {VOLUME}/{file}"), SECONDS)?;
        run_answering_until(vm, &format!("clear; {version}"), says, SECONDS)?;
    }

    for &(part, checks) in PARTS {
        answer_prompt(vm, "$", &format!("clear; sh {VOLUME}/compilers.sh {part}"))?;
        shows_within(vm, &[&format!("{part} {checks} of {checks}")], SECONDS)?;
    }

    vm.press_power_button()?;
    vm.expect("spark: every service has stopped")?;
    vm.expect("Power: `spark` asked to power off the machine; syncing the filesystems")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The lab runs the same checks, and expects as many of each part.
    #[test]
    fn the_lab_expects_as_many_checks() {
        let lab = include_str!("../../../../../lab/tests/services/compilers.toml");
        for (part, checks) in PARTS {
            let step = format!("compilers.sh {part}\"\nexpect = \"{part} {checks} of {checks}\"");
            assert!(lab.contains(&step), "compilers.toml has no step with {step}");
        }
    }
}
