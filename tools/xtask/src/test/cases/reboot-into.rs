// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! *reboot --into*, under UEFI through the boot manager (design 1.2 step
//! 1a, 3.7.4 and 7). An installed system is updated, so that slot B runs
//! and slot A is the previous version. *reboot --into rescue* starts Rescue
//! once; the start after it is the usual one, slot B. *reboot --into
//! previous* starts slot A once, and the start after is slot B again: the
//! choice was written once and read back empty, or the usual start would
//! be slot A's again. *reboot --into windows* needs the disk of
//! *install-beside* and a stand-in for Windows Boot Manager, and a BIOS
//! refuses the command (*reboot-into-bios*): neither is covered here.

use super::super::*;
use super::update_stage::{UPDATE_DISKS, power_off, restart, run, stage, started, type_command};

/// The test.
pub const CASE: Case = Case {
    name: "reboot-into",
    about: "reboot --into rescue starts Rescue once and --into previous starts slot A once, each followed by the usual start, slot B, on an installed system through the boot manager (design 1.2 step 1a)",
    firmware: Firmware::Uefi,
    media: Media::Disk,
    cmdline: "console-sign-in=off",
    cpus: 2,
    memory: "1G",
    reboot: true,
    image: TestImage::Installed,
    cpu_model: None,
    qemu: &[],
    script: reboot_into,
    disks: UPDATE_DISKS,
    second: None,
};

/// Asks for the restart `into` and waits for the machine to restart.
fn reboot_into_choice(vm: &mut Vm, into: &str) -> Result<(), String> {
    type_command(vm, &format!("reboot --into {into}"))?;
    vm.expect("spark: asked to restart the machine")
}

/// The `reboot-into` test.
fn reboot_into(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    let version = test_update_version("good");
    started(vm, 'a')?;
    stage(vm, "good")?;
    restart(vm)?;
    started(vm, 'b')?;
    vm.expect(&format!("sysupdate: slot B (Dukovo {version}) proved itself"))?;
    run(vm, "boot-setup status", &["Started by: Dukovo's boot manager"])?;

    // Rescue, once.
    reboot_into_choice(vm, "rescue")?;
    vm.expect("spark: this is Rescue (ADR 0460): dukovo-rescue(8) runs on the consoles")?;
    vm.monitor("system_reset")?;
    // The start after is the usual one: slot B, perhaps through the
    // start-trouble screen if the stay in Rescue counts as a start not
    // seen through, which Enter answers.
    if vm.expect_first(&["did not finish starting", "spark: started slot b, @system.b"])? == 0 {
        vm.press(&["ret"])?;
        vm.expect("spark: started slot b, @system.b")?;
    }
    vm.expect("; tty1 is shown")?;

    // The previous version, once.
    reboot_into_choice(vm, "previous")?;
    started(vm, 'a')?;
    restart(vm)?;
    started(vm, 'b')?;
    power_off(vm)
}
