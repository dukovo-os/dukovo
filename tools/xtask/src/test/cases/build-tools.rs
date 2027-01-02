// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The catalog's build tools do a build's work on Dukovo and find each
//! other (ADR 1440): CMake, Ninja, Meson, GNU Bash, Perl, GNU Autoconf,
//! Automake and Libtool, mtools, xorriso and mdBook, with the Python, GNU
//! Make, GNU m4 and pkgconf they use. Dukovo's root is on a disk with room
//! after it, and a second disk holds the `.dkv` files `ob ports` packed for
//! them and a script of checks, which is the lab's too
//! (lab/tests/services/build-tools.sh). Alice grows the root over the room,
//! then installs each for herself, in her own applications folder; each
//! is first run three times at once, as a build runs its tools: one run
//! asks, with a warning, whether it may run with her access, is allowed
//! always, and all three say their version (ADR 1451). The script then gives
//! each work of the kind a build gives it, and counts the checks that
//! held: Ninja makes what is out of date and nothing more, and runs 40
//! commands at once (ADR 1453); CMake and Meson set up, build, test and
//! install projects that call the system Radix, and CMake packs, downloads
//! and reads JSON with the libraries it is built with; bash runs a script
//! of its own kind; perl loads modules with compiled code and runs a
//! process; autoreconf writes a project's configure script with the macros
//! of the other bundles, which then calls the system x86_64-pc-radix and
//! installs the project; mtools and xorriso make, fill, list and read
//! images of disks; and mdBook makes a book with its search. Last, every
//! other command of theirs, and each other name they answer to, runs once.
//! The power button ends it.

use super::super::*;
use super::go_commands::shows_within;
use super::go_toolchain::succeeds;

/// The disk of bundles' label.
const LABEL: &str = "BUILDTOOLS";

/// Where Spark mounts it: the second virtio disk's name.
const VOLUME: &str = "/volumes/vdb";

/// The checks, which the lab's test of these tools runs too.
const CHECKS: &str = include_str!("../../../../../lab/tests/services/build-tools.sh");

/// The start of the names of the eleven tools' bundle files: they are on
/// this test's disk alone ([`BUILD_TOOLS_FILES`]), so that the disks of the
/// others stay small.
pub(in crate::test) const BUNDLE_PREFIXES: [&str; 11] = [
    "com.mesonbuild.meson-",
    "io.github.rust-lang.mdbook-",
    "org.cmake.cmake-",
    "org.gnu.autoconf-",
    "org.gnu.automake-",
    "org.gnu.bash-",
    "org.gnu.libtool-",
    "org.gnu.mtools-",
    "org.gnu.xorriso-",
    "org.ninja-build.ninja-",
    "org.perl.perl-",
];

/// The bundle files, those the tools use first, and what each command's
/// first run prints of its version.
const BUNDLES: &[(&str, &str, &str)] = &[
    ("org.gnu.m4-1.4.21.dkv", "m4 --version", "m4 (GNU M4) 1.4.21"),
    ("org.gnu.make-4.4.1.dkv", "make --version", "GNU Make 4.4.1"),
    ("io.github.pkgconf.pkgconf-3.0.11.dkv", "pkg-config --version", "3.0.11"),
    (super::python::FILE, "python3 --version", "Python 3.15.3"),
    ("org.perl.perl-5.44.0.dkv", "perl --version", "This is perl 5, version 44"),
    ("org.ninja-build.ninja-1.13.2.dkv", "ninja --version", "1.13.2"),
    ("org.cmake.cmake-4.5.2.dkv", "cmake --version", "cmake version 4.5.2"),
    ("com.mesonbuild.meson-1.13.1.dkv", "meson --version", "1.13.1"),
    ("org.gnu.bash-5.3.20.dkv", "gnubash --version", "GNU bash, version 5.3.20"),
    ("org.gnu.autoconf-2.73.dkv", "autoconf --version", "autoconf (GNU Autoconf) 2.73"),
    ("org.gnu.automake-1.20.dkv", "automake --version", "automake (GNU automake) 1.20"),
    ("org.gnu.libtool-2.6.2.dkv", "libtoolize --version", "libtoolize (GNU libtool) 2.6.2"),
    ("org.gnu.mtools-4.0.51.dkv", "mcopy --version", "mcopy (GNU mtools) 4.0.51"),
    ("org.gnu.xorriso-1.5.8.2.dkv", "xorriso --version", "GNU xorriso 1.5.8"),
    ("io.github.rust-lang.mdbook-0.5.4.dkv", "mdbook --version", "mdbook v0.5.4"),
];

