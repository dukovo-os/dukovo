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
//! A desktop that does not show does not keep her from her prompt (ADR
//! 0891). With the note of a desktop that did not come up among her
//! files, as `desktop` leaves it, and a desktop set to start again, her
//! next sign-in starts none and says why. She starts one by hand, whose
//! first frame takes the note away. Dukovo's root is on a Btrfs disk,
//! which the second boot starts from again, with her account and her
//! desktop set to start. That boot is the start menu's Troubleshooting
//! entry, a start with the kernel's `no-desktop`: her sign-in starts no
//! desktop, says so, and she has her prompt.
//!
//! The program says its lines in the system's log, as her console's
//! terminal is not the host's to read while the desktop shows.

use super::super::*;
use super::desktop_windows::{CARD_AND_TABLET, REST, click, point};

/// Dukovo's root on a copy of the test image, which keeps alice's
/// account and what she set for the second boot.
const DISKS: &[Disk] =
    &[Disk { label: image::ROOT_LABEL, ..btrfs_disk(Bus::Virtio, 512, ROOT, root_checked) }];

/// The test.
pub const CASE: Case = Case {
    name: "desktop-session",
    about: "a person's desktop from sign-in to its end (ADRs 0845 to 0850): alice sets her desktop to start when she signs in at a console, and it does, with her program's window; a notification shows as a banner, which a press dismisses; elevate's password is asked for at the console's own prompt, after the desktop's notice and Ctrl+Alt+Delete; the window server is started again as after an update and after a signal ended it, and her maximized window is put back each time; the screen compared with what her program says at every step, pixel for pixel; her program's end ends the desktop, and her shell has its prompt; with the note of a desktop that did not come up, her sign-in starts none and says why, and a desktop she starts by hand takes the note away; on a start with `no-desktop`, as the start menu's Troubleshooting gives it, her sign-in starts none and says so (ADR 0891)",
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
    disks: DISKS,
    second: Some(SecondBoot {
        cmdline: "lockdep no-desktop",
        before: nothing_between,
        script: without_the_desktop,
    }),
};

/// What `desktop --at-sign-in` answers with a command, before the
/// command, and with `off`.
const STARTS: &str = "When you sign in at a console, the desktop starts with:";
const STARTS_NOT: &str = "The desktop does not start when you sign in.";

/// A place in a banner's box, from the box's corner: on its words.
const IN_BANNER: (i32, i32) = (120, 30);

fn desktop_session(vm: &mut Vm, case: &Case) -> Result<(), String> {
    owner_signs_in(vm, case)?;
    answer_prompt(vm, "$", "clear; desktop --at-sign-in /system/tests/posix/window-test session")?;
    vm.expect_screen(&[STARTS])?;
    // She signs out and in again: her shell starts the desktop before
    // its first prompt.
    answer_prompt(vm, "$", "exit")?;
    answer_prompt(vm, "Name:", "alice")?;
    answer_prompt(vm, "Password:", "queen of hearts")?;
    let mut watch = screens::Watch::of_desktop(vm);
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
    vm.expect_screen(&[STARTS_NOT, "status 0 at console 1"])?;
    did_not_come_up(vm)?;
    vm.press_power_button()?;
    vm.expect("spark: every service has stopped")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}

/// The note of a desktop that did not come up, from her home folder,
/// and how what `desktop --signed-in` says begins while it is there
/// and on a start without the desktop (desktop(1)).
const NOTE: &str = ".local/state/windowd/did-not-come-up";
const NOT_STARTED: &str = "The desktop did not come up when you";
const WITHOUT: &str = "This start is without the desktop";

/// The command her desktop starts with from here on: one that shows no
/// window and ends by itself.
const BRIEFLY: &str = "sleep 3";

/// Signs alice out, at her shell's prompt, and in again.
fn signs_in_again(vm: &mut Vm) -> Result<(), String> {
    answer_prompt(vm, "$", "exit")?;
    answer_prompt(vm, "Name:", "alice")?;
    answer_prompt(vm, "Password:", "queen of hearts")
}

/// With the note among her files, her sign-in starts no desktop, and
/// one she starts by hand takes it away once it shows.
fn did_not_come_up(vm: &mut Vm) -> Result<(), String> {
    let leave = format!(
        "clear; mkdir -p ~/{folder} && echo left > ~/{NOTE} && desktop --at-sign-in {BRIEFLY}",
        folder = NOTE.rsplit_once('/').map_or(NOTE, |(folder, _)| folder),
    );
    answer_prompt(vm, "$", &leave)?;
    vm.expect_screen(&[STARTS])?;
    signs_in_again(vm)?;
    vm.expect_screen(&[NOT_STARTED])?;
    // By hand the desktop starts and shows, which takes the note away.
    // Its command waits for that, and the desktop ends as it does.
    let by_hand = format!(
        "clear; desktop sh -c 'while test -e ~/{NOTE}; do sleep 1; done'; echo \"desktop $?\"; \
         test -e ~/{NOTE}; echo \"note $?\""
    );
    answer_prompt(vm, "$", &by_hand)?;
    vm.expect_screen(&["desktop 0", "note 1"])
}

/// The second boot, with the kernel's `no-desktop`: her desktop is set
/// to start at sign-in, and no note is there, yet none starts.
fn without_the_desktop(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    vm.expect_anywhere("consoled: started /system/commands/login on tty1 as process ")?;
    answer_prompt(vm, "Name:", "alice")?;
    answer_prompt(vm, "Password:", "queen of hearts")?;
    vm.expect_screen(&[WITHOUT])?;
    // Her prompt is there, and by hand the desktop starts as ever.
    answer_prompt(vm, "$", &format!("clear; desktop {BRIEFLY}; echo \"desktop $?\""))?;
    vm.expect_screen(&["desktop 0"])?;
    answer_prompt(vm, "$", "clear; desktop --at-sign-in off")?;
    vm.expect_screen(&[STARTS_NOT])?;
    vm.press_power_button()?;
    vm.expect("spark: every service has stopped")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}
