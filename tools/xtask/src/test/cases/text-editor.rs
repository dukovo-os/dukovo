// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Text editor on a desktop. The first boot sets the machine up as
//! desktop-start's does.
//!
//! In the second boot alice starts it in her terminal as Git does, to be
//! waited for, at the second line of a file. She types there, saves and closes
//! the window, and only then does her shell go on. The file has her words and
//! the line endings it had.
//!
//! Then `open` gives a text to the editor, which is what opens text where
//! nobody chose, and she names a file that is not there, which her first save
//! makes. An editor that runs takes both files in the one process it has.
//!
//! Last she writes a line into a settings file of the system's and saves it:
//! the editor is a program of the system's and no app in a sandbox, and its
//! save is an administrator's too, in the trusted prompt (ADR 1351).
//!
//! Not checked here: what the windows look like and what each command does,
//! which the editor's own tests and pictures have, and what AI clients may do,
//! whose way to an app is the test dukui-actions'.

use super::super::*;
use super::atlas_files::{comes_up, keys, on_the_disk};
use super::desktop_start::{alice_has_a_desktop, prepare_untouched};
use super::desktop_windows::CARD_AND_TABLET;
use super::session_prompts::next_terminal;
use super::session_sign_in::{ALICE_PASSWORD, powers_off};

/// The test.
pub const CASE: Case = Case {
    name: "text-editor",
    about: "the Text editor on a desktop: started in a terminal with --wait and --line it shows the line, saves what is typed there with the file's line endings kept, and the shell goes on when its window is closed; open(1) gives it a text; a file that is not there is made by its first save; a settings file of the system's is saved by alice's password in the trusted prompt, with its owner and rights; and one process has all its windows",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "lockdep",
    cpus: 2,
    // The desktop and the editor beside the prompt with its password check.
    memory: "2G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: CARD_AND_TABLET,
    script: set_up,
    disks: &[Disk { label: image::ROOT_LABEL, ..btrfs_disk(Bus::Virtio, 512, ROOT, root_checked) }],
    second: Some(SecondBoot { cmdline: "lockdep", before: nothing_between, script: writes }),
};

fn set_up(vm: &mut Vm, case: &Case) -> Result<(), String> {
    prepare_untouched(vm, case)?;
    powers_off(vm)
}

fn writes(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    let (alice, _) = alice_has_a_desktop(vm)?;
    next_terminal(vm, alice)?;
    waits_as_for_git(vm)?;
    opens_what_open_gives(vm)?;
    begins_a_file(vm)?;
    saves_a_system_file(vm, alice)?;
    powers_off(vm)
}

/// The shell goes on when the window is closed, and the file is as she saved
/// it.
fn waits_as_for_git(vm: &mut Vm) -> Result<(), String> {
    comes_up(vm, |vm| {
        vm.type_text(
            "printf 'one\\r\\ntwo\\r\\n' > list.ini; clear; text-editor --wait --line 2 \
             list.ini; logger \"waited: $?\"\n",
        )
    })?;
    vm.type_text("more ")?;
    keys(vm, &["ctrl-s"])?;
    let waited = "alice: waited: ";
    if vm.log().contains(waited) {
        return Err("--wait ended while the file's window was open".into());
    }
    vm.press(&["ctrl-w"])?;
    vm.expect(&format!("{waited}0"))?;
    vm.type_text(
        "printf 'one\\r\\nmore two\\r\\n' | cmp - list.ini && logger the line endings stayed\n",
    )?;
    vm.expect("alice: the line endings stayed")
}

/// Nobody chose what opens text, so the editor does.
fn opens_what_open_gives(vm: &mut Vm) -> Result<(), String> {
    comes_up(vm, |vm| vm.type_text("printf 'a note' > note.txt; clear; open note.txt\n"))?;
    vm.type_text("This is ")?;
    keys(vm, &["ctrl-s"])?;
    on_the_disk(vm, "saved the note", "grep -q '^This is a note$' note.txt", "true")
}

/// The first save makes the file, in the process that has the note.
fn begins_a_file(vm: &mut Vm) -> Result<(), String> {
    keys(vm, &["alt-tab"])?;
    vm.type_text("clear; text-editor begun.txt; logger \"handed on: $?\"\n")?;
    vm.expect("alice: handed on: 0")?;
    std::thread::sleep(super::atlas_files::SHOWS);
    vm.type_text("begun")?;
    keys(vm, &["ctrl-s"])?;
    on_the_disk(vm, "made the file", "grep -q '^begun$' begun.txt", "pgrep -xc text-editor")?;
    vm.expect("1")
}

/// The editor names the file by its path, and docd has an administrator asked.
fn saves_a_system_file(vm: &mut Vm, alice: u64) -> Result<(), String> {
    const FILE: &str = "/system/settings/ssh/sshd_config";
    let rights = format!("stat -c '%U:%G %a' {FILE}");
    keys(vm, &["alt-tab"])?;
    vm.type_text(&format!(
        "clear; {rights} >rights; text-editor {FILE}; logger \"handed on again: $?\"\n"
    ))?;
    vm.expect("alice: handed on again: 0")?;
    std::thread::sleep(super::atlas_files::SHOWS);
    vm.type_text("# By alice.\n")?;
    picture(vm, "02-before")?;
    vm.press(&["ctrl-s"])?;
    vm.expect(&format!("sessiond: the screens show the prompt of session {alice}"))?;
    std::thread::sleep(super::atlas_files::SHOWS);
    picture(vm, "02-asks")?;
    vm.type_text(&format!("{ALICE_PASSWORD}\n"))?;
    vm.expect_ahead(&format!("sessiond: session {alice} is in front"))?;
    std::thread::sleep(super::atlas_files::SHOWS);
    picture(vm, "02-saved")?;
    let written = format!("head -1 {FILE} | grep -q '^# By alice.$'");
    on_the_disk(vm, "saved the system's", &written, &format!("{rights} | cmp - rights && echo same"))?;
    vm.expect("same")
}

fn picture(vm: &Vm, name: &str) -> Result<(), String> {
    let folder = std::env::current_dir().map_err(|err| err.to_string())?.join("out/tour-text");
    std::fs::create_dir_all(&folder).map_err(|err| err.to_string())?;
    vm.keep_screen(&folder.join(format!("{name}.ppm")))
}
