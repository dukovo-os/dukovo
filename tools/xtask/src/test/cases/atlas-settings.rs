// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Settings beside Atlas: its pages Storage and Atlas, and the places of
//! the Super menu (ADRs 1209, 1220 and 1224). The machine and the first boot
//! are atlas-files', with a sound card: in the second boot alice turns the
//! screen reader on, so that the log says what the keyboard comes to. Each
//! control is found by its words, as a person who hears the page finds it.
//!
//! - Storage has a card for the USB stick. Its eject asks, since something is
//!   in the Trash there, empties that and ejects the stick, which has nothing
//!   in its Trash when it is plugged in again.
//! - While Atlas copies a file to the stick, the eject is dimmed and says
//!   why. The reader's press of it does nothing, and the copy comes whole.
//! - A Trash with 20,000 files is emptied, and Stop ends that in the middle:
//!   some of the files are gone, and the others are still there. Emptied once
//!   more it has none. The file service's process that deletes is held in the
//!   middle by a signal, so that a fast machine is not done before Stop.
//! - Atlas > "Forget every folder's own view" gives the open window of Atlas,
//!   whose folder had large icons, its first view back. "Show hidden files"
//!   has the same window show one.
//! - Each place of the Super menu opens: Atlas at the folders and at Computer,
//!   Settings, and the manual in a terminal.

use super::super::*;
use super::atlas_files::{
    DISKS, SHOWS, STICK, at_full_speed, comes_up, copies_slowly, goes_to, is_whole, keys,
    on_the_disk, opens_atlas, writes_large,
};
use super::games_play::{MACHINE, said};
use super::desktop_glance::changed;
use super::desktop_start::{alice_has_a_desktop, prepare_untouched};
use super::desktop_usb::plugged;
use super::desktop_windows::{SCREEN, point};
use super::session_prompts::{next_terminal, rest_of_line};
use super::session_sign_in::powers_off;

/// The test.
pub const CASE: Case = Case {
    name: "atlas-settings",
    about: "Settings beside Atlas (ADRs 1209, 1220, 1224), found by what the screen reader says: Storage has a card for a USB stick, whose eject asks about the Trash there and empties it first, and is dimmed while Atlas copies a file to the stick; Stop ends the emptying of a large Trash in the middle; on the page Atlas, hidden files show at once in a window that is open, and a folder that was looked at in large icons has its first view back; each place of the Super menu opens",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "lockdep",
    cpus: 2,
    // The system's image takes 700 MiB of it, as it starts from a stick, and
    // Atlas, Settings and the screen reader run beside each other.
    memory: "2G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: MACHINE,
    script: set_up,
    disks: DISKS,
    second: Some(SecondBoot {
        cmdline: "lockdep reader-log",
        before: nothing_between,
        script: settings,
    }),
};

/// How many things the keyboard or the reader passes at the most until it is
/// at one: about twice round the longest page.
const STEPS_MOST: usize = 100;

/// Folders of the large Trash, and the files in each. The shell that holds
/// the emptying looks every few hundredths of a second whether one of the
/// folders is gone.
const LOTS: (usize, usize) = (200, 100);

/// Where alice's Trash has its files, below her home folder.
const THROWN: &str = ".local/share/Trash/files";

/// How much of the screen's middle differs, in percent, between two views of
/// a folder at the least, and between two looks at the same one at the most.
const ANOTHER_VIEW: usize = 10;
const SAME_VIEW: usize = 4;

/// Where the pointer is on nothing that lights up: at the screen's right edge.
const BESIDE: (i32, i32) = (SCREEN.0 - 2, SCREEN.1 / 2);

/// The places of the Super menu from the top, and what the window is called
/// that each opens.
const PLACES: [(&str, &str); 8] = [
    ("Home", "alice, atlas, window"),
    ("Documents", "Documents, atlas, window"),
    ("Pictures", "Pictures, atlas, window"),
    ("Music", "Music, atlas, window"),
    ("Downloads", "Downloads, atlas, window"),
    ("Computer", "Computer, atlas, window"),
    ("Settings", "Settings, window"),
    ("Help", " - Terminal, window"),
];

fn set_up(vm: &mut Vm, case: &Case) -> Result<(), String> {
    prepare_untouched(vm, case)?;
    writes_large(vm, "large")?;
    powers_off(vm)
}

fn settings(vm: &mut Vm, case: &Case) -> Result<(), String> {
    let (alice, _) = alice_has_a_desktop(vm)?;
    next_terminal(vm, alice)?;
    vm.type_text("session reader on\n")?;
    vm.expect_ahead("readerd: speaking with ")?;

    empties_and_ejects(vm, case)?;
    stays_during_a_copy(vm, alice)?;
    stops_in_the_middle(vm)?;
    shows_in_atlas(vm, alice)?;
    // Settings is in front, and only the terminal is left behind it. The
    // window that Help opens is to be the only terminal.
    keys(vm, &["alt-f4"])?;
    vm.type_text("exit\n")?;
    std::thread::sleep(SHOWS);
    every_place_opens(vm)?;
    powers_off(vm)
}

