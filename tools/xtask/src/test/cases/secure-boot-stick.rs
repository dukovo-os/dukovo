// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The install stick under Secure Boot (design 1.2 step 1b, 5.6 and 11.2).
//! The stick, as *ob image* makes it, starts under OVMF's Secure Boot build
//! with an empty variable store: the firmware is in setup mode, and the live
//! system, which carries Dukovo's certificate and *secureboot*, enrolls it
//! with Microsoft's, as the installer does after an install. The stick then
//! starts again with Secure Boot on: the firmware accepts the boot manager
//! and the live startup image, signed with the test key, the kernel says
//! *Lockdown: on (integrity)*, *secureboot status* says user mode with
//! Dukovo's certificate in db, and the installer is there to run.

use super::super::*;
use super::install_uefi::live_shell;
use super::secure_boot::{enroll_dukovo, says_secure_boot_is_on};
use super::update_stage::{restart, run};

/// The test.
pub const CASE: Case = Case {
    name: "secure-boot-stick",
    about: "The install stick starts under Secure Boot: its live system enrolls Dukovo's certificate in the firmware's setup mode, and the stick then starts again with Secure Boot on, its signed boot manager and startup image accepted by the firmware, in lockdown, with the installer there to run (design 1.2 step 1b)",
    firmware: Firmware::UefiSecure,
    media: Media::Usb,
    // The live menu entry has its own flags before these.
    cmdline: "",
    cpus: 2,
    memory: "1G",
    reboot: true,
    image: TestImage::Live,
    cpu_model: None,
    qemu: &[],
    script: secure_boot_stick,
    disks: &[],
    second: None,
};

/// Enrolls from the live system, and starts the stick again.
fn secure_boot_stick(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    // The first start: setup mode.
    live_shell(vm)?;
    enroll_dukovo(vm)?;
    restart(vm)?;

    // The second: Secure Boot on.
    vm.expect("Lockdown: on (integrity)")?;
    live_shell(vm)?;
    says_secure_boot_is_on(vm, "Keys: Dukovo's certificate in db; Microsoft's keys kept")?;
    run(vm, "command -v dukovo-install > /dev/null && echo \"installer: $((6 * 7))\"", &["installer: 42"])?;
    vm.type_text("poweroff\n")?;
    vm.expect("spark: asked to power off the machine")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}
