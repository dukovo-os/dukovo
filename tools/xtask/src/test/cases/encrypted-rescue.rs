// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Rescue on an encrypted disk (ADRs 0460 and 0978). The stick installs
//! Dukovo with an encrypted disk and no TPM, and Rescue on its EFI system
//! partition. From the disk, alice adds a health check that never ends, and
//! three starts cut short, each asking for the passphrase, start Rescue.
//! It asks for the passphrase or the recovery key before it looks for the
//! root, refuses a wrong one, opens the disk with the right one and mounts
//! it: alice signs in against the root's accounts, and its shell finds the
//! unlocked device mounted.

use super::super::*;
use super::encrypted_root::*;
use super::install_uefi::{PASSWORD, nothing};
use super::rescue::{NEVER_HEALTHY, alice_signs_in, choose, sign_in_at_screen};

pub const CASE: Case = Case {
    name: "encrypted-rescue",
    about: "Rescue on an encrypted disk: after three starts cut short it asks for the passphrase, refuses a wrong one, opens and mounts the root, and alice signs in against its accounts (ADRs 0460 and 0978)",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    // The live menu entry has its own flags before these.
    cmdline: "",
    cpus: 2,
    memory: "1G",
    reboot: true,
    image: TestImage::Live,
    cpu_model: None,
    qemu: &[],
    script: install,
    disks: DISKS,
    second: Some(SecondBoot { cmdline: "", before: nothing, script: rescued }),
};

const DISKS: &[Disk] = &[target("")];

/// The first boot, from the stick.
fn install(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    install_with(vm, "encrypted-rescue.json", "vda", &["vda4 is encrypted"])
}

/// The second boot, from the installed disk, and the starts after it.
fn rescued(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    open_at_start(vm)?;
    vm.expect("sysupdate: this start of slot A (Dukovo ")?;
    alice_signs_in(vm)?;
    answer_prompt(
        vm,
        "$",
        &format!(
            "clear; printf '{NEVER_HEALTHY}' > health.toml; echo '{PASSWORD}' | elevate -S cp \
             /users/alice/health.toml /system/settings/sysupdate/health.toml && sync; echo \
             \"set: $((40 + $?))\""
        ),
    )?;
    vm.expect_screen(&["set: 40"])?;
    // Three starts cut short: each opens the disk, reaches its services and
    // not its health check.
    vm.monitor("system_reset")?;
    for _ in 0..3 {
        open_at_start(vm)?;
        vm.expect("spark: started logd (")?;
        vm.monitor("system_reset")?;
    }

    vm.expect("spark: this is Rescue (ADR 0460): dukovo-rescue(8) runs on the consoles")?;
    vm.expect_screen(&["The Dukovo root is on an encrypted disk: ", PROMPT.trim_end()])?;
    vm.type_text("not the passphrase\n")?;
    vm.expect_screen(&["That passphrase is not right."])?;
    vm.type_text(&format!("{PASSPHRASE}\n"))?;
    sign_in_at_screen(vm)?;
    vm.expect_screen_without(PASSPHRASE)?;
    choose(vm, "10")?;
    answer_prompt(
        vm,
        "#",
        "clear; grep -q -- -unlocked /processes/mounts && echo \"open: $((40 + 2))\"",
    )?;
    vm.expect_screen(&["open: 42"])?;
    answer_prompt(vm, "#", "exit")?;
    vm.expect_screen(&["Back in Rescue."])?;
    choose(vm, "13")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}
