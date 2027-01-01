// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Pictures of the screen, by the Print key (ADR 1211). The first boot
//! sets the machine up as desktop-start's does.
//!
//! In the second boot alice signs in at her tile. Print dims the screen,
//! and Enter takes a picture of all of it. Print again and a drag take a
//! small part of the wallpaper. Her terminal then says what is in her
//! folder: two files that are hers alone, the first of the screen's size.
//! The second is written to the log in hex and read here: it has the
//! pixels the screen showed there before Print, and so none of the
//! dimming. notifyd has the notification of each, which is the desktop's.
//!
//! Bob, at a console, cannot read the folder. With alice's session locked
//! neither Print nor Super+Print adds a file.
//!
//! What a picture leaves out, the marking and the notification have tests
//! of windowd's own.

use resvg::tiny_skia::Pixmap;

use super::super::*;
use super::desktop_start::{alice_has_a_desktop, prepare_untouched};
use super::desktop_windows::{CARD_AND_TABLET, SCREEN, drag_within, point};
use super::session_prompts::{rest_of_line, terminal};
use super::session_sign_in::{ALICE_PASSWORD, BOB_PASSWORD, DISKS, powers_off};
use crate::screen::Image;

/// The test.
pub const CASE: Case = Case {
    name: "desktop-picture",
    about: "pictures of the screen by the Print key (ADR 1211): alice signs in at the screen; Print dims it and Enter saves a PNG of the screen's size in her pictures folder, hers alone to read; Print and a drag save the part, with the pixels the screen showed before and none of the dimming; notifyd takes the notification of each as the desktop's own; bob cannot read the folder; on the lock screen Print and Super+Print save nothing",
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
    second: Some(SecondBoot { cmdline: "lockdep", before: nothing_between, script: pictures }),
};

/// How long the marking may take to be on the screen and a picture to be
/// saved, on a machine without KVM.
const SHOWS: Duration = Duration::from_secs(4);

/// How long the small picture stands at the corner before its file is written.
const STANDS: Duration = Duration::from_secs(5);

/// The folder of alice's pictures.
const FOLDER: &str = "/users/alice/pictures/screenshots";

/// The corner of the part that is dragged over, and its side. It is beside
/// the terminal that alice's session begins with, over the wallpaper, which
/// the marking dims. A part so small is a few lines of the log.
const PART: ((i32, i32), i32) = ((900, 300), 16);

fn set_up(vm: &mut Vm, case: &Case) -> Result<(), String> {
    prepare_untouched(vm, case)?;
    powers_off(vm)
}

fn pictures(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    let (alice, _) = alice_has_a_desktop(vm)?;
    let before = takes_two(vm)?;
    terminal(vm, alice)?;
    are_hers_alone(vm)?;
    has_the_desktop_s_pixels(vm, &before)?;
    are_told_of_by_the_desktop(vm)?;
    bob_reads_none(vm)?;
    none_on_the_lock_screen(vm, alice)?;
    powers_off(vm)
}

/// Takes the whole screen, and then [`PART`] of it. Returns what the
/// screen showed before.
fn takes_two(vm: &mut Vm) -> Result<Image, String> {
    let ((left, top), side) = PART;
    point(vm, (SCREEN.0 / 2, SCREEN.1 / 2))?;
    std::thread::sleep(SHOWS);
    let before = vm.screenshot()?;
    let bright = |image: &Image| -> u32 {
        image.pixel(left as usize, top as usize).into_iter().map(u32::from).sum()
    };
    vm.press(&["print"])?;
    std::thread::sleep(SHOWS);
    if bright(&vm.screenshot()?) >= bright(&before) {
        return Err("Print did not dim the screen".to_owned());
    }
    shot(vm, "capture-bar")?;
    vm.press(&["ret"])?;
    std::thread::sleep(SHOWS);
    vm.press(&["print"])?;
    std::thread::sleep(SHOWS);
    // From corner to corner: in the middle of a pixel, which of the two
    // edges is nearer would be chance.
    let corner = |by: i32| (f64::from(left + by), f64::from(top + by));
    drag_within(vm, corner(0), corner(side))?;
    std::thread::sleep(SHOWS);
    shot(vm, "capture-taken")?;
    // The file of the first was written before the second was held.
    std::thread::sleep(STANDS + SHOWS);
    Ok(before)
}

/// Keeps a picture of the screen, for the drawings' sake.
fn shot(vm: &mut Vm, name: &str) -> Result<(), String> {
    let folder = std::env::current_dir().map_err(|err| err.to_string())?.join("out/tour-27");
    std::fs::create_dir_all(&folder).map_err(|err| err.to_string())?;
    vm.keep_screen(&folder.join(format!("{name}.ppm")))
}

