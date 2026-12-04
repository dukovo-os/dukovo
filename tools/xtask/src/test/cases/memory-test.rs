// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The start menu's memory test (ADR 0488) under UEFI: memtest86+ from
//! the default slot's startup folder, as Troubleshooting's "Test the
//! memory" starts it. Once its start is seen through, the installed system
//! makes the boot manager's menu wait, with boot-setup(8) *settings* and
//! the root and command line its start settings had, and restarts. The
//! menu, drawn on the serial port too, is chosen by keys: Troubleshooting,
//! then its last entry. The boot manager starts memtest86+ as an EFI
//! program, with the menu's serial port as its console, and it shows its
//! version and runs its first test there.

use super::super::*;
use super::update_stage::{restart, run, seen_through, started};

/// The test.
pub const CASE: Case = Case {
    name: "memory-test",
    about: "the start menu's Troubleshooting starts memtest86+ from the default slot under UEFI, on the menu's serial port, and it runs its first test (ADR 0488)",
    firmware: Firmware::Uefi,
    media: Media::Disk,
    cmdline: "console-sign-in=off",
    cpus: 2,
    memory: "512M",
    reboot: true,
    image: TestImage::Installed,
    cpu_model: None,
    qemu: &[],
    script: memory_test,
    disks: &[],
    second: None,
};

/// The test disk's EFI system partition, its second.
const ESP: &str = "sda2";

/// Its start settings, mounted.
const SETTINGS: &str = "/tmp/esp/boot/grub/start.env";

/// Troubleshooting's place in the menu of a system with one slot and no
/// Windows, counted from 0: after the slot's entry and the start for
/// trouble with it (dukovo-boot(7)).
const TROUBLESHOOTING: usize = 2;

/// Makes the menu wait, and starts Troubleshooting's memory test from it.
pub fn memory_test(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    started(vm, 'a')?;
    // A start not seen through would show the start-trouble screen.
    seen_through(vm)?;
    run(
        vm,
        &format!(
            "mkdir -p /tmp/esp && mount -t fat {ESP} /tmp/esp && root=$(sed -n \
             's/^start_root=//p' {SETTINGS}) && line=$(sed -n 's/^start_cmdline=//p' {SETTINGS}) \
             && umount /tmp/esp && boot-setup settings --root \"$root\" --cmdline \"$line\" \
             --timeout 30 {ESP} > /tmp/said 2>&1 && echo \"menu: $((6 * 7))\""
        ),
        &["menu: 42"],
    )?;
    restart(vm)?;
    vm.expect("Troubleshooting")?;
    vm.press(&["home"])?;
    for _ in 0..TROUBLESHOOTING {
        vm.press(&["down"])?;
    }
    // Its list, and the memory test at its end.
    vm.press(&["right"])?;
    vm.press(&["end"])?;
    vm.press(&["ret"])?;
    vm.expect("Memtest86+ v8.10")?;
    // Its first test, after the few seconds it waits for a key that
    // would change its settings.
    vm.expect("[Address test, walking ones")?;
    Ok(())
}