/// Presses `key`, which moves the keyboard or the reader, and gives what the
/// screen reader says of the thing it comes to.
fn step(vm: &mut Vm, key: &str) -> Result<String, String> {
    // What is said of the step before is over.
    vm.skip_output();
    vm.press(&[key])?;
    said(vm, "")
}

/// Presses `key` until it comes to what the screen reader calls `words`, and
/// gives all that is said of it.
pub(super) fn comes_to(vm: &mut Vm, key: &str, words: &str) -> Result<String, String> {
    for _ in 0..STEPS_MOST {
        let line = step(vm, key)?;
        if line.contains(words) {
            return Ok(line);
        }
    }
    Err(format!("{STEPS_MOST} times {key} does not come to `{words}`"))
}

/// Goes to the button `words` with Tab and presses it.
pub(super) fn presses(vm: &mut Vm, words: &str) -> Result<(), String> {
    comes_to(vm, "tab", &format!("{words}, button"))?;
    vm.press(&["spc"])
}

/// The number that the rest of the line is.
fn count(vm: &mut Vm) -> Result<usize, String> {
    let count = rest_of_line(vm)?;
    count.parse().map_err(|_| format!("`{count}` is no count"))
}

/// Has Settings, which is in front, find `words`, and waits until the
/// keyboard is on what the page has there.
pub(super) fn finds(vm: &mut Vm, words: &str) -> Result<(), String> {
    keys(vm, &["ctrl-f"])?;
    vm.type_text(words)?;
    std::thread::sleep(SHOWS);
    keys(vm, &["ret"])
}

/// The stick's Trash is emptied for its eject, for which Settings asks. After
/// it, Settings is in front and the terminal behind it.
fn empties_and_ejects(vm: &mut Vm, case: &Case) -> Result<(), String> {
    vm.type_text(&format!(
        "head -c 1000000 /devices/zero >/volumes/{STICK}/old.bin; \
         trash /volumes/{STICK}/old.bin; logger thrown $?\n"
    ))?;
    vm.expect("alice: thrown 0")?;
    comes_up(vm, |vm| vm.type_text("settings storage &\n"))?;
    said(vm, "Settings, window")?;

    presses(vm, &format!("Eject {STICK}"))?;
    presses(vm, "Empty it and eject")?;
    let told = format!("notifications | grep -q '{STICK} can be pulled out'");
    on_the_disk(vm, "ejected", &told, "true")?;
    vm.monitor("device_del stick1")?;
    plugged(vm, case, "again", STICK)?;
    let there = format!("[ -d /volumes/{STICK} ]");
    on_the_disk(vm, "there", &there, &format!("find /volumes/{STICK} -name old.bin | wc -l"))?;
    match count(vm)? {
        0 => Ok(()),
        _ => Err("the stick still has what was in its Trash".into()),
    }
}

/// The stick is not ejected while Atlas copies a large file to it.
fn stays_during_a_copy(vm: &mut Vm, alice: u64) -> Result<(), String> {
    keys(vm, &["alt-tab"])?;
    vm.type_text(&format!(
        "(until {}; do sleep 1; done; logger the copy is whole) &\n",
        is_whole("large")
    ))?;
    keys(vm, &["alt-tab"])?;

    opens_atlas(vm, alice)?;
    copies_slowly(vm, "large", "again")?;
    keys(vm, &["alt-tab"])?;
    // A sign that does nothing is no stop of Tab. The reader's own Tab comes
    // to it, from the link of the card before the stick's.
    keys(vm, &["ctrl-f"])?;
    comes_to(vm, "tab", "See what uses space, link")?;
    let sign = comes_to(vm, "caps_lock-tab", &format!("Eject {STICK}, button"))?;
    if !(sign.contains("Copying large.bin") && sign.ends_with("unavailable")) {
        return Err(format!("during a copy the eject is said as `{sign}`"));
    }
    vm.press(&["caps_lock-ret"])?;
    at_full_speed(vm, "again")?;
    vm.expect("alice: the copy is whole")?;

    // Atlas goes, and Settings has the keyboard again.
    keys(vm, &["alt-tab"])?;
    keys(vm, &["alt-f4"])?;
    Ok(())
}

/// Has Settings, which is in front, empty the Trash.
fn empties(vm: &mut Vm) -> Result<(), String> {
    presses(vm, "Empty...")?;
    presses(vm, "Empty the Trash")
}

