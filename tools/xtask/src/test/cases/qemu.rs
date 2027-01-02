// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The catalog's QEMU runs computers on Dukovo, and Dukovo in one of them
//! (ADR 1444). Dukovo's root is on a disk with room after it, and a second
//! disk holds QEMU's `.dkv` file, a script of checks, which is the lab's
//! too (lab/tests/services/qemu.sh), and a copy of the test image that the
//! machine itself started from. Alice grows the root over the room and
//! installs QEMU for herself: installing it allows it to make machine code
//! (`memory.jit`, ADR 1443), and its first run asks, with a warning, whether
//! it may run with her access. The script then makes and converts images of
//! disks, starts small guests by BIOS from each kind of disk controller
//! and over the network, sees a guest's screen through QEMU's monitor and
//! over VNC, and lets UEFI start and keep its settings. Last,
//! Dukovo starts in QEMU on Dukovo, by UEFI from a USB stick, until its
//! console is there, and its power button ends it. The power button of the
//! machine ends the test.

use super::super::*;
use super::go_commands::shows_within;
use super::go_toolchain::succeeds;

/// The disk's label.
const LABEL: &str = "QEMU";

/// Where Spark mounts it: the second virtio disk's name.
const VOLUME: &str = "/volumes/vdb";

/// The checks, which the lab's test of QEMU runs too.
const CHECKS: &str = include_str!("../../../../../lab/tests/services/qemu.sh");

/// QEMU's bundle file, and the start of its name: it is on this test's disk
/// alone ([`QEMU_FILES`]).
const BUNDLE: &str = "org.qemu.qemu-11.2.0.dkv";
pub(in crate::test) const BUNDLE_PREFIX: &str = "org.qemu.qemu-";

/// The image that the last part starts, on the disk.
const GUEST: &str = "dukovo.img";

/// The guest's kernel command line: none of the test's.
const GUEST_CMDLINE: &str = "console-sign-in=off";

/// Each part of the checks, how many it makes, and how long it may take,
/// in seconds: no part has KVM, and the last is a whole boot.
const PARTS: &[(&str, u32, u64)] =
    &[("images", 8, 120), ("bios", 7, 300), ("screen", 4, 300), ("uefi", 2, 600), ("dukovo", 4, 1800)];

/// Dukovo's root on a copy of the test image with room after it, for the
/// bundle and the images it writes; and the bundle with the guest's image.
const DISKS: &[Disk] = &[
    Disk {
        label: image::ROOT_LABEL,
        kib: 1024 * 1024,
        ..btrfs_disk(Bus::Virtio, 512, ROOT_ROOM, root_checked)
    },
    Disk { fat: QEMU_FILES, ..bundle_files_disk(768 * 1024, LABEL) },
];

/// The test.
pub const CASE: Case = Case {
    name: "qemu",
    about: "the catalog's QEMU runs computers on Dukovo (ADRs 1443 and 1444): installed for one person from its .dkv file on a root grown to 1.5 GiB, which allows it to make machine code, and asking at its first run whether it may run with her access; qemu-img makes, converts and compares images of each kind; guests start by BIOS from virtio, AHCI, NVMe and USB disks and over QEMU's own network; a guest's screen is seen through the monitor and over VNC; UEFI starts and keeps its settings; and Dukovo itself starts in QEMU on Dukovo, by UEFI from a USB stick, until its console is there, and its power button ends it",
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
    script: qemu,
    disks: DISKS,
    second: None,
};

/// Makes the disk: QEMU's `.dkv` file, the script of checks, `qemu.sh`, and
/// the test image `base` as a guest's.
pub fn make_disk(ctx: &Ctx, disk: &Disk, path: &Path, base: &[u8]) -> Result<(), String> {
    make_bundle_disk(ctx, disk, path, |name| name == BUNDLE)?;
    let guest = with_cmdline(base, GUEST_CMDLINE)?;
    add_disk_files(path, &[("qemu.sh", CHECKS.as_bytes()), (GUEST, &guest)])
}

fn qemu(vm: &mut Vm, case: &Case) -> Result<(), String> {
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

    succeeds(vm, "install", &format!("bundle install --yes {VOLUME}/{BUNDLE}"), 300)?;
    run_answering_until(
        vm,
        "clear; qemu-system-x86_64 --version",
        "QEMU emulator version 11.2.0",
        300,
    )?;

    for &(part, checks, seconds) in PARTS {
        let guest = if part == "dukovo" { format!(" {VOLUME}/{GUEST}") } else { String::new() };
        answer_prompt(vm, "$", &format!("clear; sh {VOLUME}/qemu.sh {part}{guest}"))?;
        shows_within(vm, &[&format!("{part} {checks} of {checks}")], seconds)?;
    }

    vm.press_power_button()?;
    vm.expect("spark: every service has stopped")?;
    vm.expect("Power: `spark` asked to power off the machine; syncing the filesystems")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The lab runs the same checks, and expects as many of each part, but
    /// for the last: it has no image to give.
    #[test]
    fn the_lab_expects_as_many_checks() {
        let lab = include_str!("../../../../../lab/tests/services/qemu.toml");
        for (part, checks, _) in PARTS.iter().filter(|(part, ..)| *part != "dukovo") {
            let step = format!("qemu.sh {part}\"\nexpect = \"{part} {checks} of {checks}\"");
            assert!(lab.contains(&step), "qemu.toml has no step with {step}");
        }
    }
}
