// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! *reboot --into* under a BIOS (design 1.2 step 1a, 7): GRUB starts the
//! system, not the boot manager, so the command refuses, with an exit
//! status of 1, and the machine does not restart.

use super::super::*;
use super::update_stage::{power_off, run, started};

/// The test.
pub const CASE: Case = Case {
    name: "reboot-into-bios",
    about: "under a BIOS reboot --into refuses, as GRUB and not the boot manager starts the system, and the machine does not restart (design 1.2 step 1a)",
    firmware: Firmware::Bios,
    media: Media::Disk,
    cmdline: "console-sign-in=off",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Installed,
    cpu_model: None,
    qemu: &[],
    script: reboot_into_bios,
    disks: &[],
    second: None,
};

/// The `reboot-into-bios` test.
fn reboot_into_bios(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    started(vm, 'a')?;
    run(
        vm,
        "reboot --into rescue; echo \"refused: $((40 + $?))\"",
        &["refused: 41"],
    )?;
    if vm.said("spark: asked to restart the machine") {
        return Err("reboot --into asked to restart a machine GRUB started".into());
    }
    power_off(vm)
}
