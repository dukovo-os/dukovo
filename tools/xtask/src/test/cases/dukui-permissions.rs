// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An app asks alice for the screen and for control of her mouse and keys
//! while it runs (ADR 1270). The app is `dukui-test asks`, which says what
//! it asks for and what it hears. The first boot sets the machine up and
//! gives alice the app, whose bundle names the two and a Terminal in its window.
//!
//! In the second boot alice starts the app from the Super menu, so authd
//! starts it and its window server both. A timer of the app's asks, and
//! nobody is asked. Her own key then has the card show: that bundled takes
//! the window server at its word, and that both name the app alike, is what
//! any answer but "not asked" shows. She allows the screen for this time and
//! control, which both end as her session locks; then the screen for good,
//! which `bundle revoke` ends while the app runs. She allows the Terminal for
//! good, which has no answer for one time, and refuses control, about which no
//! key of the app's asks her again. The app's key for the fonts, which nothing
//! lists yet, asks her nothing. bundled's audit log has a line for each answer.
//!
//! Not checked here: what the cards show, as the screens are pixels, which
//! windowd's host tests draw, and what an app does with a permission.

use super::super::*;
use super::atlas_files::{comes_up, keys};
use super::desktop_start::{alice_has_a_desktop, prepare_untouched, start};
use super::desktop_windows::CARD_AND_TABLET;
use super::dukui_actions::disk_with;
use super::dukui_window::{LABEL, VOLUME};
use super::help_session::as_root;
use super::session_prompts::{CARD_SHOWS, next_terminal, on_the_card};
use super::session_sign_in::{ALICE_PASSWORD, powers_off};
use crate::app::OfTheTree;

/// The app.
const APP: &str = "org.example.asks";

/// The app's command. What the program and DukUI say goes to the file `said`
/// of the app's data, which `window-test relays` passes on to the log.
const ENTRY: &str =
    "#!/bin/sh\nexec \"$(dirname \"$0\")/dukui-test\" asks \"$@\" >>\"$HOME/said\" 2>&1\n";

/// The app's `bundle.toml`.
const SAYS: &str = r#"
id = "org.example.asks"
name = "Asks"
icon = "notes"

[permissions]
"screen.capture" = { why = "Shows your screen to nobody." }
"input.control" = { why = "Moves nothing." }
"terminal" = { why = "Opens none." }
"#;

/// The keys on a card with three buttons, from the one that says no: allow
/// it for good, and for this time.
const ALLOW: &[&str] = &["left", "left", "ret"];
const ONCE: &[&str] = &["left", "ret"];
/// Allow what has no answer for one time.
const YES: &[&str] = &["left", "ret"];
/// Refuse it.
const REFUSE: &[&str] = &["ret"];

const DISKS: &[Disk] = &[
    Disk { label: image::ROOT_LABEL, ..btrfs_disk(Bus::Virtio, 512, ROOT, root_checked) },
    Disk { fat: DUKUI_PERMISSIONS_FILES, ..dukui_files_disk(96 * 1024, LABEL) },
];

/// The test.
pub const CASE: Case = Case {
    name: "dukui-permissions",
    about: "an app asks for what a person allows while it runs (ADR 1270): a timer of the app's asks nobody; alice's key has a card show, and she allows the screen and control of her mouse and keys for this time, which ends as her session locks, then the screen for good, which bundle revoke ends while the app runs; she refuses control, about which she is not asked again, and allows a Terminal in its window for good; nobody is asked for the fonts; bundled's audit log has each answer",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "lockdep",
    cpus: 2,
    memory: "2G",
    reboot: true,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: CARD_AND_TABLET,
    script: set_up,
    disks: DISKS,
    second: Some(SecondBoot { cmdline: "lockdep", before: nothing_between, script: asks }),
};

/// Makes the disk of the app's bundle.
pub fn make_disk(ctx: &Ctx, disk: &Disk, path: &Path) -> Result<(), String> {
    // The app has no commands folder: what it does is for its window alone.
    let folder = ctx.root.join("userspace/programs/dukui/dukui-test/src");
    disk_with(ctx, disk, path, OfTheTree { folder: &folder, says: SAYS }, ENTRY)
}

fn set_up(vm: &mut Vm, case: &Case) -> Result<(), String> {
    prepare_untouched(vm, case)?;
    vm.expect_anywhere(&format!("spark: mounted the FAT filesystem of vdb at {VOLUME}"))?;
    let install = format!("clear; bundle install --yes {VOLUME}/{APP}-0.1.0.dkv | tail -1");
    answer_prompt(vm, "$", &install)?;
    vm.expect_screen(&[&format!("installed {APP} 0.1.0, for you")])?;
    powers_off(vm)
}

