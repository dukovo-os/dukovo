// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The move from GRUB, as *boot-manager-move*, with the boot manager's file
//! made unloadable before the *BootNext* start (design 1.2 step 1a, 7).
//! After the health check has tried the move, the shell overwrites
//! *EFI/Dukovo/boot.efi* on the EFI system partition, which the firmware's
//! entry names, with text that is no program. The firmware cannot load the
//! entry, and starts the next of its order: GRUB. The health check of that
//! start finds the boot manager did not start the system, gives the move
//! up, says so in the log, and *boot-setup status* says it is given up. The
//! start after is GRUB's too, and the move stays given up for this release.

use super::super::*;
use super::boot_manager_move::{ESP, loader, started_by_grub};
use super::update_stage::{UPDATE_DISKS, power_off, restart, run, started};

/// The test.
pub const CASE: Case = Case {
    name: "boot-manager-move-refused",
    about: "the move from GRUB with the boot manager's file made unloadable before the BootNext start: the firmware starts GRUB instead, boot-setup status says the move is given up, and the start after it is GRUB's too (design 1.2 step 1a)",
    firmware: Firmware::Uefi,
    media: Media::Disk,
    cmdline: "console-sign-in=off",
    cpus: 2,
    memory: "1G",
    reboot: true,
    image: TestImage::Installed,
    cpu_model: None,
    qemu: &[],
    script: boot_manager_move_refused,
    disks: UPDATE_DISKS,
    second: None,
};

/// The `boot-manager-move-refused` test.
fn boot_manager_move_refused(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    started_by_grub(vm)?;
    vm.expect_anywhere("the next start goes through the boot manager once")?;
    run(vm, "boot-setup status", &["tried once through BootNext"])?;

    // The file the firmware's entry names, no longer a program.
    run(
        vm,
        &format!(
            "mkdir -p /tmp/esp && mount -t fat {ESP} /tmp/esp && echo nothing > \
             /tmp/esp/EFI/Dukovo/boot.efi && umount /tmp/esp && sync && echo \"broken: $((6 * 7))\""
        ),
        &["broken: 42"],
    )?;

    // The firmware falls through to GRUB, whose start gives the move up.
    restart(vm)?;
    started(vm, 'b')?;
    loader(vm, false)?;
    vm.expect_anywhere("the move from GRUB is given up")?;
    run(vm, "boot-setup status", &["Started by: GRUB", "Move from GRUB: given up"])?;

    // And GRUB keeps starting it.
    restart(vm)?;
    started(vm, 'b')?;
    loader(vm, false)?;
    power_off(vm)
}
