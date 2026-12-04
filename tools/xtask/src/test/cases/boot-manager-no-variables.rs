// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The move from GRUB on a machine whose firmware cannot write its
//! variables, under UEFI (design 1.2 step 1a, 7): OVMF's variable store is
//! read-only (QEMU's *readonly=on* on the pflash drive, which the marker
//! READ_ONLY_VARIABLES asks for). The health check cannot make a firmware
//! entry or set *BootNext*, says so, and has the boot manager take the
//! fallback path from GRUB directly: *EFI/BOOT/BOOTX64.EFI* is replaced
//! with the boot manager. The next start has *loader=dukovo*.

use super::super::*;
use super::boot_manager_move::{loader, started_by_grub};
use super::update_stage::{UPDATE_DISKS, power_off, restart, run, started};

/// The test.
pub const CASE: Case = Case {
    name: "boot-manager-no-variables",
    about: "the move from GRUB under OVMF with a read-only variable store: the health check cannot write the firmware's variables, replaces BOOTX64.EFI with the boot manager directly, and the next start has loader=dukovo (design 1.2 step 1a)",
    firmware: Firmware::Uefi,
    media: Media::Disk,
    cmdline: "console-sign-in=off",
    cpus: 2,
    memory: "1G",
    reboot: true,
    image: TestImage::Installed,
    cpu_model: None,
    qemu: &[READ_ONLY_VARIABLES],
    script: boot_manager_no_variables,
    disks: UPDATE_DISKS,
    second: None,
};

/// The `boot-manager-no-variables` test.
fn boot_manager_no_variables(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    started_by_grub(vm)?;
    loader(vm, false)?;
    vm.expect_anywhere("the firmware's variables cannot be written")?;
    vm.expect_anywhere("the boot manager takes the fallback path from GRUB now")?;
    run(vm, "boot-setup status", &["Started by: GRUB", "Move from GRUB: done"])?;

    restart(vm)?;
    started(vm, 'b')?;
    loader(vm, true)?;
    power_off(vm)
}
