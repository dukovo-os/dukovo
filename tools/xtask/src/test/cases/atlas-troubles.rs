// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What goes wrong in the middle of a copy in Atlas, and that nothing is
//! lost by it (ADRs 1220 and 1224). The machine and the first boot are
//! atlas-files', with two large files.
//!
//! In the second boot the stick is pulled out while the first file is copied
//! to it, and Atlas shows its folder. Plugged in again, the copy goes on
//! without a word from alice, leaves no half of a file, and Atlas, still in
//! that folder, makes a new one there. Then the file service is killed in
//! the middle of the second copy: authd starts it again, the desktop says
//! what was cut off, and it goes on from the window with the work.

use super::super::*;
use super::atlas_files::{
    SHOWS, STICK, at_full_speed, copies_slowly, goes_on, is_whole, keys, on_the_disk,
    on_the_disk_beside_work, opens_atlas, to_the_terminal, writes_large,
};
use super::desktop_start::{alice_has_a_desktop, prepare_untouched};
use super::desktop_usb::{plugged, pulled};
use super::desktop_windows::CARD_AND_TABLET;
use super::session_prompts::next_terminal;
use super::session_sign_in::powers_off;

/// The disks of atlas-files, the first with room after its root.
const DISKS: &[Disk] = &[
    Disk {
        label: image::ROOT_LABEL,
        kib: 512 * 1024,
        ..btrfs_disk(Bus::Virtio, 512, ROOT_ROOM, root_checked)
    },
    fat_disk(256 * 1024, 32, STICK, Table::None, Bus::Usb("2")),
];

/// The test.
pub const CASE: Case = Case {
    name: "atlas-troubles",
    about: "what goes wrong in the middle of a copy in Atlas (ADRs 1220, 1224): a stick that is pulled out and plugged in again gets the whole file without a word, and Atlas goes on in its folder; when the file service is killed it is started again, the desktop says that the copy was cut off, and it goes on to its end",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "lockdep",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: CARD_AND_TABLET,
    script: set_up,
    disks: DISKS,
    second: Some(SecondBoot { cmdline: "lockdep", before: nothing_between, script: troubles }),
};

/// How long the first copy runs before the stick is pulled out.
const BEFORE_IT_GOES: Duration = Duration::from_secs(8);

fn set_up(vm: &mut Vm, case: &Case) -> Result<(), String> {
    prepare_untouched(vm, case)?;
    unlock(vm)?;
    answer_prompt(vm, "$", "clear; elevate rdisk --grow /devices/vda")?;
    vm.expect_screen(&["/devices/vda3 grows from 512 MiB to 1 GiB."])?;
    answer_prompt(vm, "$", "clear; elevate device resize max /system/settings")?;
    vm.expect_screen(&["Resized device id 1 of '/system/settings' to "])?;
    writes_large(vm, "one")?;
    writes_large(vm, "two")?;
    powers_off(vm)
}

fn troubles(vm: &mut Vm, case: &Case) -> Result<(), String> {
    let (alice, _) = alice_has_a_desktop(vm)?;
    next_terminal(vm, alice)?;
    opens_atlas(vm, alice)?;
    without_its_stick(vm, case)?;
    without_its_service(vm)?;
    powers_off(vm)
}

/// The stick is pulled out in the middle of a copy.
fn without_its_stick(vm: &mut Vm, case: &Case) -> Result<(), String> {
    copies_slowly(vm, "one", "stick1")?;
    std::thread::sleep(BEFORE_IT_GOES);
    pulled(vm, "stick1")?;
    let told = format!("notifications | grep -q '{STICK} was pulled out too soon'");
    on_the_disk_beside_work(vm, "told", &told, "true")?;
    plugged(vm, case, "again", STICK)?;
    let halves = format!("ls -A /volumes/{STICK} | grep -c part");
    on_the_disk_beside_work(vm, "whole, and halves", &is_whole("one"), &halves)?;
    vm.expect("0")?;

    // Atlas is still in the folder that went away.
    keys(vm, &["ctrl-shift-n"])?;
    vm.type_text("After it\n")?;
    on_the_disk(vm, "new", &format!("[ -d '/volumes/{STICK}/After it' ]"), "true")
}

/// The file service is killed in the middle of a copy that it has a record
/// of, which it has after 5 seconds.
fn without_its_service(vm: &mut Vm) -> Result<(), String> {
    vm.press(&["alt-tab"])?;
    std::thread::sleep(SHOWS);
    vm.type_text(&format!(
        "(until ls -A /volumes/{STICK} | grep -q part; do sleep 1; done; sleep 8; \
         pkill -9 -x docd; logger \"docd is killed: $?\") &\n"
    ))?;
    vm.press(&["alt-tab"])?;
    std::thread::sleep(SHOWS);
    copies_slowly(vm, "two", "again")?;
    vm.expect("alice: docd is killed: 0")?;
    at_full_speed(vm, "again")?;
    to_the_terminal(vm)?;
    goes_on(vm, "two")
}