/// Each part of the checks, and how many it makes.
const PARTS: &[(&str, u32)] = &[
    ("ninja", 6),
    ("cmake", 10),
    ("meson", 4),
    ("bash", 3),
    ("perl", 5),
    ("autotools", 10),
    ("mtools", 8),
    ("xorriso", 4),
    ("mdbook", 3),
    ("commands", 47),
];

/// How long a step may take under emulation: a bundle of up to 90 MiB
/// unpacked, or a configure script's hundreds of commands.
const SECONDS: u64 = 300;

/// Dukovo's root on a copy of the test image with room after it, which the
/// bundles, about 400 MiB unpacked, take less than half of; and the
/// bundles.
const DISKS: &[Disk] = &[
    Disk {
        label: image::ROOT_LABEL,
        kib: 1024 * 1024,
        ..btrfs_disk(Bus::Virtio, 512, ROOT_ROOM, root_checked)
    },
    Disk { fat: BUILD_TOOLS_FILES, ..bundle_files_disk(192 * 1024, LABEL) },
];

/// The test.
pub const CASE: Case = Case {
    name: "build-tools",
    about: "the catalog's build tools do a build's work and find each other (ADRs 1440 and 1441): CMake, Ninja, Meson, GNU Bash, Perl, GNU Autoconf, Automake and Libtool, mtools, xorriso and mdBook, with Python, GNU Make, GNU m4 and pkgconf, installed for one person from their .dkv files on a root grown to 1.5 GiB, each asking once, of three first runs at the same time, whether it may run with her access; Ninja makes what is out of date and nothing more, and runs 40 of a bundle's commands at once; CMake and Meson set up, build, test and install projects that call the system Radix; bash runs a script of its own kind; perl loads modules with compiled code; autoreconf writes a project's configure script with Automake's, Libtool's and pkgconf's macros from their own bundles, and the script calls the system x86_64-pc-radix and installs the project; mtools makes, fills and reads a FAT image, and xorriso one of a CD; mdBook makes a book with its search",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    // As a normal boot: Spark starts the services, bundled among them.
    cmdline: "lockdep",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: &[],
    script: build_tools,
    disks: DISKS,
    second: None,
};

/// Makes the disk of bundles: the `.dkv` files of [`BUNDLES`], and the
/// script of checks, `build-tools.sh`.
pub fn make_disk(ctx: &Ctx, disk: &Disk, path: &Path) -> Result<(), String> {
    make_bundle_disk(ctx, disk, path, |name| BUNDLES.iter().any(|&(file, ..)| name == file))?;
    add_disk_files(path, &[("build-tools.sh", CHECKS)])
}

fn build_tools(vm: &mut Vm, case: &Case) -> Result<(), String> {
    owner_signs_in(vm, case)?;
    vm.expect_anywhere("bundled: 0 bundles installed; answering at /system/live/bundled/socket")?;
    vm.expect_anywhere(&format!("spark: mounted the FAT filesystem of vdb at {VOLUME}"))?;
    // The root grows over the disk's room, in use: its partition, then its
    // Btrfs, named by a folder on it.
    unlock(vm)?;
    answer_prompt(vm, "$", "clear; elevate rdisk --grow /devices/vda")?;
    vm.expect_screen(&["/devices/vda3 grows from 512 MiB to 1.5 GiB."])?;
    answer_prompt(vm, "$", "clear; elevate device resize max /system/settings")?;
    vm.expect_screen(&["Resized device id 1 of '/system/settings' to "])?;

    // For herself, in ~/applications; each runs with her access, so its
    // first run asks, with a warning, and is allowed always. Of three that
    // run at once one asks, and a second question would stay unanswered.
    // The tools then run each other without a question.
    for (n, &(file, version, says)) in BUNDLES.iter().enumerate() {
        let name = format!("install{n}");
        succeeds(vm, &name, &format!("bundle install --yes {VOLUME}/{file}"), SECONDS)?;
        let three = format!("for n in 1 2 3; do {version} > said$n 2>&1 & done; wait; cat said?");
        run_answering_until(vm, &format!("clear; {three}"), says, SECONDS)?;
    }

    for &(part, checks) in PARTS {
        answer_prompt(vm, "$", &format!("clear; sh {VOLUME}/build-tools.sh {part}"))?;
        shows_within(vm, &[&format!("{part} {checks} of {checks}")], SECONDS)?;
    }

    vm.press_power_button()?;
    vm.expect("spark: every service has stopped")?;
    vm.expect("Power: `spark` asked to power off the machine; syncing the filesystems")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}
