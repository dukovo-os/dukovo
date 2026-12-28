// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A USB stick while a person is signed in (ADR 1209). The first boot sets
//! the machine up as desktop-start's does. In the second, alice signs in
//! and the stick, a FAT volume labelled HOLIDAY, is pulled out and plugged
//! in: volumed mounts it, lists it in drives.json and notifies. A program
//! of hers is refused the eject while her session is behind. What she
//! syncs in her terminal is on the stick when the command ends. While the
//! shell in her terminal has a file of the volume open, the eject names the
//! terminal; once it is closed the stick is ejected, and both are told in
//! notifications. In again at once it is
//! mounted again. Given two volumes, the eject of one takes the other along.
//! Pulled out in the middle of a copy, she is told that what was written may
//! be lost.

use std::process::Command;

use super::super::*;
use super::desktop_quick::{answers, power_off, refused_behind};
use super::desktop_start::{alice_has_a_desktop, boot_untouched};
use super::desktop_windows::CARD_AND_TABLET;
use super::help_session::as_root;
use super::session_prompts::terminal;

/// Dukovo's root, as session-sign-in has it, and the stick.
const USB_DISKS: &[Disk] = &[
    Disk { label: image::ROOT_LABEL, ..btrfs_disk(Bus::Virtio, 512, ROOT, root_checked) },
    Disk {
        check: stick_checked,
        ..fat_disk(32 * 1024, 16, "HOLIDAY", Table::None, Bus::Usb("2"))
    },
];

