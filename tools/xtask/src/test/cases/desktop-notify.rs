// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Notifications on the desktop, by notify-send (ADRs 1205, 1208 and
//! 1210). The first boot sets the machine up as desktop-start's does, and
//! alice sends one from her console before she turns the machine off.
//!
//! In the second boot she signs in at her tile. The one from before the
//! restart is still listed, and Super+N opens the center with it. Then her
//! terminal sends the others. One shows as a banner, which goes by itself.
//! One has two buttons: the pointer presses the first, and notify-send
//! prints its name. With do not disturb on by `notifications set` one
//! shows no banner and is kept.
//!
//! Bob signs in at a console and sends one of his own. His list has it and
//! none of alice's, and hers has none of his.
//!
//! Each of alice's has a picture of one color that nothing else on the
//! screen has, which is how the test finds a banner and its buttons.

use resvg::tiny_skia::{Color, Pixmap};

use super::super::*;
use super::desktop_games::{pixels_in, shown};
use super::desktop_start::{alice_has_a_desktop, prepare_untouched};
use super::desktop_terminal::window_shows;
use super::desktop_windows::{CARD_AND_TABLET, SCREEN, click, point};
use super::session_prompts::terminal;
use super::session_sign_in::{BOB_PASSWORD, DISKS, powers_off};
use crate::screen::Image;

/// The test.
pub const CASE: Case = Case {
    name: "desktop-notify",
    about: "notifications on the desktop (ADRs 1205, 1208, 1210): one that alice sent before a restart is listed after it, and Super+N opens the center with it; notify-send shows a banner, which goes by itself; the pointer presses a banner's button and notify-send -A prints the button's name; with do not disturb on by notifications set one shows no banner and is kept; bob, at a console, lists his own and none of alice's, and she none of his",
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
    second: Some(SecondBoot { cmdline: "lockdep", before: nothing_between, script: notifies }),
};

/// How long a banner or a panel may take to be on the screen and to stay
/// as it is, on a machine without KVM.
const SHOWS: Duration = Duration::from_secs(4);

/// The color of alice's pictures, from the least to the greatest that the
/// screen may have it as once the picture is scaled.
const MARK: ([u8; 3], [u8; 3]) = ([250, 0, 250], [255, 5, 255]);

/// The size of the picture: in the shape of the place that a banner has
/// for one, so that it fills the place from side to side.
const PICTURE: (u32, u32) = (23, 8);

/// A picture that shows has more pixels than this. The place is 276 by 96.
const MARK_PIXELS: usize = 10_000;

/// From the picture's bottom left corner into the first of the buttons,
/// which are in a row below it.
const BUTTON: (i32, i32) = (20, 17);

fn set_up(vm: &mut Vm, case: &Case) -> Result<(), String> {
    prepare_untouched(vm, case)?;
    let hex = picture()?;
    answer_prompt(
        vm,
        "$",
        &format!(
            "clear; echo {hex} | xxd -r -p > ~/mark.png; \
             notify-send -I ~/mark.png 'Of-alice before'; echo \"sent $?\""
        ),
    )?;
    vm.expect_screen(&["sent 0"])?;
    powers_off(vm)
}

/// The PNG file of alice's picture, in hex.
fn picture() -> Result<String, String> {
    let mut picture = Pixmap::new(PICTURE.0, PICTURE.1).ok_or("a picture has a size")?;
    picture.fill(Color::from_rgba8(255, 0, 255, 255));
    let png = picture.encode_png().map_err(|err| format!("the picture: {err}"))?;
    Ok(png.iter().fold(String::new(), |hex, byte| format!("{hex}{byte:02x}")))
}

/// Whether the screen shows a notification of alice's.
fn marked(image: &Image) -> bool {
    pixels_in(image, MARK) >= MARK_PIXELS
}