/// Checks that alice's folder has two files of mode 600 that are hers, and
/// that the first is of the screen's size.
fn are_hers_alone(vm: &mut Vm) -> Result<(), String> {
    vm.type_text(&format!(
        "cd {FOLDER}; for f in *.png; do \
         logger \"picture-is $(stat -c '%U %a' \"$f\") $(xxd -p -s 16 -l 8 \"$f\")\"; done\n"
    ))?;
    let sizes = [SCREEN, (PART.1, PART.1)];
    for (width, height) in sizes {
        vm.expect("alice: picture-is ")?;
        let line = rest_of_line(vm)?;
        let wanted = format!("alice 600 {width:08x}{height:08x}");
        if line != wanted {
            return Err(format!("a picture's owner, mode and size are `{line}`, not `{wanted}`"));
        }
    }
    vm.type_text("logger pictures $(ls | wc -l), folder $(stat -c %a .)\n")?;
    vm.expect("alice: pictures 2, folder 700")
}

/// Reads the picture of [`PART`] from the log and compares each pixel with
/// the same one of `before`.
fn has_the_desktop_s_pixels(vm: &mut Vm, before: &Image) -> Result<(), String> {
    vm.type_text(
        "for l in $(xxd -p -c 64 \"$(ls | tail -n 1)\"); do logger \"picture-has $l\"; done; \
         logger picture-has all\n",
    )?;
    let mut hex = String::new();
    loop {
        vm.expect("alice: picture-has ")?;
        let line = rest_of_line(vm)?;
        if line == "all" {
            break;
        }
        hex.push_str(&line);
    }
    let bytes = hex.as_bytes().chunks(2).map(|pair| {
        std::str::from_utf8(pair).ok().and_then(|pair| u8::from_str_radix(pair, 16).ok())
    });
    let bytes: Vec<u8> = bytes.collect::<Option<_>>().ok_or_else(|| format!("not hex: {hex}"))?;
    let picture = Pixmap::decode_png(&bytes).map_err(|err| format!("the picture: {err}"))?;
    let ((left, top), side) = PART;
    for (x, y) in (0..side).flat_map(|y| (0..side).map(move |x| (x, y))) {
        let pixel = picture.pixel(x as u32, y as u32).ok_or("the picture is too small")?;
        let taken = [pixel.red(), pixel.green(), pixel.blue()];
        let showed = before.pixel((left + x) as usize, (top + y) as usize);
        if taken != showed {
            return Err(format!("({x}, {y}) of the picture is {taken:?}, not {showed:?}"));
        }
    }
    Ok(())
}

/// Checks that notifyd knows the window server for the desktop's, and so
/// shows what it sends as the system's.
fn are_told_of_by_the_desktop(vm: &mut Vm) -> Result<(), String> {
    vm.type_text(
        "logger told-of $(notifications --json | grep 'Pictures of the screen' | \
         grep -c '\"desktop\":true')\n",
    )?;
    vm.expect("alice: told-of 2")
}

/// Bob signs in at console 2 and cannot look into alice's folder.
fn bob_reads_none(vm: &mut Vm) -> Result<(), String> {
    vm.press(&["ctrl-alt-f2"])?;
    answer_prompt(vm, "Name:", "bob")?;
    answer_prompt(vm, "Password:", BOB_PASSWORD)?;
    answer_prompt(vm, "$", &format!("clear; test -r {FOLDER}; echo \"reads $?\""))?;
    vm.expect_screen(&["reads 1"])?;
    answer_prompt(vm, "$", "exit")?;
    vm.press(&["alt-f7"])?;
    std::thread::sleep(SHOWS);
    Ok(())
}

/// Locks alice's session, presses the keys, unlocks it and counts her
/// pictures.
fn none_on_the_lock_screen(vm: &mut Vm, alice: u64) -> Result<(), String> {
    vm.press(&["meta_l-l"])?;
    vm.expect(&format!("sessiond: session {alice} is locked"))?;
    vm.expect(&format!("sessiond: the screens show the lock of session {alice}"))?;
    vm.press(&["print", "meta_l-print"])?;
    std::thread::sleep(SHOWS);
    vm.type_text(&format!("{ALICE_PASSWORD}\n"))?;
    vm.expect(&format!("sessiond: session {alice} is unlocked"))?;
    std::thread::sleep(SHOWS);
    vm.type_text("logger pictures-now $(ls | wc -l)\n")?;
    vm.expect("alice: pictures-now ")?;
    match rest_of_line(vm)?.as_str() {
        "2" => Ok(()),
        count => Err(format!("alice has {count} pictures after the lock screen, not 2")),
    }
}
