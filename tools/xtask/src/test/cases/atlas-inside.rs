// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What Atlas shows and takes out of the insides of files (ADR 1229), and
//! what a file was before (ADR 1233), with the real file-worker(8) in its
//! walls behind it. The first boot sets the machine up as desktop-start's
//! does.
//!
//! In the second boot alice has a folder with the system's wallpapers and a
//! text. Once Atlas shows it, docd keeps a small picture of each wallpaper,
//! where nobody else may look. The worker that waits for the next file holds
//! no more than its thread, its memory, random numbers and the socket to
//! docd: no folder, no network and no way to start a program.
//!
//! The text opens in the preview. The folder is packed into a ZIP file with
//! the sheet and unpacked again from the menu, and both folders have the
//! same in them. The text is changed after a snapshot was made, and the page
//! with its versions puts back the one from before. Last, a search in the
//! Super menu finds the text by a word that is in it alone, and Enter opens
//! it.

use super::super::*;
use super::atlas_files::{comes_up, goes_to, keys, on_the_disk, opens_atlas, to_the_terminal};
use super::desktop_start::{alice_has_a_desktop, prepare_untouched};
use super::desktop_windows::CARD_AND_TABLET;
use super::help_session::as_root;
use super::session_prompts::next_terminal;
use super::session_sign_in::powers_off;

const DISKS: &[Disk] =
    &[Disk { label: image::ROOT_LABEL, ..btrfs_disk(Bus::Virtio, 512, ROOT, root_checked) }];

/// The test.
pub const CASE: Case = Case {
    name: "atlas-inside",
    about: "the insides of files in Atlas (ADR 1229): docd keeps a small picture of each of the system's wallpapers for alice alone, as file-worker made them, and the worker that waits holds its thread, its memory, random numbers and one socket and nothing else; the preview opens; a folder packed with the sheet and unpacked from the menu is the same; a changed text's version from the last snapshot is put back; the Super menu finds a file by a word in it, and opens it",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "lockdep",
    cpus: 2,
    memory: "1G",
    reboot: true,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: CARD_AND_TABLET,
    script: set_up,
    disks: DISKS,
    second: Some(SecondBoot { cmdline: "lockdep", before: nothing_between, script: looks_inside }),
};

/// The folder that is looked into, and the text in it.
const FOLDER: &str = "/users/alice/w/in";
const TEXT: &str = "/users/alice/w/in/plan.txt";

/// Where docd keeps alice's small pictures.
const KEPT: &str = "/system/state/files/1000/pictures";

/// What a waiting worker holds, without its own thread, memory and random
/// numbers, for the shell: only a socket.
const HOLDS: &str = "lsof -c file-worker | tail -n +2 | grep -Evw 'thd|spc|rnd|cwd'";

fn set_up(vm: &mut Vm, case: &Case) -> Result<(), String> {
    prepare_untouched(vm, case)?;
    powers_off(vm)
}

fn looks_inside(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    let (alice, _) = alice_has_a_desktop(vm)?;
    next_terminal(vm, alice)?;
    vm.type_text(&format!(
        "mkdir -p {FOLDER}; cp /{}/*.svg {FOLDER}; echo the zeppelin lands >{TEXT}; \
         cp {TEXT} before; {}; logger made $?\n",
        userspace::WALLPAPERS_DIR,
        as_root("snap create --name before /users")
    ))?;
    vm.expect("alice: made 0")?;
    opens_atlas(vm, alice)?;

    goes_to(vm, FOLDER)?;
    let pictures = format!("[ $(ls {KEPT} | wc -l) -ge $(ls {FOLDER}/*.svg | wc -l) ]");
    on_the_disk(vm, "kept", &pictures, &format!("stat -c '%a %U' {KEPT}"))?;
    vm.expect("700 alice")?;
    has_its_walls(vm)?;

    asked_for(vm, "preview", TEXT)?;
    keys(vm, &["esc"])?;
    packs(vm)?;
    puts_back(vm)?;
    is_found(vm)?;
    powers_off(vm)
}

/// The worker that waits for a file can reach nothing but docd.
fn has_its_walls(vm: &mut Vm) -> Result<(), String> {
    to_the_terminal(vm)?;
    vm.type_text(&format!(
        "{HOLDS}; logger \"$(pgrep -c file-worker) wait and hold $({HOLDS} | wc -l), \
         $({HOLDS} | grep -c -i sock) of them sockets\"\n"
    ))?;
    vm.expect("alice: 1 wait and hold 1, 1 of them sockets")
}

/// Has Atlas do `what` with the file at `path`, in a window of its own that
/// comes up over the terminal.
fn asked_for(vm: &mut Vm, what: &str, path: &str) -> Result<(), String> {
    to_the_terminal(vm)?;
    comes_up(vm, |vm| vm.type_text(&format!("clear; atlas 'atlas://do/{what}?{path}'\n")))
}

/// Packs the folder with what the sheet suggests, and unpacks the archive
/// beside it.
fn packs(vm: &mut Vm) -> Result<(), String> {
    asked_for(vm, "compress", FOLDER)?;
    vm.press(&["ret"])?;
    to_the_terminal(vm)?;
    vm.type_text("until [ -f w/in.zip ]; do sleep 1; done; logger packed\n")?;
    vm.expect("alice: packed")?;

    // Atlas is the window that was used before the terminal.
    keys(vm, &["meta_l-1"])?;
    goes_to(vm, "/users/alice/w")?;
    vm.type_text("in.zip")?;
    // The first line of its menu.
    keys(vm, &["shift-f10"])?;
    vm.press(&["ret"])?;
    on_the_disk(vm, "unpacked", "diff -r w/in 'w/in (2)'", "ls w")
}

/// The text is another one now, and its page puts back what it was.
fn puts_back(vm: &mut Vm) -> Result<(), String> {
    to_the_terminal(vm)?;
    vm.type_text(&format!("echo nothing lands >{TEXT}; logger changed $?\n"))?;
    vm.expect("alice: changed 0")?;
    asked_for(vm, "earlier-versions", TEXT)?;
    // From the page's tab past the list, with the last version chosen, to
    // its first button.
    keys(vm, &["tab", "tab", "ret"])?;
    to_the_terminal(vm)?;
    vm.type_text(&format!("until cmp {TEXT} before; do sleep 1; done; logger as before\n"))?;
    vm.expect("alice: as before")
}

/// The word is in the text and in no name.
fn is_found(vm: &mut Vm) -> Result<(), String> {
    vm.type_text(&format!(
        "until search zeppelin | grep -q {TEXT}; do sleep 1; done; logger indexed\n"
    ))?;
    vm.expect("alice: indexed")?;
    keys(vm, &["meta_l"])?;
    vm.type_text("zeppelin")?;
    std::thread::sleep(Duration::from_secs(3));
    comes_up(vm, |vm| vm.press(&["ret"]))
}
