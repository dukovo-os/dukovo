// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The cards that ask the person before an AI client uses their apps, and
//! what the system tells the service that has them shown (ADRs 1048, 1097
//! and 1098). Dukovo has no actionsd(8) yet, so window-test stands in its
//! place and in its command's (its `actions.rs` says what each ask does).
//!
//! The first boot sets the machine up as session-sign-in's does, with
//! nothing locking by itself, installs an app of window-test's, and makes
//! the second system slot: a snapshot of the first with links to
//! window-test as `actionsd` and `actions`. The second boot, which starts
//! from that slot, is the test.
//!
//! Alice signs in at her tile, and Ctrl+Alt+T opens a terminal. The first
//! client starts the service: it has its folder, bundled, the desktop,
//! her session's number, the terminal's process and her managers' rule,
//! which is none. The kernel says who each client is: her shell in that
//! terminal, or a script in it. A line she types a key at a time is her
//! own, by the shell's word and the terminal's of a real Enter.
//!
//! A card shows, and Super+A, Left and Enter allow it. The next one shows
//! as she locks her session, shows again once she unlocks it, and Super+A
//! and Enter refuse it. Her own `ls` is refused the service's folders, and a
//! program of hers the place where apps are brought to the desktop, by the
//! window server and by authd. An app she asks for on another desktop than
//! hers is not started.
//!
//! The app, run from her shell, proposes a shortcut, which a card asks
//! her about, and ends. The key then starts it, launched by the desktop,
//! as bundled says of its process, and the app is told of the press. Once
//! it ended its process is no app, and the service has it started again.
//! The service ends, and the next client starts another, with the same
//! folder. A client at a text console of alice's is of another session.
//!
//! Not checked here, as the screens are pixels: what the cards and the
//! marks of AI clients draw, and the pointer's presses on a card, which
//! windowd's and window-frame's host tests do.

use super::super::*;
use super::desktop_windows::CARD_AND_TABLET;
use super::session_prompts::{alice_in_front, rest_of_line, terminal};
use super::session_sign_in::{ALICE_PASSWORD, DISKS, prepare};
use super::session_switching::alice_at_console;

/// The test.
pub const CASE: Case = Case {
    name: "consent-cards",
    about: "the cards that ask the person before an AI client uses their apps (ADRs 1048, 1097, 1098), with window-test in actionsd's place: in alice's screen session the first client starts the service with its folder, bundled and the desktop; the kernel names each client by the programs that started it, and a line she types is known as hers; a card is allowed and one refused with the keyboard, and a card shows again after the lock screen; an app's shortcut is asked about on a card and starts the app when it does not run, which bundled knows as launched; the service starts anew after it ended; a client in another login session is told apart",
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
    second: Some(SecondBoot { cmdline: "lockdep slot=b", before: nothing_between, script: cards }),
};

/// What a root shell runs to make the second slot, with the links.
const STAND_INS: &str = "d=$(dirname /volumes/*/@system.a); subvolume snapshot $d/@system.a \
                         $d/@system.b > /dev/null && for name in actionsd actions; do ln -s \
                         ../tests/posix/window-test $d/@system.b/commands/$name || exit 1; done";

/// The app's command, a script beside the program it runs.
const APP: &str = "#!/bin/sh\\nexec $(dirname $0)/window-test notes \"$@\"\\n";

/// How long a card may take to be on the screen and to take a key once the
/// program that asked for it says so.
const CARD_SHOWS: Duration = Duration::from_secs(3);

/// How long each key of a line typed by hand has: longer than the shell
/// takes to draw it, as two characters at once are a paste's to it.
const KEYSTROKE: Duration = Duration::from_millis(250);