/// The test.
pub const CASE: Case = Case {
    name: "desktop-usb",
    about: "a USB stick while alice is signed in (ADR 1209): plugged in it is mounted, listed in drives.json and notified; the eject is refused while her session is behind; what she syncs in her terminal is on the stick when the command ends; the eject names the terminal while its shell has a file of the volume open, and else makes it safe to pull out, each told in a notification; plugged in again at once it is mounted again; with two volumes on it the eject of one takes both out; pulled out in a copy it says that some may be lost",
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

/// The table of a stick with two volumes.
const TWO: &str = r#"{"table": "gpt", "partitions": [{"type": "windows-data", "size": "8MiB"}, {"type": "windows-data", "size": "rest"}]}"#;

/// What the kernel says of [`TWO`].
const HAS_TWO: &str = "a GPT with 2 partitions";

/// Checks the stick on the host after each boot: the FAT volume it comes
/// with, or its table once it has two volumes. These are not looked at, as
/// what the copy wrote until the stick was pulled out may be lost.
fn stick_checked(disk: &DiskImage, log: &str) -> Result<(), String> {
    if !log.contains(HAS_TWO) {
        return fsck(disk, log);
    }
    let said = host_tool(Command::new(fat_tool("sgdisk")).arg("-v").arg(&disk.path))?;
    let said = String::from_utf8_lossy(&said);
    if !said.contains("No problems found") {
        return Err(format!("sgdisk -v found problems in the stick's table:\n{said}"));
    }
    Ok(())
}

/// How long volumed may take to see that a stick is out.
const SEEN: Duration = Duration::from_secs(3);

/// Waits until a notification of alice's has `words`.
fn told(vm: &mut Vm, tag: &str, words: &str) -> Result<(), String> {
    vm.type_text(&format!(
        "until notifications | grep -q '{words}'; do sleep 1; done; logger {tag} told\n"
    ))?;
    vm.expect(&format!("alice: {tag} told"))
}

/// Pulls the stick `id` out, which is mounted.
pub(super) fn pulled(vm: &mut Vm, id: &str) -> Result<(), String> {
    vm.monitor(&format!("device_del {id}"))?;
    vm.expect(" is gone; unmounted /volumes/")
}

/// Pulls the ejected stick `id` out. Nobody is told of it: it was unmounted
/// before. volumed sees it a second later, and a stick that is back by then
/// is no new one.
fn out(vm: &mut Vm, id: &str) -> Result<(), String> {
    vm.monitor(&format!("device_del {id}"))?;
    vm.expect("is gone with its USB device")?;
    std::thread::sleep(SEEN);
    Ok(())
}

/// Plugs the stick in as `id`, whose volume `name` is then mounted.
pub(super) fn plugged(vm: &mut Vm, case: &Case, id: &str, name: &str) -> Result<(), String> {
    let file = vm.dir().join(format!("{}-disk1.img", case.name));
    vm.add_disk_file(id, &file)?;
    vm.monitor(&format!("device_add usb-storage,drive={id},bus=xhci.0,port=2,id={id}"))?;
    vm.expect(&format!(" at /volumes/{name}"))
}

/// Has alice write a file of the stick anew and ask for it to be written
/// out, in each of the ways there are, and reads it from the stick on the
/// host at once. In several rounds, as the kernel writes everything out by
/// itself every five seconds, which may come first once.
fn synced(vm: &mut Vm, case: &Case) -> Result<(), String> {
    const ASKS: [&str; 6] = [
        "sync",
        "sync $kept",
        "sync -f $kept",
        "sync -d $kept",
        "dd if=/devices/null of=$kept conv=notrunc,fsync",
        "sync",
    ];
    let image = vm.dir().join(format!("{}-disk1.img", case.name));
    vm.type_text("kept=/volumes/HOLIDAY/kept\n")?;
    for (round, ask) in ASKS.into_iter().enumerate() {
        vm.type_text(&format!("echo round {round} > $kept; {ask}; logger synced {round} $?\n"))?;
        vm.expect(&format!("alice: synced {round} 0"))?;
        let held = host_tool(Command::new("mtype").arg("-i").arg(&image).arg("::/kept"))
            .map_err(|err| format!("after `{ask}` the file is not on the stick: {err}"))?;
        if held != format!("round {round}\n").as_bytes() {
            return Err(format!("after `{ask}` the stick holds what the file said before"));
        }
    }
    Ok(())
}

/// Has root run `command` from the shell that has the keyboard, and logs
/// `tag`.
fn root_does(vm: &mut Vm, tag: &str, command: &str) -> Result<(), String> {
    vm.type_text(&format!("{}; logger {tag} $?\n", as_root(command)))?;
    vm.expect(&format!("alice: {tag} 0"))
}

fn stick(vm: &mut Vm, case: &Case) -> Result<(), String> {
    let (alice, _) = alice_has_a_desktop(vm)?;
    terminal(vm, alice)?;

    // Out and in again, so that it comes after volumed's start.
    pulled(vm, "stick1")?;
    plugged(vm, case, "again", "HOLIDAY")?;
    told(vm, "ready", "HOLIDAY is ready")?;
    // The stick is hers, so volumed may not list it, and yet says its room.
    told(vm, "room", "MB free of 3[0-9.]* MB")?;
    vm.type_text("logger list $(grep -o '\"name\":\"[A-Z]*\"' /system/live/disk/drives.json)\n")?;
    vm.expect("alice: list \"name\":\"HOLIDAY\"")?;

    refused_behind(vm, alice, "eject HOLIDAY")?;
    synced(vm, case)?;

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
    plugged(vm, case, "third", "HOLIDAY")?;
    vm.type_text("on=$(sed -n 's, /volumes/HOLIDAY .*,,p' /processes/mounts)\n")?;
    answers(vm, "gone", "eject HOLIDAY", "ok HOLIDAY can be pulled out.")?;

    // Ejected, it is left alone, and made anew with two volumes.
    vm.type_text(&format!("echo '{TWO}' > two.json\n"))?;
    root_does(vm, "split", "rdisk --script two.json $on")?;
    root_does(vm, "photos", "mkfs-exfat -q -L PHOTOS ${on}1")?;
    root_does(vm, "music", "mkfs-exfat -q -L MUSIC ${on}2")?;
    out(vm, "third")?;
    plugged(vm, case, "fourth", "MUSIC")?;
    vm.type_text("ls -d /volumes/PHOTOS /volumes/MUSIC; logger both $?\n")?;
    vm.expect("alice: both 0")?;
    answers(vm, "two", "eject PHOTOS", "ok PHOTOS can be pulled out.")?;
    vm.type_text("grep -e PHOTOS -e MUSIC /processes/mounts; logger none $?\n")?;
    vm.expect("alice: none 1")?;
    told(vm, "along", "MUSIC on the same disk was ejected too")?;

    out(vm, "fourth")?;
    plugged(vm, case, "fifth", "MUSIC")?;
    vm.type_text("dd if=/devices/zero of=/volumes/MUSIC/cut bs=1M count=4; logger copied $?\n")?;
    vm.expect("alice: copied 0")?;
    pulled(vm, "fifth")?;
    told(vm, "cut", "MUSIC was pulled out too soon")?;
    power_off(vm)
}
