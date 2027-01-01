// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An encrypted mirror (ADRs 0315 and 0978): the stick installs Dukovo
//! onto two blank disks as an answers file says, each disk's root a volume
//! of its own with the same passphrase. Then the first disk dies, as in
//! *install-mirror*: the second starts by itself, asks once for the
//! passphrase on the serial console and goes on from its copy.
//! *encrypted-mirror-second* takes out the second disk instead. On the
//! host, *cryptsetup* opens each root with the passphrase.

use super::super::*;
use super::encrypted_root::*;
use super::install_mirror::{ONE_MISSING, first_disk_dies};
use super::install_uefi::wait_for_screen;

pub const CASE: Case = Case {
    name: "encrypted-mirror",
    about: "The stick installs Dukovo encrypted onto a mirror of two disks; with the first taken out, the second asks for the passphrase on the serial console and starts from its copy; the host's cryptsetup opens each disk (ADRs 0315 and 0978)",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    // The live menu entry has its own flags before these.
    cmdline: "",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Live,
    cpu_model: None,
    qemu: &[],
    script: install,
    disks: DISKS,
    second: Some(SecondBoot { cmdline: "", before: first_disk_dies, script: one_disk }),
};

/// The two blank disks, `vda` and `vdb`.
pub const DISKS: &[Disk] = &[
    Disk { check: still_encrypted, ..target("") },
    Disk { check: still_encrypted, ..target("") },
];

/// The first boot, from the stick: the install onto both disks.
pub fn install(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    install_with(
        vm,
        "encrypted-mirror.json",
        "vda and vdb",
        &["vda4 is encrypted", "vdb4 is encrypted"],
    )
}

/// The second boot, from one disk of the two.
pub fn one_disk(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    open_at_start(vm)?;
    runs_on_one_disk(vm)
}

/// That the opened system runs from the one disk, and says so, until alice
/// turns it off.
pub fn runs_on_one_disk(vm: &mut Vm) -> Result<(), String> {
    vm.expect_anywhere(ONE_MISSING)?;
    // The alert stays on the screen's last line until a key is pressed.
    wait_for_screen(vm, "dukovo-root is missing 1 of its 2 disks", 120)?;
    vm.press(&["shift"])?;
    sign_in(vm)?;
    as_root(vm, "encrypt status system", &["): encrypted"], 60)?;
    power_off(vm)
}

/// That each disk that is there is a volume cryptsetup opens; the blank
/// one in a dead disk's place is nothing.
fn still_encrypted(disk: &DiskImage, log: &str) -> Result<(), String> {
    if log.contains(ONE_MISSING) && root_partition(disk).is_err() {
        return Ok(());
    }
    if !is_luks(disk)? {
        return Err(format!("the root of {} is not encrypted", disk.path.display()));
    }
    cryptsetup(disk, &["open", "--type", "luks2", "--test-passphrase"])
}
