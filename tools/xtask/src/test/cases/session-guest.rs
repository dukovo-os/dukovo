// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The guest, pictures and the automatic sign-in at the graphical
//! sign-in (ADRs 1126, 1127 and 1123). The first boot sets the machine up
//! as session-sign-in's does, with idle locking and the screens' timeouts
//! off, and then, as root: `session auto alice` is refused, as alice is
//! an administrator (SES-104), and `session auto bob` is taken; `session
//! guest on` makes the guest; and `user picture` gives bob the web
//! console's icon as his picture.
//!
//! The second boot opens bob's session by itself, with no password, at
//! sessiond's first start. He locks it, and Switch user shows the tiles,
//! where his picture decodes; the guest's tile comes last, and its panel
//! signs the guest in with no password, to a desktop as everyone has who
//! set nothing (ADR 1200). At console 1 root leaves a file of the guest's
//! in its home, and ends the guest's session: authd erases what the
//! session left, and the next guest has a new number and none of it.
//!
//! Not checked here: how the tiles and the picture look, which only
//! their pixels say (session-screens' host tests draw them); a program
//! of the guest that keeps running after its session, and authd ended
//! while the guest is signed in, which authd's host tests of the erasing
//! cover with the domain stop and the wipe at authd's start.

use super::super::*;
use super::desktop_windows::CARD_AND_TABLET;
use super::session_prompts::people_in_front;
use super::session_sign_in::{DISKS, opened, prepare};
use super::session_switching::alice_at_console;

/// The test.
pub const CASE: Case = Case {
    name: "session-guest",
    about: "the guest, pictures and the automatic sign-in (ADRs 1126, 1127, 1123): session auto refuses alice, an administrator (SES-104), and takes bob; session guest on makes the guest; user picture sets bob's; the next boot opens bob's session by itself; his tile's picture decodes; the guest signs in from its tile with no password and has the desktop (ADR 1200); root ends its session, authd erases what it left, and the next guest has a new number",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "lockdep",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: CARD_AND_TABLET,
    script: set_up_first,
    disks: DISKS,
    second: Some(SecondBoot { cmdline: "lockdep", before: nothing_between, script: guest }),
};

/// A PNG of the image's own: the web console's icon, 192 pixels square.
const PICTURE: &str = "/system/resources/admin/icons/app-192.png";

fn set_up_first(vm: &mut Vm, case: &Case) -> Result<(), String> {
    // Zero is never, for lock_after and for both screens' times.
    prepare(vm, case, 0, &["screen-off = 0", "sign-in-screen-off = 0"])?;
    unlock(vm)?;
    // The refusal's words are long, and wrap: their code is counted in a
    // file instead.
    answer_prompt(
        vm,
        "$",
        "clear; elevate session auto alice > ~/auto 2>&1; echo \"auto $? $(grep -c SES-104 ~/auto)\"",
    )?;
    vm.expect_screen(&["auto 1 1"])?;
    answer_prompt(
        vm,
        "$",
        &format!(
            "clear; elevate session auto bob; echo \"auto $?\"; elevate session guest on; \
             echo \"guest $?\"; elevate user picture bob {PICTURE}; echo \"picture $?\""
        ),
    )?;
    vm.expect_screen(&["auto 0", "guest 0", "picture 0"])?;
    vm.press_power_button()?;
    vm.expect("spark: every service has stopped")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}

fn guest(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    vm.expect("sessiond: signs bob in by itself")?;
    let bob = opened(vm, "bob")?;
    vm.expect_anywhere("authd: a screen session for bob signs in automatically")?;
    vm.expect(&format!("sessiond: session {bob} is in front"))?;

    // Super+L, then Switch user on the lock screen: Tab goes from the
    // password field to the Unlock button and on to Switch user.
    vm.press(&["meta_l-l"])?;
    vm.expect(&format!("sessiond: session {bob} is locked"))?;
    vm.expect(&format!("sessiond: the screens show the lock of session {bob}"))?;
    vm.press(&["tab", "tab", "ret"])?;
    people_in_front(vm)?;
    // The tiles are drawn, bob's picture with them, once the screens show
    // the people; a picture that did not decode would be said then.
    std::thread::sleep(Duration::from_secs(3));
    if vm.said("sessiond: the picture of bob does not decode") {
        return Err("bob's picture, the web console's icon, did not decode".into());
    }

    // The guest's tile is the last of three, and its panel's one control
    // is Sign in.
    vm.press(&["right", "right", "ret"])?;
    vm.expect("sessiond: the screens show the panel of guest")?;
    vm.press(&["ret"])?;
    let guest = opened(vm, "guest")?;
    vm.expect(&format!("sessiond: session {guest} is in front"))?;
    // The guest has the desktop, as everyone who set nothing; bob's
    // windowd.json has none.
    vm.expect_anywhere("desktopd drew the desktop within ")?;

    erased(vm, guest)?;

    vm.press_power_button()?;
    vm.expect("spark: every service has stopped")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}

/// At console 1, root leaves a file of the guest's in its home and ends
/// its session; authd erases the session, and the guest has a new number
/// and no file.
fn erased(vm: &mut Vm, guest: u64) -> Result<(), String> {
    vm.press(&["ctrl-alt-f1"])?;
    alice_at_console(vm)?;
    unlock(vm)?;
    answer_prompt(
        vm,
        "$",
        "clear; id -u guest > ~/first-uid; elevate sh -c 'echo secret > /users/guest/note && \
         chown guest /users/guest/note'; echo \"note $?\"",
    )?;
    vm.expect_screen(&["note 0"])?;
    answer_prompt(vm, "$", &format!("clear; elevate session end {guest}; echo \"end $?\""))?;
    vm.expect_screen(&["end 0"])?;
    // authd tells sessiond of the end and goes on to erase, so either may
    // be the first to say so.
    vm.expect_ahead(&format!("sessiond: session {guest} ended: forced"))?;
    vm.expect("authd: erased the guest's last session, user ")?;
    answer_prompt(
        vm,
        "$",
        "clear; test -e /users/guest/note || echo \"note gone\"; \
         test \"$(id -u guest)\" != \"$(cat ~/first-uid)\" && echo \"a new number\"",
    )?;
    vm.expect_screen(&["note gone", "a new number"])
}
