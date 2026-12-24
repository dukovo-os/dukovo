// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A USB stick while a person is signed in (ADR 1209). The first boot sets
//! the machine up as desktop-start's does. In the second, alice signs in
//! and the stick, a FAT volume labelled HOLIDAY, is pulled out and plugged
//! in: volumed mounts it, lists it in drives.json and notifies. A program
//! of hers is refused the eject while her session is behind. While the
//! shell in her terminal has a file of the volume open, the eject names the
//! terminal; once it is closed the stick is ejected, and both are told in
//! notifications. Pulled out in the middle of a copy, she is told that what
//! was written may be lost.

use super::super::*;
use super::desktop_quick::{answers, power_off, refused_behind};
use super::desktop_start::{alice_has_a_desktop, boot_untouched};
use super::desktop_windows::CARD_AND_TABLET;
use super::session_prompts::terminal;

/// Dukovo's root, as session-sign-in has it, and the stick.
const USB_DISKS: &[Disk] = &[
    Disk { label: image::ROOT_LABEL, ..btrfs_disk(Bus::Virtio, 512, ROOT, root_checked) },
    fat_disk(32 * 1024, 16, "HOLIDAY", Table::None, Bus::Usb("2")),
];

/// The test.
pub const CASE: Case = Case {
    name: "desktop-usb",
    about: "a USB stick while alice is signed in (ADR 1209): plugged in it is mounted, listed in drives.json and notified; the eject is refused while her session is behind, names the terminal while its shell has a file of the volume open, and else makes it safe to pull out, each told in a notification; plugged in again at once it is mounted again; pulled out in a copy it says that some may be lost",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "lockdep",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: CARD_AND_TABLET,
    script: boot_untouched,
    disks: USB_DISKS,
    second: Some(SecondBoot { cmdline: "lockdep", before: nothing_between, script: stick }),
};

/// Waits until a notification of alice's has `title`.
fn told(vm: &mut Vm, tag: &str, title: &str) -> Result<(), String> {
    vm.type_text(&format!(
        "until notifications | grep -q '{title}'; do sleep 1; done; logger {tag} told\n"
    ))?;
    vm.expect(&format!("alice: {tag} told"))
}

/// Pulls the stick `id` out, which is mounted.
pub(super) fn pulled(vm: &mut Vm, id: &str) -> Result<(), String> {
    vm.monitor(&format!("device_del {id}"))?;
    vm.expect(" is gone; unmounted /volumes/")
}

/// Plugs the stick in as `id`.
pub(super) fn plugged(vm: &mut Vm, case: &Case, id: &str) -> Result<(), String> {
    let file = vm.dir().join(format!("{}-disk1.img", case.name));
    vm.add_disk_file(id, &file)?;
    vm.monitor(&format!("device_add usb-storage,drive={id},bus=xhci.0,port=2,id={id}"))?;
    vm.expect(" at /volumes/HOLIDAY")
}

fn stick(vm: &mut Vm, case: &Case) -> Result<(), String> {
    let (alice, _) = alice_has_a_desktop(vm)?;
    terminal(vm, alice)?;

    // Out and in again, so that it comes after volumed's start.
    pulled(vm, "stick1")?;
    plugged(vm, case, "again")?;
    told(vm, "ready", "HOLIDAY is ready")?;
    vm.type_text("logger list $(grep -o '\"name\":\"[A-Z]*\"' /system/live/disk/drives.json)\n")?;
    vm.expect("alice: list \"name\":\"HOLIDAY\"")?;

    refused_behind(vm, alice, "eject HOLIDAY")?;

    // What is on it is hers to change, as she is at the screen it was
    // plugged in at.
    vm.type_text(
        "touch /volumes/HOLIDAY/note; exec 9< /volumes/HOLIDAY/note; logger opened $?\n",
    )?;
    vm.expect("alice: opened 0")?;
    answers(vm, "busy", "eject HOLIDAY", "no Terminal still uses HOLIDAY.")?;
    told(vm, "still", "Terminal still uses HOLIDAY")?;
    vm.type_text("exec 9<&-\n")?;
    answers(vm, "out", "eject HOLIDAY", "ok HOLIDAY can be pulled out.")?;
    told(vm, "safe", "HOLIDAY can be pulled out")?;

    // In again at once, under the name it had: it is told from the one that
    // was ejected by its number alone.
    vm.monitor("device_del again")?;
    plugged(vm, case, "third")?;
    vm.type_text(
        "dd if=/devices/zero of=/volumes/HOLIDAY/cut bs=1M count=4; logger copied $?\n",
    )?;
    vm.expect("alice: copied 0")?;
    pulled(vm, "third")?;
    told(vm, "cut", "HOLIDAY was pulled out too soon")?;
    power_off(vm)
}