fn asks(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    let (alice, _) = alice_has_a_desktop(vm)?;
    next_terminal(vm, alice)?;
    let relays =
        as_root("/system/tests/posix/window-test relays asks /users/.app-data/1000/asks/said");
    vm.type_text(&format!("{relays} >/dev/null 2>&1 &\n"))?;
    // The keys that follow are for its window, and not for the terminal.
    comes_up(vm, |vm| start(vm, alice, "asks"))?;
    says(vm, "opens a window")?;

    keys(vm, &["ctrl-4"])?;
    says(vm, "asks screen.capture")?;
    says(vm, "answered screen.capture NotAsked")?;

    is_asked(vm, ("ctrl-1", "screen.capture"), ONCE, "GrantedOnce")?;
    audited(vm, "allowed once", "screen.capture")?;
    is_asked(vm, ("ctrl-2", "input.control"), ONCE, "GrantedOnce")?;
    audited(vm, "allowed once", "input.control")?;
    ends_with_the_lock(vm, alice)?;
    is_asked(vm, ("ctrl-1", "screen.capture"), ALLOW, "Granted")?;
    audited(vm, "allowed", "screen.capture")?;
    // In her terminal, the window before the app's.
    keys(vm, &["alt-tab"])?;
    vm.type_text(&format!("bundle revoke {APP} screen.capture\n"))?;
    vm.expect_anywhere(&format!("bundled: alice took screen.capture away from {APP}"))?;
    says(vm, "stands screen.capture Denied")?;
    keys(vm, &["alt-tab"])?;

    // Before her no, as an app that has one waits before its next question.
    is_asked(vm, ("ctrl-5", "terminal"), YES, "Granted")?;
    audited(vm, "allowed", "terminal")?;

    is_asked(vm, ("ctrl-2", "input.control"), REFUSE, "Denied")?;
    audited(vm, "did not allow", "input.control")?;
    // She said no, so the app has its answer with no card.
    keys(vm, &["ctrl-2"])?;
    says(vm, "asks input.control")?;
    says(vm, "answered input.control Denied")?;
    keys(vm, &["ctrl-3"])?;
    says(vm, "asks fonts")?;
    says(vm, "answered fonts NotAsked")?;
    powers_off(vm)
}

/// Waits for the line of the app.
fn says(vm: &mut Vm, line: &str) -> Result<(), String> {
    vm.expect(&format!("asks: {line}"))
}

/// Has the app ask for `permission` with `key`, answers the card with `keys`
/// and waits until the app hears `state`.
fn is_asked(
    vm: &mut Vm,
    (key, permission): (&str, &str),
    answer: &[&str],
    state: &str,
) -> Result<(), String> {
    keys(vm, &[key])?;
    says(vm, &format!("asks {permission}"))?;
    on_the_card(vm, answer)?;
    says(vm, &format!("answered {permission} {state}"))
}

/// Waits for bundled's line of what alice said.
fn audited(vm: &mut Vm, how: &str, permission: &str) -> Result<(), String> {
    vm.expect_anywhere(&format!("bundled: alice {how} {APP} {permission}, on the desktop"))
}

/// What holds for this time alone is over once the session `alice` locks.
fn ends_with_the_lock(vm: &mut Vm, alice: u64) -> Result<(), String> {
    vm.press(&["meta_l-l"])?;
    vm.expect(&format!("sessiond: the screens show the lock of session {alice}"))?;
    vm.type_text(&format!("{ALICE_PASSWORD}\n"))?;
    // The app may say it before the session is unlocked, or after.
    vm.expect_ahead(&format!("sessiond: session {alice} is unlocked"))?;
    vm.expect_anywhere("asks: stands screen.capture NotAsked")?;
    vm.expect_anywhere("asks: stands input.control NotAsked")?;
    // The app's window has the keyboard again.
    std::thread::sleep(CARD_SHOWS);
    Ok(())
}

#[cfg(test)]
mod tests {
    use app_build::bundle::Bundle;

    use super::*;

    #[test]
    fn the_app_names_the_permissions_that_the_person_is_asked_for() {
        let bundle = Bundle::parse(SAYS).unwrap();
        assert_eq!(bundle.id, APP);
        let named: Vec<&str> = bundle.permissions.keys().map(String::as_str).collect();
        assert_eq!(named, ["input.control", "screen.capture", "terminal"]);
    }
}
