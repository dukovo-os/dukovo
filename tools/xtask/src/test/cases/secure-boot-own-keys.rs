// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Secure Boot with the owner's own keys, from setup mode (design 1.2 step
//! 1b, 5.3 and 11.2). An installed system under OVMF's Secure Boot build,
//! with an empty variable store, keeps a passphrase in a file that only root
//! reads, as *--passphrase-file* asks of a test. *secureboot keys create*
//! makes the owner's keys, *secureboot sign* adds the owner's signature to
//! the boot programs of the EFI system partition beside Dukovo's, and
//! *secureboot enroll own* makes the owner's keys the firmware's, without
//! Dukovo's certificate, so that the next start is checked against the
//! owner's db alone.
//!
//! The second start has Secure Boot on with the owner's own keys and no
//! certificate of Dukovo's in db. An update staged then is written with
//! Dukovo's signature alone, which the firmware would refuse: the stage says
//! that it is held until it is signed for Secure Boot, and slot A stays the
//! next start. Rescue waits for the owner's signature too: the installed
//! test image has no Rescue of its release, and its health check asks for
//! one. *secureboot sign* adds the owner's signature to the staged slot and
//! offers it, and the start after it is slot B, which proves itself. The
//! machine has no update server, from which Rescue's signed metadata
//! would come, so *sign* says that Rescue is not written and goes on.

use super::super::*;
use super::secure_boot::{
    restart_under_secure_boot, says_secure_boot_is_on, says_setup_mode, seen_through,
};
use super::update_stage::{UPDATE_DISKS, UPDATES, power_off, restart, run, started};

/// The test.
pub const CASE: Case = Case {
    name: "secure-boot-own-keys",
    about: "Secure Boot with the owner's own keys from setup mode: secureboot keys create, sign and enroll own (with a passphrase file only root reads) make the next start check the owner's db alone, an update staged then is held until secureboot sign adds the owner's signature, and slot B then starts and proves itself (design 1.2 step 1b)",
    firmware: Firmware::UefiSecure,
    media: Media::Disk,
    cmdline: "console-sign-in=off",
    cpus: 2,
    memory: "1G",
    reboot: true,
    image: TestImage::Installed,
    cpu_model: None,
    qemu: &[],
    script: secure_boot_own_keys,
    disks: UPDATE_DISKS,
    second: None,
};

/// Where the passphrase is, in a file of root's alone.
const PASSPHRASE_FILE: &str = "/tmp/passphrase";

/// Puts the passphrase in [`PASSPHRASE_FILE`], readable by root only: the
/// commands refuse a file that others may read.
fn put_passphrase(vm: &mut Vm) -> Result<(), String> {
    run(
        vm,
        &format!(
            "printf 'a passphrase for the test\\n' > {PASSPHRASE_FILE} && chmod 600 \
             {PASSPHRASE_FILE} && echo \"passphrase: $((6 * 7))\""
        ),
        &["passphrase: 42"],
    )
}

/// Signs the boot programs of every EFI system partition with the owner's
/// key, and completes an update that was held for it. The command's last
/// line follows its status, so that a failure's screen shows why.
fn sign(vm: &mut Vm) -> Result<(), String> {
    run(
        vm,
        &format!(
            "secureboot sign --passphrase-file {PASSPHRASE_FILE} > /tmp/said 2>&1; echo \
             \"sign: $?\"; tail -n 1 /tmp/said"
        ),
        &["sign: 0"],
    )
}

/// Makes the owner's keys, signs the boot programs with them and enrolls
/// them, for a restart with Secure Boot on.
fn enroll_own_keys(vm: &mut Vm) -> Result<(), String> {
    put_passphrase(vm)?;
    run(
        vm,
        &format!(
            "secureboot keys create --passphrase-file {PASSPHRASE_FILE} > /tmp/said 2>&1; echo \
             \"keys: $? $(ls /system/state/secureboot | grep -c -E '^(pk|kek|db)[.]')\""
        ),
        &["keys: 0 6"],
    )?;
    sign(vm)?;
    run(
        vm,
        &format!(
            "secureboot enroll own --passphrase-file {PASSPHRASE_FILE} --yes > /tmp/said 2>&1; \
             echo \"enroll: $? $(grep -c 'Restart, and turn Secure Boot on' /tmp/said)\""
        ),
        &["enroll: 0 1"],
    )
}

/// Stages the update `good` from the updates' disk, and sees that the stage
/// holds it for the owner's signature: slot A stays the next start.
fn stage_held(vm: &mut Vm) -> Result<(), String> {
    vm.expect_anywhere(&format!("spark: mounted the FAT filesystem of vda at {UPDATES}"))?;
    run(
        vm,
        "printf 'stable = 10\\n' > /system/settings/sysupdate/health.toml && echo \"short: \
         $((6 * 7))\"",
        &["short: 42"],
    )?;
    run(
        vm,
        &format!(
            "sysupdate stage {UPDATES}/good > /tmp/said 2>&1; echo \"stage: $? $(grep -c 'held \
             until it is signed for Secure Boot' /tmp/said)\""
        ),
        &["stage: 0 1"],
    )?;
    run(
        vm,
        "sysupdate status | grep -E '^(Running|Next start)'; sysupdate status | grep -q \
         'secureboot sign' && echo \"asked to sign: $((6 * 7))\"",
        &["Running:  slot A", "Next start: slot A", "asked to sign: 42"],
    )
}

/// Keys, signature and enrollment, then the held update.
fn secure_boot_own_keys(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    let version = test_update_version("good");

    // The first start: setup mode.
    started(vm, 'a')?;
    says_setup_mode(vm)?;
    enroll_own_keys(vm)?;
    seen_through(vm, 'A', VERSION)?;

    // The second: the owner's db alone, and an update that waits.
    restart_under_secure_boot(vm, 'a')?;
    says_secure_boot_is_on(vm, "Keys: the owner's own keys")?;
    run(
        vm,
        "echo \"dukovo: $(secureboot status | grep '^  db:' | grep -c 'Dukovo Secure Boot')\"",
        &["dukovo: 0"],
    )?;
    put_passphrase(vm)?;
    stage_held(vm)?;
    sign(vm)?;
    run(
        vm,
        "echo \"rescue: $(grep -c 'which waits for your signature, is not written' /tmp/said)\"",
        &["rescue: 1"],
    )?;
    run(
        vm,
        "sysupdate status",
        &[
            &format!("Slot B:   Dukovo {version}, an update being tried: 3 tries left"),
            "Next start: slot B",
        ],
    )?;
    seen_through(vm, 'A', VERSION)?;

    // The third: the signed slot B.
    restart(vm)?;
    vm.expect("Lockdown: on (integrity)")?;
    started(vm, 'b')?;
    vm.expect(&format!("sysupdate: slot B (Dukovo {version}) proved itself"))?;
    power_off(vm)
}
