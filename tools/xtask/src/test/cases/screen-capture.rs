// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An app captures what alice picks (ADR 1274). The window of the app, which
//! is `window-test meeting`, is all of one color: the app says what it is
//! told, and that its color is in the frames it is given. The first boot sets
//! the machine up and gives alice the app, whose bundle names
//! *screen.capture*.
//!
//! In the second boot alice starts the app from the Super menu. It asks for
//! the screen by itself, and nobody is asked. Her own key has the card for
//! the permission show, and after her yes the picker. She answers both, as
//! everything here, with the machine's keyboard, as no program can. She picks
//! the app's window: it is in the frames, and so is what changes in it. She
//! stops the app from the list that Super+A opens. It asks again at once by
//! itself, for nothing, and what it had of her pick stands for nothing.
//!
//! Then she shares the screen, which ends as her session locks, and does not
//! begin again as it is unlocked: her next key in the app has it go on
//! without a picker. She picks nothing in the next one. At last she takes the
//! permission back with `bundle revoke`, which ends what the app sees while it
//! runs.
//!
//! Not checked here: what the picker, the sign on the screen and the taskbar's
//! mark show, and what is left out of the frames, as the screens are pixels.
//! windowd's and desktopd's host tests draw them.

use super::super::*;
use super::atlas_files::{comes_up, keys};
use super::desktop_start::{alice_has_a_desktop, prepare_untouched, start};
use super::desktop_windows::CARD_AND_TABLET;
use super::help_session::as_root;
use super::session_prompts::{CARD_SHOWS, heard, next_terminal, on_the_card};
use super::session_sign_in::{ALICE_PASSWORD, DISKS, powers_off};

/// The app.
const APP: &str = "org.example.meeting";

/// The app's command, a script beside the program it runs.
const ENTRY: &str = "#!/bin/sh\\nexec $(dirname $0)/window-test meeting\\n";

/// What its manifest asks for.
const PERMISSIONS: &str = r#"{"display": {"need": "required"}, "screen.capture": {"need": "optional", "why": "Shows the others what you pick"}}"#;

/// The keys on the card for the permission, from the button that says no:
/// allow it for good.
const ALLOW: &[&str] = &["left", "left", "ret"];
/// The keys on the picker, from the button that says no: pick the first of
/// what is there, and share it.
const PICK: &[&str] = &["tab", "spc", "left", "left", "ret"];
/// Share nothing.
const REFUSE: &[&str] = &["ret"];

/// The test.
pub const CASE: Case = Case {
    name: "screen-capture",
    about: "an app captures what a person picks (ADR 1274), with window-test as the app: what it asks for by itself brings up no picker; alice allows it screen.capture on a card and picks its window in the picker with the keyboard, and the window and what changes in it are in the frames; she stops it from the list of Super+A, after which neither the app itself nor what it kept has it go on; the screen, which she shares next, ends as her session locks, and her key has it go on without a picker; a picker that she refuses gives nothing; bundle revoke ends what it sees while it runs",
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
    second: Some(SecondBoot { cmdline: "lockdep", before: nothing_between, script: captures }),
};

fn set_up(vm: &mut Vm, case: &Case) -> Result<(), String> {
    prepare_untouched(vm, case)?;
    answer_prompt(vm, "$", &installs())?;
    vm.expect_screen(&[&format!("installed {APP} 0.1.0, for you")])?;
    powers_off(vm)
}

/// The line that makes the app's bundle and installs it.
fn installs() -> String {
    format!(
        "clear; cd; bundle new {APP} meeting > /dev/null; cp \
         /system/tests/posix/window-test meeting/bin/; printf '{ENTRY}' > meeting/bin/meeting; \
         chmod 755 meeting/bin/meeting; sed -i 's/\"permissions\": \
         {{}}/\"permissions\": {PERMISSIONS}/' meeting/manifest.json; bundle pack meeting \
         -o meeting.dkv > /dev/null; bundle install --yes meeting.dkv | tail -1; rm -r meeting \
         meeting.dkv"
    )
}

