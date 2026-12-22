// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Disks that are put in and taken out while the machine runs (Phase 19,
//! ADR 0672, ADR 0673). QEMU's q35 machine under UEFI has two root ports
//! with a slot, 31 and 32, both empty at boot, and leaves their hot-plug
//! to the system (its own, through ACPI, is off), so the firmware's \_OSC
//! gives it to the kernel. A SATA disk is on port 1 of the machine's AHCI
//! controller.
//!
//! An NVMe disk is put into slot 31: the kernel sets the card up, names
//! the disk nvme0n1, and its file bay says the slot, whose light `storage
//! blink` turns on and off. A Btrfs volume is made on it and mounted.
//! While files are copied there, the root port reports a fatal error of
//! its link (`DLP`, from QEMU's monitor): the kernel resets the link, has
//! the driver set the disk up again, and every copy ends and is the same
//! as the file it was made from. The disk is not let go of while it is
//! mounted, by `storage remove`, by the slot's file power, or when the
//! slot's button is pressed (QEMU's device_del). Unmounted, `storage
//! remove` lets it go, and QEMU takes the card out once the slot is off.
//!
//! The same disk is then put into slot 32, where it has the same name,
//! volumed mounts its volume, and the files are there. Unmounted, it is
//! taken out with the slot's button, five seconds after it is pressed.
//!
//! The SATA disk is let go of with `storage remove`, which says its port,
//! is gone from /devices, and is back, under its name, after `storage
//! rescan`.

use super::super::*;
use super::crash_dump::answer_within;

/// What QEMU is given: the root ports, and the SATA disk.
const DEVICES: &[&str] = &[
    "-global",
    "ICH9-LPC.acpi-pci-hotplug-with-bridge-support=off",
    "-device",
    "pcie-root-port,id=bay1,bus=pcie.0,chassis=31,slot=31",
    "-device",
    "pcie-root-port,id=bay2,bus=pcie.0,chassis=32,slot=32",
    "-drive",
    "driver=null-co,if=none,id=satadisk,size=64M,read-zeroes=on",
    "-device",
    "ide-hd,drive=satadisk,bus=ide.1,serial=bay-sata",
];

pub const CASE: Case = Case {
    name: "disk-hotplug",
    about: "disks put in and taken out while the machine runs, on q35 under UEFI with two hot-plug root ports whose slots the firmware's _OSC gives the kernel: an NVMe disk put into slot 31 is set up as nvme0n1, says its slot, and has its bay light blinked; a fatal error of the root port's link while files are copied to its Btrfs volume has the kernel reset the link and the driver go on, and every copy is right; the disk is not let go of while it is mounted, by storage remove, the slot's power file or the slot's button, and is let go of once it is unmounted; in slot 32 it has its name and its files again, and the slot's button takes it out; a SATA disk is let go of by storage remove, which says its port, and is back after storage rescan (ADR 0672, ADR 0673)",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "console-sign-in=off",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: DEVICES,
    script: disk_hotplug,
    disks: &[],
    second: None,
};

/// The size of the NVMe disk.
const SIZE: u64 = 1 << 30;

/// The slots as they are at boot. Each result line's label is in the typed
/// command only before its `$(`, so the screen shows a line only once the
/// command has run.
const EMPTY: &str = "clear; cd /kernel/bus/pci/slots; \
    echo \"slots $(ls | tr '\\n' ' ')\"; \
    echo \"states $(cat 31/state) $(cat 32/state)\"; \
    echo \"cards $(cat 31/adapter) $(cat 32/adapter)\"; cd /";

