// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A staged update the boot manager cannot start, under UEFI (design 1.2
//! step 1a, 7). An update is staged into slot B, and while slot A runs, one
//! file of slot B's folder on the EFI system partition is damaged: a byte
//! is added to its *archive*, so that it no longer has the SHA-256 that
//! slot B's startup image names for it, the check the boot manager makes of
//! every file it loads. (The design damages the hash in the image's
//! *.modules* instead; either way the file and the hash differ, and the
//! test needs only the shell's *echo* to do it.) At the restart the try
//! counts, the "could not start" screen names the archive and says it is
//! damaged, on the serial port too, and slot A starts, the previous
//! version, by itself.

use super::super::*;
use super::update_stage::{UPDATE_DISKS, power_off, restart, run, stage, started};

/// The test.
pub const CASE: Case = Case {
    name: "boot-manager-fallback",
    about: "an update staged into slot B whose archive on the EFI system partition is damaged: the boot manager counts the try, its could-not-start screen names the archive and says it is damaged on the serial port, and slot A starts by itself (design 1.2 step 1a)",
    firmware: Firmware::Uefi,
    media: Media::Disk,
    cmdline: "console-sign-in=off",
    cpus: 2,
    memory: "1G",
    reboot: true,
    image: TestImage::Installed,
    cpu_model: None,
    qemu: &[],
    script: boot_manager_fallback,
    disks: UPDATE_DISKS,
    second: None,
};

/// The installed disk's EFI system partition, its second.
const ESP: &str = "sda2";

/// Stages the update, damages slot B's archive, and sees slot A start.
fn boot_manager_fallback(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    started(vm, 'a')?;
    stage(vm, "good")?;
    run(
        vm,
        &format!(
            "mkdir -p /tmp/esp && mount -t fat {ESP} /tmp/esp && echo X >> \
             /tmp/esp/EFI/Dukovo/b/archive && umount /tmp/esp && sync && echo \"damaged: $((6 * 7))\""
        ),
        &["damaged: 42"],
    )?;
    restart(vm)?;

    // The screen's words, on the serial port: the entry that could not
    // start, the file and what is wrong with it.
    vm.expect("could not start")?;
    vm.expect("archive")?;
    vm.expect("damaged")?;
    // Slot A, by itself, once the screen's countdown is over.
    started(vm, 'a')?;
    power_off(vm)
}
