// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the desktop makes of an app that runs from its developer's folder
//! (ADR 1244). In the first boot, which sets the machine up as
//! desktop-start's does, alice installs Rubble Rebound, one of the
//! catalog's games, unpacks the same bundle into a folder and signs that
//! with her own developer key.
//!
//! In the second boot the kernel flags *speech* and *reader-log* have the
//! desktop's screen reader speak and log each thing it says, so that the
//! test reads the words that the desktop shows. Alice starts the terminal
//! and runs the folder from it with bundle develop. The window server puts
//! *(developing)* behind the title that the game gives its window, and so
//! does the taskbar behind the name of its button.
//!
//! The Super menu finds the page *For developers* of Settings by the words
//! *developer mode*. The page has the app, which Settings has from
//! bundle(1).
//!
//! The menu of the app's button has the line that removes it. The dialog
//! asks, Enter says yes, the game's window closes and bundled takes the app
//! and its data away. The folder and the installed game are there still.
//!
//! What the mark on the icon, the menu, the dialog and the page look like
//! is their own tests', which compare each with its picture.

use super::super::*;
use super::desktop_games::{DISKS, MACHINE, VOLUME, rubble_menu, said, shown};
use super::desktop_start::{PANEL_SHOWS, alice_has_a_desktop, prepare_untouched, start};
use super::desktop_terminal::window_shows;
use super::desktop_windows::point;
use super::session_prompts::shell_is_hers;
use super::session_sign_in::powers_off;

/// The test.
pub const CASE: Case = Case {
    name: "sdk-mark",
    about: "an app that runs from its developer's folder on the desktop (ADR 1244), read by the words of the screen reader: a game that alice unpacked and signed with her own key runs from its folder beside the installed one, its window's title and its button on the taskbar have (developing) behind the name, the page For developers of Settings, which the Super menu finds by the words developer mode, has it, and the line of its menu that removes it asks, closes its window and has bundled take the app and its data away, while the folder and the installed game stay",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "lockdep",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: MACHINE,
    script: set_up,
    disks: DISKS,
    second: Some(SecondBoot {
        cmdline: "lockdep speech reader-log",
        before: nothing_between,
        script: developed,
    }),
};

/// The game's bundle, its name, and its name as an app in the making.
const GAME: &str = "org.dukovo.rubble";
const TITLE: &str = "Rubble Rebound";
const NAME: &str = "Rubble Rebound (developing)";

/// The most presses of a key that moves the keyboard on to something in a
/// window, a menu or the taskbar: more than any of them has places for it,
/// and time enough for a page that is still asking bundle(1).
const PRESSES_MOST: usize = 60;

/// Where the pointer rests: at the screen's top right, over no window and
/// nothing that has a tip for the reader to say.
const REST: (i32, i32) = (1018, 4);

fn set_up(vm: &mut Vm, case: &Case) -> Result<(), String> {
    prepare_untouched(vm, case)?;
    vm.expect_anywhere(&format!("spark: mounted the FAT filesystem of vdb at {VOLUME}"))?;
    let file = format!("{VOLUME}/{GAME}-1.0.0.dkv");
    answer_prompt(vm, "$", &format!("clear; bundle install --yes {file} | grep installed"))?;
    vm.expect_screen(&[&format!("installed {GAME} 1.0.0, for you")])?;
    answer_prompt(
        vm,
        "$",
        &format!(
            "clear; cd; bundle unpack {file} rubble > /dev/null; bundle sign rubble > /dev/null; \
             echo \"signed $?\""
        ),
    )?;
    vm.expect_screen(&["signed 0"])?;
    powers_off(vm)
}

fn developed(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    let (alice, _) = alice_has_a_desktop(vm)?;
    start(vm, alice, "term")?;
    window_shows(vm)?;
    // The pointer rests on no window: what it rests on is no part of this.
    point(vm, REST)?;
    shell_is_hers(vm)?;

    vm.type_text("bundle develop rubble > /dev/null 2>&1 &\n")?;
    vm.expect(&format!("bundled: alice runs {GAME}.dev 1.0.0 from /users/alice/rubble"))?;
    said(vm, &format!("{NAME}, window"))?;
    shown(vm, "the game's menu", rubble_menu)?;

    shows_in_settings(vm, alice)?;
    goes_from_the_taskbar(vm)?;
    leaves_the_folder(vm)
}

/// Presses `key`, which moves the keyboard on by one, until the reader says
/// something with `words` in it. What it said before a press is no answer
/// to that press.
fn go_to(vm: &mut Vm, key: &str, words: &str) -> Result<(), String> {
    for _ in 0..PRESSES_MOST {
        vm.skip_output();
        vm.press(&[key])?;
        if said(vm, "")?.contains(words) {
            return Ok(());
        }
    }
    Err(format!("{PRESSES_MOST} presses of {key} came to no `{words}`"))
}

/// Settings has the app on its page For developers, which it learns of from
/// bundle(1) as the page opens.
fn shows_in_settings(vm: &mut Vm, alice: u64) -> Result<(), String> {
    start(vm, alice, "developer mode")?;
    said(vm, "Settings, window")?;
    go_to(vm, "tab", &format!("Remove... {TITLE}"))?;
    vm.press(&["alt-f4"])?;
    said(vm, &format!("{NAME}, window")).map(|_| ())
}

/// The app's button on the taskbar has its name, and a menu that removes
/// it.
fn goes_from_the_taskbar(vm: &mut Vm) -> Result<(), String> {
    // The first button of an app is Atlas's.
    vm.press(&["meta_l-t"])?;
    said(vm, "Atlas, button")?;
    go_to(vm, "tab", NAME)?;
    vm.press(&["shift-f10"])?;
    std::thread::sleep(PANEL_SHOWS);
    go_to(vm, "up", "Remove it...")?;
    vm.press(&["ret"])?;
    said(vm, "Remove it, button")?;
    vm.press(&["ret"])?;
    vm.expect(&format!(" removed {GAME}.dev 1.0.0, which ran from /users/alice/rubble"))?;
    shown(vm, "the terminal, with the game gone", |image| !rubble_menu(image))
}

/// The folder is as it was, and the installed game is there without the
/// one in the making.
fn leaves_the_folder(vm: &mut Vm) -> Result<(), String> {
    window_shows(vm)?;
    vm.type_text(
        "clear; test -f rubble/manifest.json; logger folder $? of $(bundle list | grep -c \
         rubble)\n",
    )?;
    vm.expect("alice: folder 0 of 1")
}
