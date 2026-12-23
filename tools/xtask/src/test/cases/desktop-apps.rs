// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Who a program is to the desktop (ADRs 0840 to 0844), as a person
//! meets it. Dukovo's root is on a disk, so that the homes have room.
//! Alice signs in at the console, as the owner, unlocks elevate there,
//! and installs two bundles whose program is window-test: one asks to
//! show windows, the other for nothing. She starts the desktop with
//! window-test in it (`window-test apps`), which is hers, says what the
//! screen shows at each step and waits. The host compares the screen
//! with that, pixel for pixel, the frames with it, and presses the space
//! bar to go on, which is the input a program's copy or paste follows,
//! as the window server asks:
//!
//! - her program's window, which copies a text and watches the
//!   clipboard;
//! - the first bundle's window in front of it, shown from its sandbox
//!   through a socket of its own. It pastes her text, and is not
//!   offered the watching of the clipboard, which it did not ask for.
//!   The second bundle's program then finds no desktop at all;
//! - the first bundle's program ends with the status that asks to be
//!   started again, as an app updated while it ran does, and `bundle
//!   run` starts it again; the second bundle's, which has no desktop,
//!   ends `bundle run` with that status (ADR 1093);
//! - the bundle's window once more, and the window server started
//!   again while it shows, as after an update of windowd: both windows
//!   are back where they were, the bundle's through the socket its
//!   runner brought to the new window server (ADR 0866), and its
//!   program is the same app there, which pastes her text again. The
//!   two come back in no fixed order, so the host waits for both and
//!   presses in the bundle's window, which is then the one in front;
//! - the window of the same program run through elevate, as root, in
//!   her desktop: in an elevated program's frame, whose bar says
//!   Administrator. It pastes her text and copies one of its own, of
//!   which her program, watching, is told nothing.
//!
//! Her program ends, the desktop with it, and her console shows again.
//!
//! The programs say their lines in the system's log, as her console's
//! terminal is not the host's to read while the desktop shows.

use display_pattern::said::{self, Said};
use window_frame::{Bar, Layout, Shape, Theme};

use super::super::*;
use super::desktop_windows::{CARD_AND_TABLET, REST, click, point};

/// The test.
pub const CASE: Case = Case {
    name: "desktop-apps",
    about: "who a program is to the desktop (ADRs 0840 to 0844): alice, signed in at the console, starts the desktop with a program of hers, whose window shows; a bundle given `display` shows a window from its sandbox through a socket of its own, pastes what her program copied and is not offered the watching of the clipboard, and a bundle without `display` finds no desktop; the first bundle's program asks to be started again and is, and the second's is not (ADR 1093); the window server is started again while the bundle's window shows, and both windows are back where they were, the bundle's through the socket its runner brought the new window server (ADR 0866), the same app with the same grants; a program run through elevate shows its window in her desktop in an elevated program's frame, pastes her text, and what it copies her program is told nothing of; the screen compared with what the programs say at every step, pixel for pixel",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    // As a normal boot: Spark starts the services, consoled, authd and
    // bundled among them.
    cmdline: "lockdep",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: CARD_AND_TABLET,
    script: desktop_apps,
    disks: DISKS,
    second: None,
};

/// Dukovo's root on a copy of the test image: a bundle that carries
/// window-test is larger than the homes of the image itself.
const DISKS: &[Disk] =
    &[Disk { label: image::ROOT_LABEL, ..btrfs_disk(Bus::Virtio, 512, ROOT, root_checked) }];

/// The size of the screen, and of the own pixels of the bundle's
/// window that shows through the restart (`window-test`'s `FRONT`),
/// which the first window server placed third: two steps of 32 pixels
/// down and to the right of the person's, in the screen's middle
/// (windowd(1)).
const SCREEN: (i32, i32) = (1024, 768);
const FRONT: (i32, i32) = (240, 160);
const PLACED: i32 = 2 * 32;

/// The frame of a window whose own pixels are `size`, and where its
/// corner is on the screen for a window placed `step` pixels down and
/// to the right of the middle.
fn framed(size: (i32, i32), step: i32) -> (Layout, (i32, i32)) {
    let layout = Layout::of(&Theme::basic(), size, Shape::Normal, Bar::Full, None);
    let corner = ((SCREEN.0 - layout.frame.w) / 2 + step, (SCREEN.1 - layout.frame.h) / 2 + step);
    (layout, corner)
}

