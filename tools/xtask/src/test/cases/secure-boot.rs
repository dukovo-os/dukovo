// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Secure Boot on a QEMU machine whose firmware starts in setup mode, from
//! Dukovo's certificate to a start the firmware refuses (design 1.2 step
//! 1b, 7 and 11.2). The machine is an installed system under OVMF's Secure
//! Boot build with an empty variable store, which the three starts of the
//! test keep.
//!
//! The first start is in setup mode with Secure Boot off: *secureboot
//! status* says so, and *secureboot enroll dukovo --microsoft* writes the
//! test authority's certificate, which the test build carries as the
//! release's, with Microsoft's, and ends setup mode. A machine flag
//! *iommu=off kdb* is put in *start.env* with *boot-setup settings* for the
//! next start.
//!
//! The second start has Secure Boot on: *secureboot status* says user mode,
//! Dukovo's certificate in db and lockdown on, the kernel says *Lockdown:
//! on (integrity)* and ignores both flags of the machine, with a line for
//! each, and its *lockdown* file reads *none [integrity]*.
//!
//! The third start follows an update staged into slot B, whose startup image
//! has one byte changed on the EFI system partition, which no signature
//! covers any more: the firmware refuses it (OVMF says *Access Denied*,
//! other firmware *Security Violation*), the boot manager's could-not-start
//! screen says *refused by Secure Boot* on the serial port, and slot A
//! starts by itself. (The design changes slot A's image and starts
//! slot B; the staged slot is the one the next start tries, so it is the
//! one to damage.)

use super::super::*;
use super::update_stage::{HEALTH_CHECK_ENDED, UPDATE_DISKS, power_off, restart, run, stage, started};

/// The test.
pub const CASE: Case = Case {
    name: "secure-boot",
    about: "Secure Boot under OVMF's Secure Boot build, from setup mode: secureboot enroll dukovo ends setup mode, the next start has Secure Boot on with Dukovo's certificate in db and the kernel in lockdown, which ignores the machine's iommu=off and kdb, and a staged update whose startup image has a byte changed is refused by the firmware, which the could-not-start screen says, and slot A starts by itself (design 1.2 step 1b)",
    firmware: Firmware::UefiSecure,
    media: Media::Disk,
    cmdline: "console-sign-in=off",
    cpus: 2,
    memory: "1G",
    reboot: true,
    image: TestImage::Installed,
    cpu_model: None,
    qemu: &[],
    script: secure_boot,
    disks: UPDATE_DISKS,
    second: None,
};

/// The installed disk's EFI system partition, its second.
pub const ESP: &str = "sda2";

/// The flags the machine's `start.env` holds in the second start, the
/// case's own and two that lockdown ignores.
const MACHINE_FLAGS: &str = "console-sign-in=off iommu=off kdb";

/// The line the kernel says for each flag lockdown ignores.
pub fn ignored(flag: &str) -> String {
    format!("Lockdown: ignored the flag {flag}")
}

/// What `secureboot status` says of a firmware in setup mode: Secure Boot
/// off, no keys, no lockdown. The first check of every Secure Boot test of
/// an installed system.
pub fn says_setup_mode(vm: &mut Vm) -> Result<(), String> {
    run(
        vm,
        "secureboot status | grep -E '^(Secure Boot|Keys|Lockdown)'",
        &["Secure Boot: off, setup mode", "Keys: setup mode", "Lockdown: off"],
    )?;
    run(
        vm,
        "echo \"setup mode: $(secureboot status --json | grep -c '\"setup_mode\":true')\"",
        &["setup mode: 1"],
    )
}

/// Enrolls Dukovo's certificate with Microsoft's, which ends setup mode:
/// the first start's work in every Secure Boot test that is not about the
/// owner's own keys.
pub fn enroll_dukovo(vm: &mut Vm) -> Result<(), String> {
    says_setup_mode(vm)?;
    // The command's own words go to a file: they are longer than a screen.
    run(
        vm,
        "secureboot enroll dukovo --microsoft --yes > /tmp/enroll 2>&1; echo \"enrolled: $? \
         $(grep -c 'Restart, and turn Secure Boot on' /tmp/enroll)\"",
        &["enrolled: 0 1"],
    )
}