/// The disk in its slot, and the slot's light.
const IN_ITS_BAY: &str = "clear; cd /kernel/block/nvme0n1; \
    echo \"bay $(grep -c -x -e 'slot 31' -e 'light slot' -e 'locate 0' -e 'removable 1' bay)\"; \
    echo \"slot $(cat /kernel/bus/pci/slots/31/state) $(cat /kernel/bus/pci/slots/31/power)\"; \
    echo \"blinked $(storage blink nvme0n1 > /dev/null; echo $?) $(cat locate) $(cat /kernel/bus/pci/slots/31/attention)\"; \
    echo \"dark $(storage blink --off nvme0n1 > /dev/null; echo $?) $(cat locate) $(cat /kernel/bus/pci/slots/31/attention)\"; cd /";

/// A volume on the disk, a file to copy, and six copies of it made one
/// after another, each written out before the next.
const COPY: &str = "clear; mkfs-btrfs -q nvme0n1 && mkdir /tmp/bay && mount nvme0n1 /tmp/bay; \
    seq 1 4000000 > /tmp/bay/numbers; \
    for i in 1 2 3 4 5 6; do cp /tmp/bay/numbers /tmp/bay/copy$i; sync; echo \"copy $(echo made) $i\"; done";

/// The copies, and that the disk is no longer marked failed.
const COPIED: &str = "clear; \
    echo \"same $(for i in 1 2 3 4 5 6; do cmp /tmp/bay/numbers /tmp/bay/copy$i && echo yes; done | grep -c yes)\"; \
    echo \"failed $(cat /kernel/bus/pci/devices/*/error_state | grep -c failed)\"";

/// What asks for the disk while it is mounted.
const KEPT: &str = "clear; \
    echo \"remove $(storage remove nvme0n1 2>&1 | grep -c 'cannot be taken out')\"; \
    echo \"file $(echo 1 2> /dev/null > /kernel/block/nvme0n1/remove; echo $?)\"; \
    echo \"power $(echo 0 2> /dev/null > /kernel/bus/pci/slots/31/power; echo $?)\"; \
    echo \"still $(cat /kernel/bus/pci/slots/31/state) $(ls /devices/nvme0n1 | wc -l)\"";

/// Unmounted, the disk is let go of.
const LET_GO: &str = "clear; umount /tmp/bay; \
    echo \"said $(storage remove nvme0n1 | grep -c 'nvme0n1 can be taken out now')\"; \
    echo \"left $(ls /devices/nvme0n1 2> /dev/null | wc -l)\"";

/// The disk in the other slot, where volumed has mounted its volume.
const MOVED: &str = "clear; \
    echo \"bay $(grep -c -x 'slot 32' /kernel/block/nvme0n1/bay)\"; \
    echo \"files $(cmp /volumes/nvme0n1/numbers /volumes/nvme0n1/copy6 && ls /volumes/nvme0n1 | wc -l)\"; \
    echo \"first $(cat /kernel/bus/pci/slots/31/state) $(cat /kernel/bus/pci/slots/31/adapter)\"; umount /volumes/nvme0n1";

/// The slot once its button took the disk out.
const PRESSED: &str = "clear; \
    echo \"second $(cat /kernel/bus/pci/slots/32/state) $(ls /devices/nvme0n1 2> /dev/null | wc -l)\"";

/// The SATA disk, let go of and looked for.
const SATA: &str = "clear; \
    echo \"port $(grep -c -x -e 'port 1' -e 'removable 1' /kernel/block/sda/bay)\"; \
    echo \"said $(storage remove sda | grep -c 'It is in SATA port 1 of the controller at ')\"; \
    echo \"left $(ls /devices/sda 2> /dev/null | wc -l)\"; \
    echo \"found $(storage rescan)\"; \
    echo \"back $(cat /kernel/block/sda/device/serial)\"";

/// Waits up to `seconds` until the screen shows `needles`.
fn shows_within(vm: &mut Vm, needles: &[&str], seconds: u64) -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_secs(seconds);
    loop {
        match vm.expect_screen(needles) {
            Err(_) if Instant::now() < deadline => {}
            shown => return shown,
        }
    }
}

