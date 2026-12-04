// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The start menu's memory test (ADR 0488) under UEFI: memtest86+ from
//! the default slot's startup folder, as Troubleshooting's "Test the
//! memory" starts it. An installed system's menu stays hidden at a start
//! that was seen through unless Shift is held, so the case cuts a start
//! short ([`cut_short`]): the start-trouble screen shows, drawn on the
//! serial port too, and keys choose More choices, then Troubleshooting and
//! its last entry. The boot manager starts memtest86+ as an EFI program,
//! with the menu's serial port as its console, and it shows its version
//! and runs its first test there. Under a BIOS (*memory-test-bios*), GRUB's
//! menu makes the entry its default and starts it.

use super::super::*;
use super::start_menu::cut_short;
use super::update_stage::{restart, run, started};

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

/// The start-trouble screen's More choices, by its number.
const MORE_CHOICES: &str = "5";

/// Troubleshooting's place in the menu of a system with one slot and no
/// Windows, counted from 0: after the slot's entry and the start for
/// trouble with it (dukovo-boot(7)).
const TROUBLESHOOTING: usize = 2;

/// Shows the menu after a start cut short, and starts Troubleshooting's
/// memory test from it.
pub fn memory_test(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    cut_short(vm)?;
    vm.press(&[MORE_CHOICES])?;
    vm.expect("Troubleshooting")?;
    vm.press(&["home"])?;
    for _ in 0..TROUBLESHOOTING {
        vm.press(&["down"])?;
    }
    // Its list, and the memory test at its end.
    vm.press(&["right"])?;
    vm.press(&["end"])?;
    vm.press(&["ret"])?;
    first_test(vm)
}

/// Makes Troubleshooting's memory test GRUB's default on the EFI system
/// partition, which a BIOS's GRUB reads too, and restarts into it.
pub fn memory_test_bios(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    started(vm, 'a')?;
    run(
        vm,
        &format!(
            "mkdir -p /tmp/esp && mount -t fat {ESP} /tmp/esp && echo \
             'set default=\"troubleshooting>memory-test\"' >> /tmp/esp/boot/grub/grub.cfg && \
             umount /tmp/esp && sync && echo \"menu: $((6 * 7))\""
        ),
        &["menu: 42"],
    )?;
    restart(vm)?;
    first_test(vm)
}

/// memtest86+'s version, then its first test, after the few seconds it
/// waits for a key that would change its settings.
fn first_test(vm: &mut Vm) -> Result<(), String> {
    vm.expect("Memtest86+ v8.10")?;
    vm.expect("[Address test, walking ones")?;
    Ok(())
}