fn notifies(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    let (alice, _) = alice_has_a_desktop(vm)?;
    terminal(vm, alice)?;
    lists(vm, 1)?;

    // The one from before the restart shows no banner, but the center has
    // it.
    not_marked(vm, "a banner of one from before the restart")?;
    vm.press(&["meta_l-n"])?;
    shown(vm, "the center, with the one from before the restart", marked)?;
    vm.press(&["meta_l-n"])?;
    shown(vm, "the terminal, with the center closed", |image| !marked(image))?;

    window_shows(vm)?;
    vm.type_text("notify-send -I ~/mark.png 'Of-alice banner'; logger banner $?\n")?;
    vm.expect("alice: banner 0")?;
    shown(vm, "a banner", marked)?;
    shown(vm, "the terminal, with the banner gone by itself", |image| !marked(image))?;

    answers(vm)?;
    keeps_quiet(vm)?;
    lists(vm, 3)?;
    bob_sees_his_own(vm)?;
    lists(vm, 3)?;
    powers_off(vm)
}

/// Checks that alice's list has `count` of hers and none of bob's.
fn lists(vm: &mut Vm, count: usize) -> Result<(), String> {
    vm.type_text(
        "logger \"lists $(notifications | grep -c Of-alice) of hers \
         and $(notifications | grep -c Of-bob) of his\"\n",
    )?;
    vm.expect(&format!("alice: lists {count} of hers and 0 of his"))
}

/// Checks that no notification of alice's shows, after the time it may
/// take to.
fn not_marked(vm: &mut Vm, what: &str) -> Result<(), String> {
    std::thread::sleep(SHOWS);
    if marked(&vm.screenshot()?) {
        return Err(format!("the screen shows {what}"));
    }
    Ok(())
}

/// Presses the first button of a banner, which stays until then.
fn answers(vm: &mut Vm) -> Result<(), String> {
    vm.type_text(
        "logger \"pressed $(notify-send -t 0 -I ~/mark.png -A first=Allow -A second=Refuse \
         'Of-alice question')\"\n",
    )?;
    shown(vm, "a banner with buttons", marked)?;
    std::thread::sleep(SHOWS);
    let (left, bottom) = corner(&vm.screenshot()?).ok_or("the banner with buttons went")?;
    click(vm, (left + BUTTON.0, bottom + BUTTON.1))?;
    vm.expect("alice: pressed first\n")?;
    point(vm, (SCREEN.0 / 2, SCREEN.1 / 2))?;
    shown(vm, "the terminal, with the answered banner gone", |image| !marked(image))?;
    window_shows(vm)
}

/// The bottom left corner of the picture that `image` shows.
fn corner(image: &Image) -> Option<(i32, i32)> {
    let mark = |&(x, y): &(usize, usize)| {
        let pixel = image.pixel(x, y);
        (0..3).all(|part| (MARK.0[part]..=MARK.1[part]).contains(&pixel[part]))
    };
    let all = (0..image.height).flat_map(|y| (0..image.width).map(move |x| (x, y)));
    let marks: Vec<_> = all.filter(mark).collect();
    let left = marks.iter().map(|(x, _)| *x).min()?;
    let bottom = marks.iter().map(|(_, y)| *y).max()?;
    Some((i32::try_from(left).ok()?, i32::try_from(bottom).ok()?))
}

/// Sends one while do not disturb is on. It would stay if it showed.
fn keeps_quiet(vm: &mut Vm) -> Result<(), String> {
    vm.type_text(
        "notifications set do-not-disturb on && \
         notify-send -t 0 -I ~/mark.png 'Of-alice quiet'; logger quiet $?\n",
    )?;
    vm.expect("alice: quiet 0")?;
    not_marked(vm, "a banner with do not disturb on")
}

/// Bob signs in at console 2 and lists what he sent, and nothing of
/// alice's.
fn bob_sees_his_own(vm: &mut Vm) -> Result<(), String> {
    vm.press(&["ctrl-alt-f2"])?;
    answer_prompt(vm, "Name:", "bob")?;
    answer_prompt(vm, "Password:", BOB_PASSWORD)?;
    answer_prompt(
        vm,
        "$",
        "clear; notify-send Of-bob; echo \"his $(notifications | grep -c Of-bob)\"; \
         echo \"hers $(notifications | grep -c Of-alice)\"",
    )?;
    vm.expect_screen(&["his 1", "hers 0"])?;
    answer_prompt(vm, "$", "exit")?;
    vm.press(&["alt-f7"])?;
    std::thread::sleep(SHOWS);
    window_shows(vm)
}
