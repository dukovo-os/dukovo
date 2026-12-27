// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Atlas on a small machine with a folder of 100,000 files. The first boot
//! is desktop-start's, and its root then grows over the room of the disk.
//!
//! In the second boot alice goes to the folder in Atlas, and three seconds
//! later the letters she types find a file far down in it, which she gives
//! another name. The folder goes into the Trash as fast as one file, and
//! back. A folder of 20,000 files is deleted for good by `rm -r` in the
//! terminal and one like it by Atlas, which may take [`SLOWER`] percent of
//! that and what it takes to begin. The file service has done all this in the
//! memory that [`SERVICE_KIB`] says.

use super::super::*;
use super::atlas_files::{SHOWS, between, goes_to, held_to, keys, on_the_disk, opens_atlas, timed};
use super::desktop_start::{alice_has_a_desktop, prepare_untouched};
use super::desktop_windows::CARD_AND_TABLET;
use super::session_prompts::next_terminal;
use super::session_sign_in::powers_off;

/// The items of 140,000 files take 90 MB, and each is kept twice: the root
/// of an image has no room for them, so 512 MiB are after it.
const DISKS: &[Disk] = &[Disk {
    label: image::ROOT_LABEL,
    kib: 512 * 1024,
    ..btrfs_disk(Bus::Virtio, 512, ROOT_ROOM, root_checked)
}];

/// The test.
pub const CASE: Case = Case {
    name: "atlas-small",
    about: "Atlas with a folder of 100,000 files on 2 processors and 1 GiB (ADRs 1220, 1224): it shows within three seconds and typing finds a file in it, it goes into the Trash and back at once, 20,000 files are deleted for good nearly as fast as by rm -r, and docd stays small",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "",
    cpus: 2,
    memory: "1536M",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: CARD_AND_TABLET,
    script: grows,
    disks: DISKS,
    second: Some(SecondBoot { cmdline: "", before: nothing_between, script: works }),
};

/// How long a delete may take, in percent of `rm -r`, beside [`BEGINS`].
const SLOWER: u32 = 125;
const BEGINS: Duration = Duration::from_secs(2);

/// How long a folder of any size may still show after it was thrown away, on
/// a machine that emulates everything.
const TRASHED: Duration = Duration::from_secs(1);

/// The most memory docd may have at rest.
const SERVICE_KIB: u32 = 6 * 1024;

/// The first boot: the root's partition and then its Btrfs grow to the end of
/// the disk.
fn grows(vm: &mut Vm, case: &Case) -> Result<(), String> {
    prepare_untouched(vm, case)?;
    unlock(vm)?;
    answer_prompt(vm, "$", "clear; elevate rdisk --grow /devices/vda")?;
    vm.expect_screen(&["/devices/vda3 grows from 512 MiB to 1 GiB."])?;
    answer_prompt(vm, "$", "clear; elevate device resize max /system/settings")?;
    vm.expect_screen(&["Resized device id 1 of '/system/settings' to "])?;
    powers_off(vm)
}

fn works(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    let (alice, _) = alice_has_a_desktop(vm)?;
    next_terminal(vm, alice)?;
    vm.type_text(
        "makes() { mkdir $1; (cd $1; seq -f file-%06g.txt $2 | xargs touch); }; \
         makes many 100000; makes one 20000; makes two 20000; logger made $?\n",
    )?;
    vm.expect("alice: made 0")?;
    vm.type_text("logger begins; rm -r one; logger removed $?\n")?;
    let removed = between(vm, "alice: begins", "alice: removed 0")?;
    opens_atlas(vm, alice)?;

    goes_to(vm, "~/many")?;
    vm.type_text("file-077777")?;
    keys(vm, &["f2"])?;
    vm.type_text("found\n")?;
    let renamed = "[ -e many/found.txt ] && [ ! -e many/file-077777.txt ]";
    on_the_disk(vm, "renamed", renamed, "ls many | wc -l")?;
    vm.expect("100000")?;

    goes_to(vm, "~")?;
    vm.type_text("many")?;
    std::thread::sleep(SHOWS);
    let took = timed(vm, "thrown away", "[ ! -e many ]", &["delete"])?;
    held_to(took, TRASHED, "the way of 100,000 files into the Trash")?;
    keys(vm, &["ctrl-z"])?;
    on_the_disk(vm, "back", "[ -e many/found.txt ]", "true")?;

    vm.type_text("two")?;
    std::thread::sleep(SHOWS);
    // It asks with the safe answer first, so that Enter alone deletes
    // nothing.
    keys(vm, &["shift-delete", "tab"])?;
    let took = timed(vm, "deleted", "[ ! -e two ]", &["ret"])?;
    held_to(took, removed * SLOWER / 100 + BEGINS, "a delete of 20,000 files for good")?;

    let takes = "ps -o rss= -p $(pgrep -x docd)";
    on_the_disk(vm, "docd in KiB", &format!("[ $({takes}) -le {SERVICE_KIB} ]"), takes)?;
    powers_off(vm)
}