/// Waits for the health check to see the start `started` waited for last
/// through, so that the restart after it shows no start-trouble screen.
/// `slot` is the letter in capitals and `version` the slot's release.
pub fn seen_through(vm: &mut Vm, slot: char, version: &str) -> Result<(), String> {
    vm.expect(&format!("sysupdate: this start of slot {slot} (Dukovo {version}) is seen through"))
}

/// Restarts the machine that the firmware now checks, and waits for the
/// kernel's word of lockdown and the start of `slot`.
pub fn restart_under_secure_boot(vm: &mut Vm, slot: char) -> Result<(), String> {
    restart(vm)?;
    vm.expect("Lockdown: on (integrity)")?;
    started(vm, slot)
}

/// What `secureboot status` and the kernel say of a machine that started
/// with Secure Boot on, by way of `keys`, the start of the status's `Keys`
/// line.
pub fn says_secure_boot_is_on(vm: &mut Vm, keys: &str) -> Result<(), String> {
    run(
        vm,
        "secureboot status | grep -E '^(Secure Boot|Keys|Lockdown)'",
        &["Secure Boot: on, user mode", keys, "Lockdown: on (integrity)"],
    )?;
    run(vm, "cat /kernel/security/lockdown", &["none [integrity]"])
}

/// Puts the machine flags that lockdown ignores into `start.env` of the
/// EFI system partition, through `boot-setup settings`, which wants the
/// root's UUID that `start.env` holds already.
fn put_machine_flags(vm: &mut Vm) -> Result<(), String> {
    run(
        vm,
        &format!(
            "{HEALTH_CHECK_ENDED}; mkdir -p /tmp/esp && mount -t fat {ESP} /tmp/esp && \
             U=$(grep '^start_root=' /tmp/esp/boot/grub/start.env) && umount /tmp/esp && \
             boot-setup settings --root \"${{U#start_root=}}\" --cmdline \
             '{MACHINE_FLAGS}' --timeout 0 {ESP} && echo \"flags: $((6 * 7))\""
        ),
        &["flags: 42"],
    )
}

/// One byte of the staged slot B's startup image changed, in its first
/// section after the headers: the Authenticode hash covers it, so the
/// signature the image carries no longer fits.
fn damage_slot_b(vm: &mut Vm) -> Result<(), String> {
    run(
        vm,
        &format!(
            "mkdir -p /tmp/esp && mount -t fat {ESP} /tmp/esp && printf XY | dd \
             of=/tmp/esp/EFI/Dukovo/b/startup.efi bs=1 seek=8192 conv=notrunc 2> /dev/null && \
             umount /tmp/esp && sync && echo \"damaged: $((6 * 7))\""
        ),
        &["damaged: 42"],
    )
}

/// Enrolls, starts with Secure Boot on, and falls back from an image the
/// firmware refuses.
fn secure_boot(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    // The first start: setup mode.
    started(vm, 'a')?;
    enroll_dukovo(vm)?;
    put_machine_flags(vm)?;
    seen_through(vm, 'A', VERSION)?;

    // The second: Secure Boot on, and lockdown.
    restart(vm)?;
    vm.expect("Lockdown: on (integrity)")?;
    vm.expect_ahead(&ignored("iommu=off"))?;
    vm.expect_ahead(&ignored("kdb"))?;
    started(vm, 'a')?;
    says_secure_boot_is_on(vm, "Keys: Dukovo's certificate in db; Microsoft's keys kept")?;
    // The kernel's own list of the flags it took leaves them out too.
    run(vm, "echo \"flags: $(grep -c 'iommu=off' /kernel/cmdline)\"", &["flags: 0"])?;

    // The third: a staged update that the firmware refuses.
    stage(vm, "good")?;
    damage_slot_b(vm)?;
    seen_through(vm, 'A', VERSION)?;
    restart(vm)?;
    vm.expect("could not start")?;
    vm.expect("refused by Secure Boot")?;
    started(vm, 'a')?;
    power_off(vm)
}
