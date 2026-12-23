// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A hot-plug slot whose card has a PCIe switch on it (Phase 19, ADR
//! 0672). QEMU's q35 machine under UEFI has a root port with a slot, 41,
//! and in it from boot a switch, whose one downstream port has a slot of
//! its own, 42, with an NVMe disk. The firmware's \_OSC gives the kernel
//! the hot-plug of both.
//!
//! The switch cannot be let go of, as what came in its place would need
//! bus numbers, so slot 41 keeps its power whoever asks: its file power
//! refuses, and its button (QEMU's device_del) is refused with a line in
//! the log. The disk behind the switch is there and reads after each. In
//! its own slot it is let go of as any other, and slot 41 stays as it was.

use super::super::*;
use super::crash_dump::answer_within;

/// What QEMU is given: the root port, the switch and the disk behind it.
const DEVICES: &[&str] = &[
    "-global",
    "ICH9-LPC.acpi-pci-hotplug-with-bridge-support=off",
    "-device",
    "pcie-root-port,id=bay,bus=pcie.0,chassis=41,slot=41",
    "-device",
    "x3130-upstream,id=switch,bus=bay",
    "-device",
    "xio3130-downstream,id=inner,bus=switch,chassis=42,slot=42",
    "-drive",
    "driver=null-co,if=none,id=swdisk,size=64M,read-zeroes=on",
    "-device",
    "nvme,serial=bay-switch,drive=swdisk,bus=inner",
];

pub const CASE: Case = Case {
    name: "slot-switch",
    about: "a hot-plug slot whose card is a PCIe switch with an NVMe disk behind it, on q35 under UEFI, from boot: neither the slot's power file nor its button takes the switch's power, the log says that the switch's driver cannot let go of it, and the disk reads after each; the disk is let go of in its own slot behind the switch (ADR 0672)",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "console-sign-in=off",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: DEVICES,
    script: slot_switch,
    disks: &[],
    second: None,
};

/// The power file of the switch's slot, and what is there after. Each
/// result line's label is in the typed command only before its `$(`, so the
/// screen shows a line only once the command has run.
const POWER: &str = "clear; cd /kernel/bus/pci/slots; \
    echo \"slots $(ls | tr '\\n' ' ')\"; \
    echo \"power $(echo 0 2> /dev/null > 41/power; echo $?)\"; \
    echo \"still $(cat 41/state) $(cat 41/power) $(cat 42/state)\"; \
    echo \"reads $(dd if=/devices/nvme0n1 bs=1M skip=8 count=4 2> /dev/null | wc -c | tr -d ' ')\"; cd /";

/// The same after the switch's button.
const PRESSED: &str = "clear; cd /kernel/bus/pci/slots; \
    echo \"pressed $(cat 41/state) $(cat 41/power) $(cat 42/state)\"; \
    echo \"reads $(dd if=/devices/nvme0n1 bs=1M skip=16 count=4 2> /dev/null | wc -c | tr -d ' ')\"; cd /";

/// The disk, let go of in its own slot.
const LET_GO: &str = "clear; \
    echo \"said $(storage remove nvme0n1 | grep -c 'nvme0n1 can be taken out now')\"; \
    echo \"left $(ls /devices/nvme0n1 2> /dev/null | wc -l)\"; \
    echo \"after $(cat /kernel/bus/pci/slots/41/state)\"";

fn slot_switch(vm: &mut Vm, case: &Case) -> Result<(), String> {
    const REFUSED: &str = "PCIe: slot 41: its card is not let go: radix-pcie cannot let go of a";
    boot_report(vm, case)?;
    vm.expect_anywhere("PCIe: 2 slots whose card may come and go while the machine runs")?;
    vm.expect_anywhere("Boot complete.")?;
    vm.expect("spark: started consoled (/system/commands/consoled) as process ")?;
    vm.expect_screen(&[&format!("{RELEASE} {VERSION} (tty1)"), "# "])?;

    answer_prompt(vm, "#", POWER)?;
    vm.expect(REFUSED)?;
    vm.expect_screen(&["slots 41 42", "power 1", "still on 1 on", "reads 4194304"])?;

    vm.monitor("device_del switch")?;
    vm.expect("PCIe: slot 41: its button was pressed: its card is let go in 5 s")?;
    vm.expect(REFUSED)?;
    answer_within(vm, "#", PRESSED, 60)?;
    vm.expect_screen(&["pressed on 1 on", "reads 4194304"])?;

    answer_within(vm, "#", LET_GO, 60)?;
    vm.expect("PCIe: slot 42: its card was let go and can be taken out")?;
    vm.expect_screen(&["said 1", "left 0", "after on"])?;
    if vm.log().contains("Radix panic") {
        return Err("the kernel panicked".into());
    }
    Ok(())
}