/// A large Trash is emptied and stopped in the middle, and then emptied.
fn stops_in_the_middle(vm: &mut Vm) -> Result<(), String> {
    let (folders, files) = LOTS;
    keys(vm, &["alt-tab"])?;
    vm.type_text(&format!(
        "mkdir -p lots/1; for i in $(seq {files}); do echo $i >lots/1/$i; done; \
         for i in $(seq 2 {folders}); do cp -r lots/1 lots/$i; done; \
         trash lots; logger thrown $?\n"
    ))?;
    vm.expect("alice: thrown 0")?;
    vm.type_text(&format!(
        "(while [ $(ls {THROWN}/lots | wc -l) = {folders} ]; do sleep 0.01; done; \
         pkill -STOP -x file-job; logger held $?) &\n"
    ))?;
    keys(vm, &["alt-tab"])?;

    empties(vm)?;
    vm.expect("alice: held 0")?;
    presses(vm, "Stop")?;
    // The process hears of it when it goes on, and the page has a bar then
    // that says how far it came.
    on_the_disk(vm, "goes on", "pkill -CONT -x file-job", "true")?;
    presses(vm, "Close")?;
    on_the_disk(vm, "left", "true", &format!("ls {THROWN}/lots | wc -l"))?;
    let left = count(vm)?;
    if !(1..folders).contains(&left) {
        return Err(format!("after Stop {left} of {folders} folders are in the Trash"));
    }

    empties(vm)?;
    let empty = "trash --list | grep -q 'The Trash is empty.'";
    on_the_disk(vm, "emptied", empty, &format!("ls -A {THROWN} | wc -l"))?;
    match count(vm)? {
        0 => Ok(()),
        left => Err(format!("{left} things are in the folder of the empty Trash")),
    }
}

/// What is chosen on the page Atlas shows at once in a window of Atlas, which
/// is closed at the end.
fn shows_in_atlas(vm: &mut Vm, alice: u64) -> Result<(), String> {
    keys(vm, &["alt-tab"])?;
    vm.type_text(
        "mkdir looks; for i in 1 2 3 4 5 6; do echo $i >looks/$i.txt; done; \
         echo 7 >looks/.seven.txt; logger made $?\n",
    )?;
    vm.expect("alice: made 0")?;
    keys(vm, &["alt-tab"])?;

    opens_atlas(vm, alice)?;
    // The row under the pointer is lit, which no picture is to show.
    point(vm, BESIDE)?;
    goes_to(vm, "~/looks")?;
    let first = vm.screenshot()?;
    keys(vm, &["ctrl-1"])?;
    let differs = changed(&first, &vm.screenshot()?);
    if differs < ANOTHER_VIEW {
        return Err(format!("large icons change {differs} percent of the view"));
    }

    keys(vm, &["alt-tab"])?;
    finds(vm, "forget every folder")?;
    presses(vm, "Forget every folder's own view")?;
    keys(vm, &["alt-tab"])?;
    let differs = changed(&first, &vm.screenshot()?);
    if differs > SAME_VIEW {
        return Err(format!("the first view is not back: {differs} percent are another"));
    }

    keys(vm, &["alt-tab"])?;
    finds(vm, "show hidden files")?;
    comes_to(vm, "tab", "Show hidden files, check box, not checked")?;
    vm.press(&["spc"])?;
    said(vm, "Show hidden files, check box, checked")?;
    keys(vm, &["alt-tab"])?;
    // The first letters of a name go to it, and only this one has a dot there.
    vm.press(&["dot"])?;
    said(vm, ".seven.txt")?;
    keys(vm, &["alt-f4"])?;
    Ok(())
}

/// Opens each place of the Super menu by the keyboard. No window is open.
fn every_place_opens(vm: &mut Vm) -> Result<(), String> {
    for (place, window) in PLACES {
        vm.press(&["meta_l"])?;
        std::thread::sleep(SHOWS);
        // Back from the field is the column of the places, whose last row
        // locks the screen and turns the computer off.
        step(vm, "shift-tab")?;
        step(vm, "end")?;
        comes_to(vm, "up", place)?;
        vm.press(&["ret"])?;
        said(vm, window).map_err(|why| format!("{place} of the Super menu: {why}"))?;
        std::thread::sleep(SHOWS);
        keys(vm, &["alt-f4"])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SETTINGS: &str =
        include_str!("../../../../../userspace/programs/settings/i18n/en-US/settings.ftl");
    const DESKTOPD: &str =
        include_str!("../../../../../userspace/programs/desktopd/i18n/en-US/desktopd.ftl");
    const FILE_KIT: &str =
        include_str!("../../../../../userspace/programs/file-kit/i18n/en-US/file-kit.ftl");

    /// Whether a line of `words` has all of `name` as what it says.
    fn says(words: &str, name: &str) -> bool {
        words.lines().any(|line| line.split_once(" = ").is_some_and(|(_, said)| said == name))
    }

    #[test]
    fn the_test_calls_the_controls_as_settings_does() {
        for name in [
            "Eject { $drive }",
            "Empty it and eject",
            "Empty...",
            "Empty the Trash",
            "Stop",
            "Close",
            "Forget every folder's own view",
            "Show hidden files",
        ] {
            assert!(says(SETTINGS, name), "{name}");
        }
    }

    #[test]
    fn the_test_calls_the_places_as_the_super_menu_does() {
        for (place, _) in PLACES {
            assert!(says(DESKTOPD, place) || says(FILE_KIT, place), "{place}");
        }
    }
}