fn captures(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    let (alice, _) = alice_has_a_desktop(vm)?;
    next_terminal(vm, alice)?;
    let relays = as_root(
        "/system/tests/posix/window-test relays meeting /users/.app-data/1000/meeting/said",
    );
    vm.type_text(&format!("{relays} >/dev/null 2>&1 &\n"))?;
    // The keys that follow are for its window, and not for the terminal.
    comes_up(vm, |vm| start(vm, alice, "meeting"))?;
    says(vm, "asks by itself")?;
    says(vm, "is told NotAllowed")?;

    keys(vm, &["1"])?;
    says(vm, "asks for screen.capture")?;
    on_the_card(vm, ALLOW)?;
    says(vm, "may capture")?;
    picks(vm, "Window")?;

    keys(vm, &["meta_l-a", "down", "ret"])?;
    says(vm, "is told Stopped")?;
    says(vm, "asks by itself")?;
    says(vm, "is told NotNow")?;
    keys(vm, &["3"])?;
    says(vm, "goes on")?;
    says(vm, "is told Gone")?;

    keys(vm, &["2"])?;
    picks(vm, "Screen")?;
    ends_with_the_lock(vm, alice)?;
    goes_on(vm)?;

    keys(vm, &["1"])?;
    says(vm, "has Window picked")?;
    on_the_card(vm, REFUSE)?;
    says(vm, "is told Canceled")?;

    goes_on(vm)?;
    // In her terminal, the window before the app's.
    keys(vm, &["alt-tab"])?;
    vm.type_text(&format!("bundle revoke {APP} screen.capture\n"))?;
    vm.expect_anywhere(&format!("bundled: alice took screen.capture away from {APP}"))?;
    says(vm, "is told TakenBack")?;
    powers_off(vm)
}

/// Waits for the line of the app.
fn says(vm: &mut Vm, line: &str) -> Result<(), String> {
    heard(vm, &format!("meeting: {line}"))
}

/// Alice picks the first `kind` that there is, and the app sees its window
/// there.
fn picks(vm: &mut Vm, kind: &str) -> Result<(), String> {
    says(vm, &format!("has {kind} picked"))?;
    on_the_card(vm, PICK)?;
    sees(vm, kind)
}

/// Alice's key has the app go on with the screen, for which she picks
/// nothing.
fn goes_on(vm: &mut Vm) -> Result<(), String> {
    keys(vm, &["3"])?;
    says(vm, "goes on")?;
    sees(vm, "Screen")
}

fn sees(vm: &mut Vm, kind: &str) -> Result<(), String> {
    says(vm, &format!("is given a {kind}"))?;
    says(vm, "sees its window")?;
    says(vm, "sees its window change")
}

/// What the app sees is over once the session `alice` locks, and stays so
/// when it is unlocked.
fn ends_with_the_lock(vm: &mut Vm, alice: u64) -> Result<(), String> {
    vm.press(&["meta_l-l"])?;
    // The app and sessiond say theirs in an order of their own.
    vm.expect_ahead(&format!("sessiond: the screens show the lock of session {alice}"))?;
    says(vm, "is told Away")?;
    vm.type_text(&format!("{ALICE_PASSWORD}\n"))?;
    vm.expect(&format!("sessiond: session {alice} is unlocked"))?;
    // The app's window has the keyboard again.
    std::thread::sleep(CARD_SHOWS);
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use super::*;

    #[test]
    fn the_app_s_permissions_go_through_the_shell_and_sed_as_they_are() {
        let line = installs();
        let sed = line.split("; ").find(|part| part.starts_with("sed ")).unwrap();
        // The shell is given a file of what `bundle new` writes.
        let folder = std::env::temp_dir().join(format!("screen-capture-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("meeting")).unwrap();
        let manifest = folder.join("meeting/manifest.json");
        std::fs::write(&manifest, "{\"id\": \"a\", \"permissions\": {}}\n").unwrap();
        let ran = Command::new("sh").args(["-c", sed]).current_dir(&folder).status();
        let written = std::fs::read_to_string(&manifest).unwrap();
        std::fs::remove_dir_all(&folder).unwrap();
        assert!(ran.unwrap().success());
        let written: serde_json::Value = serde_json::from_str(&written).unwrap();
        let asked: serde_json::Value = serde_json::from_str(PERMISSIONS).unwrap();
        assert_eq!(written["permissions"], asked);
    }
}
