// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What Atlas shows and takes out of the insides of files (ADR 1229), and
//! what a file was before (ADR 1233), with the real file-worker(8) in its
//! walls behind it. The first boot sets the machine up as desktop-start's
//! does.
//!
//! In the second boot alice has a folder with the system's wallpapers and a
//! text. Once Atlas shows it, docd keeps a small picture of each wallpaper,
//! where nobody else may look. Each of the two workers that wait for the next
//! files holds no more than its thread, its memory, random numbers and the
//! socket to docd: no folder, no network and no way to start a program.
//!
//! The text opens in the preview, and a copy of what it shows is what is in
//! the file. The folder is packed into a ZIP file with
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
    about: "the insides of files in Atlas (ADR 1229): docd keeps a small picture of each of the system's wallpapers for alice alone, as file-worker made them, and the two workers that wait hold their thread, their memory, random numbers and one socket each and nothing else; the preview shows what is in a text; a folder packed with the sheet and unpacked from the menu is the same; a changed text's version from the last snapshot is put back; the Super menu finds a file by a word in it, and opens it",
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
    let pictures = format!("[ $(ls {KEPT} | wc -l) -ge $(ls {FOLDER}/*.svg | wc -l) ]");
    looks_at_the_walls(vm, &pictures)?;
    opens_atlas(vm, alice)?;

    goes_to(vm, FOLDER)?;
    vm.expect("alice: 2 wait and hold 2, 2 of them sockets")?;
    on_the_disk(vm, "kept", &pictures, &format!("stat -c '%a %U' {KEPT}"))?;
    vm.expect("700 alice")?;

    asked_for(vm, "preview", TEXT)?;
    is_read(vm)?;
    packs(vm)?;
    puts_back(vm)?;
    is_found(vm)?;
    powers_off(vm)
}

/// Has the shell say what the workers that wait can reach, which is docd
/// alone, once `pictures` holds. It waits for that behind the terminal, since
/// a worker with nothing to do ends before a person could ask.
fn looks_at_the_walls(vm: &mut Vm, pictures: &str) -> Result<(), String> {
    vm.type_text(&format!(
        "(until {pictures}; do sleep 1; done 2>/devices/null; sleep 2; \
         logger \"$(pgrep -c file-worker) wait and hold $({HOLDS} | wc -l), \
         $({HOLDS} | grep -c -i sock) of them sockets\") &\n"
    ))
}

/// Has Atlas do `what` with the file at `path`, in a window of its own that
/// comes up over the terminal.
fn asked_for(vm: &mut Vm, what: &str, path: &str) -> Result<(), String> {
    to_the_terminal(vm)?;
    asks_for(vm, what, path)
}

/// The same with the terminal in front, whose button on the taskbar would put
/// it away.
fn asks_for(vm: &mut Vm, what: &str, path: &str) -> Result<(), String> {
    comes_up(vm, |vm| vm.type_text(&format!("clear; atlas 'atlas://do/{what}?{path}'\n")))
}

/// The preview shows the text: what is copied there is what the file holds.
/// The preview closes, and the terminal is in front.
fn is_read(vm: &mut Vm) -> Result<(), String> {
    keys(vm, &["tab", "ctrl-a", "ctrl-c", "esc"])?;
    vm.type_text("cat >seen\n")?;
    keys(vm, &["ctrl-shift-v", "ctrl-d"])?;
    vm.type_text(&format!("cmp seen {TEXT}; logger seen $?\n"))?;
    vm.expect("alice: seen 0")
}

/// Packs the folder with what the sheet suggests, and unpacks the archive
/// beside it.
fn packs(vm: &mut Vm) -> Result<(), String> {
    asks_for(vm, "compress", FOLDER)?;
    vm.press(&["ret"])?;
    to_the_terminal(vm)?;
    vm.type_text("until [ -f w/in.zip ]; do sleep 1; done; logger packed\n")?;
    vm.expect("alice: packed")?;

    // The window of the sheet was used before the terminal.
    keys(vm, &["alt-tab"])?;
    goes_to(vm, "/users/alice/w")?;
    vm.type_text("in.zip")?;
    // The first line of its menu.
    keys(vm, &["shift-f10"])?;
    vm.press(&["ret"])?;
    on_the_disk(vm, "unpacked", "diff -r w/in 'w/in (2)'", "ls w")
}

/// The text is another one now, and the page with its versions puts back what it was.
fn puts_back(vm: &mut Vm) -> Result<(), String> {
    to_the_terminal(vm)?;
    vm.type_text(&format!("echo nothing lands >{TEXT}; logger changed $?\n"))?;
    vm.expect("alice: changed 0")?;
    asks_for(vm, "previous-versions", TEXT)?;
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