fn set_up_first(vm: &mut Vm, case: &Case) -> Result<(), String> {
    // Zero is never, for lock_after and for both screens' times.
    prepare(vm, case, 0, &["screen-off = 0", "sign-in-screen-off = 0"])?;
    answer_prompt(
        vm,
        "$",
        &format!(
            "clear; cd; bundle new org.example.notes notes > /dev/null; cp \
             /system/tests/posix/window-test notes/bin/; printf '{APP}' > notes/bin/notes; chmod \
             755 notes/bin/notes; sed -i 's/\"permissions\": {{}}/\"permissions\": {{\"display\": \
             {{\"need\": \"required\"}}}}/' notes/manifest.json; bundle pack notes -o notes.dkv > \
             /dev/null; bundle install --yes notes.dkv | tail -1; rm -r notes notes.dkv"
        ),
    )?;
    vm.expect_screen(&["installed org.example.notes 0.1.0, for you"])?;
    unlock(vm)?;
    let stand_ins = format!("clear; elevate sh -c '{STAND_INS}'; echo \"stand-ins $?\"");
    answer_prompt(vm, "$", &stand_ins)?;
    vm.expect_screen(&["stand-ins 0"])?;
    vm.press_power_button()?;
    vm.expect("spark: every service has stopped")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}

/// Waits for `line` in the log, and fails at once where a stand-in says
/// that it failed.
fn heard(vm: &mut Vm, line: &str) -> Result<(), String> {
    match vm.expect_first(&[line, "window-test: FAILED"])? {
        0 => Ok(()),
        _ => {
            let failed = rest_of_line(vm)?;
            Err(format!("a stand-in failed in place of \"{line}\"{failed}"))
        }
    }
}

/// Waits for `start` in the log, and gives the number that ends its line.
fn number_after(vm: &mut Vm, start: &str) -> Result<u64, String> {
    heard(vm, start)?;
    let rest = rest_of_line(vm)?;
    rest.parse().map_err(|_| format!("no number after \"{start}\": \"{rest}\""))
}

/// Types `line` a key at a time, as a person does, and Enter.
fn by_hand(vm: &mut Vm, line: &str) -> Result<(), String> {
    for key in line.chars().chain(['\n']) {
        vm.type_text(key.encode_utf8(&mut [0; 4]))?;
        std::thread::sleep(KEYSTROKE);
    }
    Ok(())
}

/// Gives the card that shows the keyboard, which is then on the button
/// that says no, and presses `keys` there.
fn on_the_card(vm: &mut Vm, keys: &[&str]) -> Result<(), String> {
    std::thread::sleep(CARD_SHOWS);
    for key in ["meta_l-a"].iter().chain(keys) {
        vm.press(&[key])?;
        std::thread::sleep(KEYSTROKE);
    }
    Ok(())
}

fn cards(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    vm.expect("spark: started slot b, @system.b")?;
    let alice = alice_in_front(vm)?;
    let terminal = terminal(vm, alice)?;
    names_its_clients(vm, alice, terminal)?;
    asks_on_cards(vm, alice)?;
    starts_an_app(vm, alice)?;

    // Another service, which finds what the first one kept.
    vm.type_text("actions call end; actions call who\n")?;
    heard(vm, &format!("actionsd: start 2: session {alice}, terminals [{terminal}], "))?;
    heard(vm, "actionsd: a program asks here, by nukesh of terminal")?;

    // Alice at a text console, in another login session.
    vm.press(&["ctrl-alt-f1"])?;
    alice_at_console(vm)?;
    let display = format!("/system/live/authd/screens/{alice}/wayland-0");
    let asks = format!("clear; WAYLAND_DISPLAY={display} actions call who; echo \"asked $?\"");
    answer_prompt(vm, "$", &asks)?;
    vm.expect_screen(&["said", "asked 0"])?;
    heard(vm, "actionsd: a program asks elsewhere, by nukesh of ")?;

    vm.press_power_button()?;
    vm.expect("spark: every service has stopped")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}

