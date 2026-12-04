// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The move from GRUB to Dukovo's boot manager, under UEFI (design 1.2
//! step 1a, 3.7.3 and 7). An installed system is updated once, so that both
//! slots hold a startup image, and is then given GRUB again as its UEFI
//! loader with *rgrub-setup --efi*, which is how a machine that GRUB
//! started looks to the release that runs. (The design starts from the
//! upgrade fixture of a 1.1 release and updates it twice; the fixtures
//! are made from old releases' trees, which `ob` cannot make here, and the
//! move only asks that GRUB started the release and that every slot hold a
//! startup image.) At the restart GRUB starts the system, and once the
//! start is seen through the health check makes the move: the next start
//! goes through the boot manager once, by the firmware's *BootNext*.
//! *boot-setup status* says so; the start after has *loader=dukovo* on its
//! command line, the health check puts the boot manager first in the
//! firmware's order, and the start after that has it too.
//! *boot-manager-move-refused* is this case with a boot manager that
//! cannot start. A firmware that refuses every variable write has no boot
//! test: OVMF keeps the writes to a read-only store in memory instead, so
//! the move's last step is tested on the host (`keep_boot`).

use super::super::*;
use super::update_stage::{UPDATE_DISKS, power_off, restart, run, stage, started};

/// The test.
pub const CASE: Case = Case {
    name: "boot-manager-move",
    about: "the move from GRUB: a system GRUB starts, with both slots holding a startup image, is tried through the boot manager once by BootNext, which boot-setup status says; the next start has loader=dukovo and puts the boot manager first in the firmware's order, and the start after it goes through the boot manager too (design 1.2 step 1a)",
    firmware: Firmware::Uefi,
    media: Media::Disk,
    cmdline: "console-sign-in=off",
    cpus: 2,
    memory: "1G",
    reboot: true,
    image: TestImage::Installed,
    cpu_model: None,
    qemu: &[],
    script: boot_manager_move,
    disks: UPDATE_DISKS,
    second: None,
};

/// The installed disk's EFI system partition, its second.
pub const ESP: &str = "sda2";

/// What the health check's move says when it makes the first step.
const TRIED: &str = "the next start goes through the boot manager once";

/// Updates the system once, so that both slots hold a startup image, and
/// puts GRUB back as its loader: the machine is one that GRUB starts. Ends
/// at the prompt of slot B's start, which is GRUB's.
pub fn started_by_grub(vm: &mut Vm) -> Result<(), String> {
    let version = test_update_version("good");
    started(vm, 'a')?;
    stage(vm, "good")?;
    restart(vm)?;
    started(vm, 'b')?;
    vm.expect(&format!("sysupdate: slot B (Dukovo {version}) proved itself"))?;
    // Proving itself starts Rescue's write, which holds the EFI system
    // partition mounted, and rgrub-setup refuses a mounted partition: it
    // waits for the write to end.
    vm.expect(&format!("sysupdate: Rescue is being written from Dukovo {version}"))?;
    run(
        vm,
        &format!(
            "while service sysupdate-stage status > /dev/null; do sleep 2; done; rgrub-setup \
             --efi {ESP} && echo \"grub: $((6 * 7))\""
        ),
        &["grub: 42"],
    )?;
    restart(vm)?;
    started(vm, 'b')
}

/// Says that the start has the boot manager's word on its command line
/// (`by_boot_manager`), or that it lacks it.
pub fn loader(vm: &mut Vm, by_boot_manager: bool) -> Result<(), String> {
    let (command, shown) = if by_boot_manager {
        ("grep -q loader=dukovo /kernel/cmdline && echo \"loader: $((6 * 7))\"", "loader: 42")
    } else {
        ("grep -q loader=dukovo /kernel/cmdline || echo \"loader: $((6 * 8))\"", "loader: 48")
    };
    run(vm, command, &[shown])
}

/// The `boot-manager-move` test.
fn boot_manager_move(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    started_by_grub(vm)?;
    loader(vm, false)?;
    vm.expect_anywhere(TRIED)?;
    run(
        vm,
        "boot-setup status",
        &["Started by: GRUB", "tried once through BootNext"],
    )?;

    // The start through BootNext: the boot manager's, and seen through, it
    // is first in the firmware's order.
    restart(vm)?;
    started(vm, 'b')?;
    loader(vm, true)?;
    vm.expect_anywhere("the boot manager started this system: it is first in the firmware's order")?;
    run(vm, "boot-setup status", &["Started by: Dukovo's boot manager", "Move from GRUB: done"])?;

    // BootOrder changed: the start after goes through it too, with no
    // BootNext.
    restart(vm)?;
    started(vm, 'b')?;
    loader(vm, true)?;
    power_off(vm)
}
