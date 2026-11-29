// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A person's desktop from their sign-in to its end (ADRs 0845 to
//! 0850). Alice, the owner, sets her desktop to start when she signs in
//! at a console, with a program of hers in it (`desktop --at-sign-in`
//! with `window-test session`), signs out, and signs in again: the
//! desktop is there with her program's window, without a command typed.
//! The program says what the screen shows at each step and waits, and
//! the host compares the screen with that, pixel for pixel, the frames
//! and the banners with it:
//!
//! - a notification her program sends shows as a banner in the screen's
//!   corner, and a press on the banner takes it away;
//! - `elevate` has the console ask for her password: the desktop shows
//!   its notice that one is asked for. She presses Ctrl+Alt+Delete,
//!   which puts the console's own prompt in front, types the password
//!   there, and the desktop shows again, the notice gone;
//! - her window is maximized, and the window server is started again:
//!   once as after an update, once by a signal that ends it. Each time
//!   `desktop` starts another in its place, her program finds it, and
//!   its window is asked to show maximized, as it was.
//!
//! Her program ends, the desktop with it, and her console's shell has
//! its prompt. She turns the start at sign-in off again.
//!
//! The program says its lines in the system's log, as her console's
//! terminal is not the host's to read while the desktop shows.

use super::super::*;
use super::desktop_windows::{CARD_AND_TABLET, REST, click, point};

/// The test.
pub const CASE: Case = Case {
    name: "desktop-session",
    about: "a person's desktop from sign-in to its end (ADRs 0845 to 0850): alice sets her desktop to start when she signs in at a console, and it does, with her program's window; a notification shows as a banner, which a press dismisses; elevate's password is asked for at the console's own prompt, after the desktop's notice and Ctrl+Alt+Delete; the window server is started again as after an update and after a signal ended it, and her maximized window is put back each time; the screen compared with what her program says at every step, pixel for pixel; her program's end ends the desktop, and her shell has its prompt",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    // As a normal boot: Spark starts the services, consoled, authd,
    // inputd and notifyd among them.
    cmdline: "lockdep",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: CARD_AND_TABLET,
    script: desktop_session,
    disks: &[],
    second: None,
};

/// What `desktop --at-sign-in` answers with a command, before the
/// command, and with `off`.
const STARTS: &str = "When you sign in at a console, the desktop starts with:";
const STARTS_NOT: &str = "The desktop does not start when you sign in.";

/// A place in a banner's box, from the box's corner: on its words.
const IN_BANNER: (i32, i32) = (120, 30);

fn desktop_session(vm: &mut Vm, case: &Case) -> Result<(), String> {
    owner_signs_in(vm, case)?;
    answer_prompt(
        vm,
        "$",
        "clear; desktop --at-sign-in /system/tests/posix/window-test session",
    )?;
    vm.expect_screen(&[STARTS])?;
    // She signs out and in again: her shell starts the desktop before
    // its first prompt.
    answer_prompt(vm, "$", "exit")?;
    answer_prompt(vm, "Name:", "alice")?;
    answer_prompt(vm, "Password:", "queen of hearts")?;
    let mut watch = screens::Watch::of_desktop();
    // The pointer starts in the screen's middle, where the window
    // shows: it rests on no frame from here on.
    watch.step(vm, "own")?;
    point(vm, REST)?;
    screens::Watch::go_on(vm)?;

    // The banner of her program's notification, which stays until it
    // is pressed on.
    watch.step(vm, "notified")?;
    click(vm, watch.banner_at(IN_BANNER.0, IN_BANNER.1)?)?;
    point(vm, REST)?;
    screens::Watch::go_on(vm)?;
    watch.steps(vm, &["dismissed"])?;

    // The notice that a password is asked for. The secure key puts the
    // console in front, whose bottom line asks, and the answer gives
    // the desktop the screens back.
    watch.step(vm, "asked")?;
    vm.press(&["ctrl-alt-delete"])?;
    answer_prompt(vm, "in this pane:", "queen of hearts")?;
    watch.steps(vm, &["answered", "maximized", "again", "back"])?;

    // Her program says how it went and ends, and the desktop with it.
    screens::desktop_program_passed(vm)?;
    // Her session was told which console it signed in at, which is how
    // her shell knew to start the desktop there.
    answer_prompt(
        vm,
        "$",
        "clear; desktop --at-sign-in off; echo \"status $? at console $XDG_VTNR\"",
    )?;
    vm.expect_screen(&[STARTS_NOT, "status 0 at console 1"])
}