/// The first client starts the service, which knows who asks.
fn names_its_clients(vm: &mut Vm, alice: u64, terminal: u64) -> Result<(), String> {
    // Two commands on a line, which is never one the person typed.
    vm.type_text("true; actions call who\n")?;
    heard(
        vm,
        &format!("actionsd: start 1: session {alice}, terminals [{terminal}], AI clients Allowed"),
    )?;
    heard(vm, "actionsd: a program asks here, by nukesh of terminal")?;
    vm.type_text("sh -c 'actions call who; true'\n")?;
    heard(vm, "actionsd: a program asks here, by sh of nukesh")?;
    by_hand(vm, "actions call who")?;
    heard(vm, "actionsd: a typed line: a shell that may say so true, Enter true")?;
    heard(vm, "actionsd: the person asks here, by nukesh of terminal")?;
    // Its folders are where no program of hers goes.
    vm.type_text("logger folders \"$(ls /system/state/actionsd 2>&1 | grep -c denied)\"\n")?;
    vm.expect("alice: folders 1")?;
    // Nor does one pass for an app to her desktop.
    vm.type_text("actions poses\n")?;
    heard(
        vm,
        "poser: the desktop: permission denied; authd: no authd started no app on a desktop as \
         this program",
    )?;
    vm.type_text(
        "logger elsewhere \"$(WAYLAND_DISPLAY=/tmp/wayland-0 bundle run org.example.notes 2>&1 | \
         grep -c 'on the desktop you signed in to')\"\n",
    )?;
    vm.expect("alice: elsewhere 1")
}

/// A card is allowed, and another refused after the lock screen, with the
/// keyboard.
fn asks_on_cards(vm: &mut Vm, alice: u64) -> Result<(), String> {
    vm.type_text("actions call card\n")?;
    heard(vm, "actionsd: its card shows")?;
    on_the_card(vm, &["left", "ret"])?;
    heard(vm, "actionsd: its card was answered: Allowed")?;

    vm.type_text("actions call card\n")?;
    heard(vm, "actionsd: its card shows")?;
    vm.press(&["meta_l-l"])?;
    heard(vm, &format!("sessiond: session {alice} is locked"))?;
    heard(vm, &format!("sessiond: the screens show the lock of session {alice}"))?;
    vm.type_text(&format!("{ALICE_PASSWORD}\n"))?;
    // The card comes back as the lock goes, so its program may be the first
    // to say so.
    vm.expect_ahead(&format!("sessiond: session {alice} is unlocked"))?;
    heard(vm, "actionsd: its card shows")?;
    on_the_card(vm, &["ret"])?;
    heard(vm, "actionsd: its card was answered: Refused")
}

/// The app's shortcut is allowed on a card, and starts it when it does not
/// run; and the service starts it.
fn starts_an_app(vm: &mut Vm, alice: u64) -> Result<(), String> {
    // What the app says reaches the log through a program of alice's.
    vm.type_text("/system/tests/posix/window-test relays ~/app-data/notes/said &\n")?;
    vm.type_text("bundle run org.example.notes propose\n")?;
    heard(vm, "notes: has proposed its key")?;
    on_the_card(vm, &["left", "left", "ret"])?;
    heard(vm, "notes: has the key Ctrl+Alt+N")?;
    // It ended with that, and its runner after it.
    std::thread::sleep(Duration::from_secs(2));

    vm.press(&["ctrl-alt-n"])?;
    let process = number_after(vm, "notes: runs as process ")?;
    heard(vm, "notes: is told of note, 1")?;
    let started = format!("alice started org.example.notes in screen session {alice}: process ");
    vm.expect_anywhere(&started)?;
    vm.type_text(&format!("actions call app {process}\n"))?;
    heard(vm, &format!("actionsd: process {process}: org.example.notes 0.1.0, launched"))?;
    vm.press(&["ctrl-alt-n"])?;
    heard(vm, "notes: is told of note, 2")?;
    std::thread::sleep(Duration::from_secs(2));
    vm.type_text(&format!("actions call app {process}\n"))?;
    heard(vm, &format!("process {process} is no app that authd started"))?;

    vm.type_text("actions call start org.example.notes\n")?;
    let again = number_after(vm, "notes: runs as process ")?;
    vm.type_text(&format!("actions call app {again}\n"))?;
    heard(vm, &format!("actionsd: process {again}: org.example.notes 0.1.0, launched"))
}
