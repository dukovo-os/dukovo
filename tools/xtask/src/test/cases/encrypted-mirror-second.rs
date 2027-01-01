// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The encrypted mirror of *encrypted-mirror* with the second disk taken
//! out instead of the first: the first asks for the passphrase on the
//! serial console and starts from its copy.

use super::super::*;
use super::encrypted_mirror::{DISKS, install, one_disk};

pub const CASE: Case = Case {
    name: "encrypted-mirror-second",
    about: "The encrypted mirror of encrypted-mirror with its second disk taken out: the first asks for the passphrase on the serial console and starts from its copy (ADRs 0315 and 0978)",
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
    second: Some(SecondBoot { cmdline: "", before: second_disk_dies, script: one_disk }),
};

/// Between the boots: the second disk dies, and a blank one is in its place.
fn second_disk_dies(_case: &Case, disks: &[DiskImage]) -> Result<(), String> {
    let [_, second] = disks else { return Err("the case has two disks".into()) };
    std::fs::File::create(&second.path)
        .and_then(|blank| blank.set_len(second.bytes))
        .map_err(|err| format!("blanking {}: {err}", second.path.display()))
}
