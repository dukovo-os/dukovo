// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Rescue under Secure Boot (design 1.2 step 1b, 4.1 and 11.2). An installed
//! system under OVMF's Secure Boot build enrolls Dukovo's certificate in
//! setup mode, as *secure-boot* does, and restarts with Secure Boot on.
//! An update staged then starts as slot B and proves itself, which has the
//! stage write Rescue again from it, with its startup image signed as the
//! release signs it. *reboot --into rescue* then restarts into Rescue, which
//! the firmware checks like any other program: the kernel says *Lockdown:
//! on (integrity)* and Spark says that this is Rescue. The start after
//! Rescue is the usual one, slot B.

use super::super::*;
use super::secure_boot::{enroll_dukovo, restart_under_secure_boot, seen_through};
use super::update_stage::{
    UPDATE_DISKS, power_off, restart, run, stage, started, type_command,
};

/// The test.
pub const CASE: Case = Case {
    name: "secure-boot-rescue",
    about: "Rescue starts under Secure Boot: with Dukovo's certificate enrolled from setup mode and an update proved as slot B, reboot --into rescue starts Rescue's signed startup image, which the firmware accepts, in lockdown (design 1.2 step 1b)",
    firmware: Firmware::UefiSecure,
    media: Media::Disk,
    cmdline: "console-sign-in=off",
    cpus: 2,
    memory: "1G",
    reboot: true,
    image: TestImage::Installed,
    cpu_model: None,
    qemu: &[],
    script: secure_boot_rescue,
    disks: UPDATE_DISKS,
    second: None,
};

/// Enrolls, updates, and starts Rescue once.
fn secure_boot_rescue(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    let version = test_update_version("good");

    // The first start: setup mode.
    started(vm, 'a')?;
    enroll_dukovo(vm)?;
    seen_through(vm, 'A', VERSION)?;

    // The second: Secure Boot on, and the update staged.
    restart_under_secure_boot(vm, 'a')?;
    stage(vm, "good")?;
    seen_through(vm, 'A', VERSION)?;

    // The third: slot B proves itself, and Rescue is written from it.
    restart(vm)?;
    vm.expect("Lockdown: on (integrity)")?;
    started(vm, 'b')?;
    vm.expect(&format!("sysupdate: slot B (Dukovo {version}) proved itself"))?;
    vm.expect(&format!("sysupdate: Rescue is being written from Dukovo {version}"))?;
    run(
        vm,
        "while service sysupdate-stage status > /dev/null; do sleep 2; done; sysupdate status | \
         grep Rescue",
        &[&format!("Rescue: Dukovo {version}")],
    )?;

    // Rescue, once.
    type_command(vm, "reboot --into rescue")?;
    vm.expect("spark: asked to restart the machine")?;
    vm.expect("Lockdown: on (integrity)")?;
    vm.expect("spark: this is Rescue (ADR 0460): dukovo-rescue(8) runs on the consoles")?;
    vm.monitor("system_reset")?;
    // The start after is the usual one: slot B, perhaps through the
    // start-trouble screen if the stay in Rescue counts as a start not seen
    // through, which Enter answers.
    if vm.expect_first(&["did not finish starting", "spark: started slot b, @system.b"])? == 0 {
        vm.press(&["ret"])?;
        vm.expect("spark: started slot b, @system.b")?;
    }
    vm.expect("; tty1 is shown")?;
    power_off(vm)
}