/// Where the host presses in the bundle's window: near the lower right
/// corner of its own pixels, which the person's window does not cover
/// when it is the one in front.
fn press_in_the_app() -> (i32, i32) {
    let (layout, corner) = framed(FRONT, PLACED);
    (corner.0 + layout.surface.x + FRONT.0 - 4, corner.1 + layout.surface.y + FRONT.1 - 4)
}

/// What the first bundle asks for, as its manifest writes it.
const SHOWS: &str = r#"{"display": {"need": "required"}}"#;

/// Makes, installs and clears away the bundle `id`, whose command
/// `name` is window-test, asking for `permissions`.
fn install(vm: &mut Vm, id: &str, name: &str, permissions: &str) -> Result<(), String> {
    answer_prompt(
        vm,
        "$",
        &format!(
            "clear; cd; bundle new {id} {name} > /dev/null; cp /system/tests/posix/window-test \
             {name}/bin/{name}; sed -i 's/\"permissions\": {{}}/\"permissions\": {permissions}/' \
             {name}/manifest.json; bundle pack {name} -o {name}.dkv > /dev/null; bundle install \
             --yes {name}.dkv | grep -e windows -e installed; rm -r {name} {name}.dkv"
        ),
    )?;
    vm.expect_screen(&[&format!("installed {id} 0.1.0, for you")])
}

fn desktop_apps(vm: &mut Vm, case: &Case) -> Result<(), String> {
    owner_signs_in(vm, case)?;
    vm.expect_anywhere("bundled: 0 bundles installed; answering at /system/live/bundled/socket")?;
    // What her program runs through elevate asks for no password: the
    // desktop has the screens then, and the keys.
    unlock(vm)?;
    install(vm, "org.example.shows", "shows", SHOWS)?;
    vm.expect_screen(&["Show windows (at install)"])?;
    install(vm, "org.example.hidden", "hidden", "{}")?;
    vm.expect_screen_without("Show windows")?;

    // bundled names one launcher, made for the bundle that shows windows,
    // and ends the list.
    answer_prompt(
        vm,
        "$",
        "clear; printf 'launchers\\t%s\\n' $(id -u) | nc -U /system/live/bundled/socket | cut -f 2",
    )?;
    vm.expect_screen(&["org.example.shows/main", "end"])?;

    answer_prompt(
        vm,
        "$",
        "clear; desktop /system/tests/posix/window-test apps; echo \"desktop $?\"",
    )?;
    let mut watch = screens::Watch::of_desktop(vm);
    // The pointer starts in the screen's middle, where the windows
    // show: it rests on no frame from here on.
    watch.step(vm, "own")?;
    point(vm, REST)?;
    screens::Watch::go_on(vm)?;
    watch.steps(vm, &["app", "app-again"])?;

    // The window server is started again. Each program says when its
    // window is back, in no fixed order, and waits for no key.
    for back in ["returned", "shown"] {
        vm.expect_anywhere(&Said::Step(back.to_owned()).said_by(said::WINDOW_START))?;
    }
    // A press in the bundle's window puts it in front and gives it the
    // keys, whichever of the two showed last. The new window server's
    // pointer started in the screen's middle, as the first one's did.
    click(vm, press_in_the_app())?;
    point(vm, REST)?;
    watch.steps(vm, &["again", "elevated", "copied"])?;

    // Her program says how it went once the three it ran have ended.
    screens::desktop_program_passed(vm)?;
    vm.expect_screen(&["desktop 0"])
}

#[cfg(test)]
mod tests {
    use window_frame::Part;

    use super::*;

    #[test]
    fn the_program_ends_with_the_status_that_asks_to_be_started_again() {
        let program = include_str!("../../../../../userspace/programs/window-test/src/apps.rs");
        let status = format!("const RESTART: u8 = {};", manifest::bundle::START_AGAIN);
        assert!(program.contains(&status), "{status}");
    }

    #[test]
    fn the_press_is_in_the_bundle_s_window_where_the_person_s_does_not_cover_it() {
        let at = press_in_the_app();
        let (app, corner) = framed(FRONT, PLACED);
        assert_eq!(app.part_at(at.0 - corner.0, at.1 - corner.1), Part::Content);
        // Clear of everything the person's window draws, its shadow
        // too: its own pixels are `window-test`'s `OWN`, in the
        // screen's middle.
        let (person, corner) = framed((320, 240), 0);
        let bounds = person.bounds();
        assert!(!bounds.contains(at.0 - corner.0, at.1 - corner.1), "{at:?} in {bounds:?}");
    }
}