/// Puts the NVMe disk, whose bytes are in `image`, into the slot of
/// `port`, as QEMU's device `card`.
fn put_in(vm: &mut Vm, image: &Path, port: &str, card: &str) -> Result<(), String> {
    let node = format!("{card}-disk");
    vm.add_disk_file(&node, image)?;
    vm.monitor(&format!("device_add nvme,serial=bay-nvme,drive={node},bus={port},id={card}"))
}

fn disk_hotplug(vm: &mut Vm, case: &Case) -> Result<(), String> {
    boot_report(vm, case)?;
    vm.expect_anywhere("PCIe: 2 slots whose card may come and go while the machine runs")?;
    vm.expect_anywhere("Boot complete.")?;
    vm.expect("spark: started consoled (/system/commands/consoled) as process ")?;
    vm.expect_screen(&[&format!("{RELEASE} {VERSION} (tty1)"), "# "])?;
    answer_prompt(vm, "#", EMPTY)?;
    vm.expect_screen(&["slots 31 32", "states empty empty", "cards 0 0"])?;

    let image = vm.dir().join("disk-hotplug.img");
    std::fs::File::create(&image)
        .and_then(|file| file.set_len(SIZE))
        .map_err(|err| format!("making {}: {err}", image.display()))?;
    put_in(vm, &image, "bay1", "card1")?;
    vm.expect("Disk: nvme0 is an NVMe ")?;
    vm.expect("PCIe: slot 31: a card with 1 function is in")?;
    answer_prompt(vm, "#", IN_ITS_BAY)?;
    vm.expect_screen(&["bay 4", "slot on 1", "blinked 0 1 2", "dark 0 0 0"])?;

    answer_prompt(vm, "#", COPY)?;
    shows_within(vm, &["copy made 1"], 60)?;
    let said = vm.monitor_output("pcie_aer_inject_error bay1 DLP", 0)?;
    if !said.starts_with("OK id: bay1 ") {
        return Err(format!("QEMU's monitor, asked for an error of bay1, said: {}", said.trim()));
    }
    vm.expect("uncorrected fatal error: DLP")?;
    vm.expect("was reset after the fatal error, and what is behind it runs again")?;
    // The error is a critical alert, whose notification stays below the
    // prompt until a key is pressed.
    answer_within(vm, "#", COPIED, 180)?;
    shows_within(vm, &["same 6", "failed 0"], 60)?;

    answer_within(vm, "#", KEPT, 60)?;
    vm.expect_screen(&["remove 1", "file 1", "power 1", "still on 1"])?;
    vm.monitor("device_del card1")?;
    vm.expect("PCIe: slot 31: its button was pressed: its card is let go in 5 s")?;
    vm.expect("PCIe: slot 31: its card is not let go: nvme0n1 is in use")?;
    answer_within(vm, "#", LET_GO, 60)?;
    vm.expect("PCIe: slot 31: its card was let go and can be taken out")?;
    vm.expect_screen(&["said 1", "left 0"])?;

    put_in(vm, &image, "bay2", "card2")?;
    vm.expect("PCIe: slot 32: a card with 1 function is in")?;
    vm.expect("volumed: mounted the Btrfs filesystem of nvme0n1 at /volumes/nvme0n1")?;
    answer_within(vm, "#", MOVED, 60)?;
    shows_within(vm, &["bay 1", "files 7", "first empty 0"], 60)?;
    vm.monitor("device_del card2")?;
    vm.expect("PCIe: slot 32: its card was let go and can be taken out")?;
    answer_within(vm, "#", PRESSED, 60)?;
    vm.expect_screen(&["second empty 0"])?;

    answer_within(vm, "#", SATA, 60)?;
    vm.expect("Disk: sda: let go; it can be taken out")?;
    vm.expect_screen(&["port 2", "said 1", "left 0", "found New: sda.", "back bay-sata"])?;
    if vm.log().contains("Radix panic") {
        return Err("the kernel panicked".into());
    }
    Ok(())
}
