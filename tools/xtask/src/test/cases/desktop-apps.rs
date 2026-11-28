// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Who a program is to the desktop (ADRs 0840 to 0844), as a person
//! meets it. Dukovo's root is on a disk, so that the homes have room.
//! Alice signs in at the console, as the owner, unlocks elevate there,
//! and installs two bundles whose program is window-test: one asks to
//! show windows, the other for nothing. She starts the desktop with
//! window-test in it (`window-test apps`), which is hers, says what the
//! screen shows at each step and waits. The host compares the screen
//! with that, pixel for pixel, the frames with it:
//!
//! - her program's window, which copies a text and watches the
//!   clipboard;
//! - the first bundle's window in front of it, shown from its sandbox
//!   through a socket of its own. It pastes her text, and is not
//!   offered the watching of the clipboard, which it did not ask for.
//!   The second bundle's program then finds no desktop at all;
//! - the window of the same program run through elevate, as root, in
//!   her desktop: in an elevated program's frame, whose bar says
//!   Administrator. It pastes her text and copies one of its own, of
//!   which her program, watching, is told nothing.
//!
//! Her program ends, the desktop with it, and her console shows again.
//!
//! The programs say their lines in the system's log, as her console's
//! terminal is not the host's to read while the desktop shows.

use display_pattern::said::{self, Said, WINDOW_START};

use super::super::*;
use super::desktop_windows::{CARD_AND_TABLET, REST, point};

/// The test.
pub const CASE: Case = Case {
    name: "desktop-apps",
    about: "who a program is to the desktop (ADRs 0840 to 0844): alice, signed in at the console, starts the desktop with a program of hers, whose window shows; a bundle given `display` shows a window from its sandbox through a socket of its own, pastes what her program copied and is not offered the watching of the clipboard, and a bundle without `display` finds no desktop; a program run through elevate shows its window in her desktop in an elevated program's frame, pastes her text, and what it copies her program is told nothing of; the screen compared with what the programs say at every step, pixel for pixel",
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

    answer_prompt(
        vm,
        "$",
        "clear; desktop /system/tests/posix/window-test apps; echo \"desktop $?\"",
    )?;
    let mut watch = screens::Watch::of_desktop();
    // The pointer starts in the screen's middle, where the windows
    // show: it rests on no frame from here on.
    watch.step(vm, "own")?;
    point(vm, REST)?;
    screens::Watch::go_on(vm)?;
    watch.steps(vm, &["app", "elevated", "copied"])?;

    // Her program says how it went once the three it ran have ended.
    let passed = Said::Passed.said_by(WINDOW_START);
    if vm.expect_first(&[&passed, &said::failure(WINDOW_START)])? != 0 {
        let from = vm.cursor;
        vm.expect("\n")?;
        let why = vm.log().get(from..vm.cursor).unwrap_or_default().trim_end().to_string();
        return Err(format!("window-test failed after its last step{why}"));
    }
    vm.expect_screen(&["desktop 0"])
}
