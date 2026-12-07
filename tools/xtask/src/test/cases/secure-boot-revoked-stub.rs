// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A startup image whose stub a release has revoked, under Secure Boot
//! (design 1.2 step 1b, 6 and 11.2, ADR 0969). An installed system under
//! OVMF's Secure Boot build enrolls Dukovo's certificate in setup mode, as
//! *secure-boot* does, and restarts with Secure Boot on. The test update
//! *revoked* is staged then: its startup image is made by the same build and
//! signed with the test key, whose certificate db holds, but its *.sbat*
//! gives the stub generation 0, below the boot manager's minimum of 1. The
//! firmware would start the image; the boot manager refuses it before it
//! asks, with the could-not-start screen's reason *revoked: this version's
//! startup image has a known flaw*, and slot A, the other slot, starts by
//! itself.

use super::super::*;
use super::secure_boot::{enroll_dukovo, restart_under_secure_boot, seen_through};
use super::update_stage::{UPDATE_DISKS, power_off, restart, stage, started};

/// The test.
pub const CASE: Case = Case {
    name: "secure-boot-revoked-stub",
    about: "A signed startup image whose stub generation is 0, below the boot manager's minimum of 1, is refused by the boot manager as revoked before the firmware is asked to start it, and the other slot starts by itself, under Secure Boot (design 1.2 step 1b, ADR 0969)",
    firmware: Firmware::UefiSecure,
    media: Media::Disk,
    cmdline: "console-sign-in=off",
    cpus: 2,
    memory: "1G",
    reboot: true,
    image: TestImage::Installed,
    cpu_model: None,
    qemu: &[],
    script: secure_boot_revoked_stub,
    disks: UPDATE_DISKS,
    second: None,
};

/// Enrolls, stages the update with the revoked stub, and falls back.
fn secure_boot_revoked_stub(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    // The first start: setup mode.
    started(vm, 'a')?;
    enroll_dukovo(vm)?;
    seen_through(vm, 'A', VERSION)?;

    // The second: Secure Boot on, and the update staged.
    restart_under_secure_boot(vm, 'a')?;
    stage(vm, "revoked")?;
    seen_through(vm, 'A', VERSION)?;

    // The third: the boot manager refuses slot B, and slot A starts.
    restart(vm)?;
    vm.expect("could not start")?;
    vm.expect("revoked: this version's startup image has a known flaw")?;
    started(vm, 'a')?;
    power_off(vm)
}
