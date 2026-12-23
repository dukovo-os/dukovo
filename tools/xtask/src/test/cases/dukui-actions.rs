// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! AI clients use an app's actions through actionsd and `actions`
//! (ADRs 1044, 1045, 1048, 1097 and 1098), where window-test is the app
//! and the clients. The first boot sets the machine up as
//! session-sign-in's does, with idle locking and the screens' timeouts
//! off, and installs the app, a bundle that alice packs. In the second she
//! signs in, opens a terminal and answers each card with the keyboard.
//!
//! One client of both revisions of the protocol, in one process, asks for
//! the app and is allowed; its query starts the app, which opens no
//! window. Its commands are asked about, declined and allowed, with their
//! undo, and relaxed on the card; so are calls by an action's ID in the
//! revision without a handshake. A sensitive query is asked about, and the
//! relaxed command that sends is asked about again after it. A long
//! command's progress and cancel pass, a resource is read and its change
//! heard of in both revisions, and a prompt is completed and got.
//!
//! What alice types at the prompt is known as hers, and `actions` is
//! refused to a script. A client that ends takes its card back, a card
//! waits while the screen is locked, a program that is not `actions` is
//! turned away, and one that reaches for the app's socket is refused by the
//! system. The app killed during a call is told of and started again. At
//! console 1 root reads the log for who did what and ends actionsd; the
//! next client starts another, which keeps the no given for good, and the
//! command `actions remove` takes the grant back.
//!
//! Each program of the terminal answers to the terminal, and the person is
//! asked about at most three new clients and apps of one owner an hour,
//! which is why one process does what needs a grant before the restart.
//!
//! Not checked here: what the cards show, as the screens are pixels, so
//! that the note a card carries after a read shows only in the card being
//! asked again; and the grant of a client that lasts across a restart, as
//! no app's sandbox reaches actionsd's socket.

use super::super::*;
use super::desktop_windows::CARD_AND_TABLET;
use super::session_prompts::{
    CARD_SHOWS, alice_in_front, by_hand, heard, number_after, on_the_card, terminal,
};
use super::session_sign_in::{ALICE_PASSWORD, DISKS, prepare};
use super::session_switching::alice_at_console;

/// The test.
pub const CASE: Case = Case {
    name: "dukui-actions",
    about: "AI clients use an app's actions through actionsd and actions (ADRs 1044, 1045, 1048, 1097, 1098): a client of each revision asks for an app, and cards ask the person before commands and sensitive queries; a relaxed answer, progress, cancel, resources with their updates and a prompt pass; what the person types is known as theirs and is refused to scripts; a card is taken back when its client ends and waits through the lock screen; a program that is not actions and one that reaches for the app's socket are refused; the app killed during a call is started again; a no for good holds after actionsd started again, and actions remove takes a grant back",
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
    second: Some(SecondBoot { cmdline: "lockdep", before: nothing_between, script: clients }),
};

/// The app's command, a script beside the program it runs.
const APP: &str = "#!/bin/sh\\nexec $(dirname $0)/window-test ai-app \"$@\"\\n";

/// The keys on a card, from the button that says no: allow it.
const ALLOW: &[&str] = &["left", "ret"];
/// Refuse it.
const REFUSE: &[&str] = &["ret"];
/// Tick the box that has the action not asked about again, and allow it.
const RELAX: &[&str] = &["left", "left", "left", "spc", "right", "right", "ret"];
/// Refuse it and stop asking.
const NEVER: &[&str] = &["right", "ret"];

/// What `actions` says to whoever did not type it.
const TYPE_IT: &str = "actions: Type this at the prompt of a terminal window yourself.";

fn set_up_first(vm: &mut Vm, case: &Case) -> Result<(), String> {
    // Zero is never, for lock_after and for both screens' times.
    prepare(vm, case, 0, &["screen-off = 0", "sign-in-screen-off = 0"])?;
    answer_prompt(
        vm,
        "$",
        &format!(
            "clear; cd; bundle new org.example.notes notes > /dev/null; cp \
             /system/tests/posix/window-test notes/bin/; printf '{APP}' > notes/bin/notes; chmod \
             755 notes/bin/notes; notes/bin/window-test mcp manifest notes/manifest.json; bundle \
             pack notes -o notes.dkv > /dev/null; bundle install --yes notes.dkv | tail -1; rm -r \
             notes notes.dkv"
        ),
    )?;
    vm.expect_screen(&["installed org.example.notes 0.1.0, for you"])?;
    vm.press_power_button()?;
    vm.expect("spark: every service has stopped")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}

/// Types `line` and Enter in the terminal.
fn types(vm: &mut Vm, line: &str) -> Result<(), String> {
    vm.type_text(&format!("{line}\n"))
}

/// Waits for the app's line that it was asked about a call of `action`,
/// and answers the card that follows with `keys`.
fn asked(vm: &mut Vm, action: &str, keys: &[&str]) -> Result<(), String> {
    heard(vm, &format!("notes: asks {action} for Terminal's client"))?;
    on_the_card(vm, keys)
}

fn clients(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    let alice = alice_in_front(vm)?;
    terminal(vm, alice)?;
    types(vm, "T=/system/tests/posix/window-test")?;
    // What the app says reaches the log through a program of alice's.
    types(vm, "$T relays ~/app-data/notes/said &")?;
    types(vm, "$T mcp first &")?;
    calls_and_cards(vm)?;
    the_person_types(vm)?;
    cards_that_wait(vm, alice)?;
    app_ends(vm)?;
    console_reads_and_restarts(vm, alice)?;
    after_the_restart(vm)?;
    vm.press_power_button()?;
    vm.expect("spark: every service has stopped")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}

/// Steps 1 to 8 of the first client.
fn calls_and_cards(vm: &mut Vm) -> Result<(), String> {
    heard(vm, "mcp: asks for notes")?;
    on_the_card(vm, ALLOW)?;
    on_the_card(vm, ALLOW)?;
    heard(vm, "mcp: has the tools of notes")?;
    heard(vm, "mcp: listed the notes")?;
    vm.expect_anywhere("notes: runs note.list for Terminal's client, 1")?;
    if vm.log().contains("notes: opens a window") {
        return Err("the query opened a window".into());
    }

    asked(vm, "note.set-pinned", ALLOW)?;
    heard(vm, "mcp: pinned, with an undo")?;
    asked(vm, "note.set-pinned", REFUSE)?;
    heard(vm, "mcp: was declined")?;
    asked(vm, "note.set-pinned", RELAX)?;
    heard(vm, "mcp: pinned again")?;
    heard(vm, "mcp: pinned with no card")?;
    // The declined one did not run.
    vm.expect_anywhere("notes: runs note.set-pinned for Terminal's client, 3")?;

    asked(vm, "note.archive", ALLOW)?;
    heard(vm, "mcp: archived by ID, with an undo")?;
    asked(vm, "note.archive", REFUSE)?;
    heard(vm, "mcp: was declined by ID")?;
    asked(vm, "note.archive", RELAX)?;
    heard(vm, "mcp: archived again")?;
    heard(vm, "mcp: archived with no card")?;

    asked(vm, "note.send", RELAX)?;
    heard(vm, "mcp: sent the first note")?;
    heard(vm, "mcp: sent the second with no card")?;
    asked(vm, "note.read", ALLOW)?;
    heard(vm, "mcp: read a sensitive note")?;
    // What it read is on this card, which is why there is one.
    asked(vm, "note.send", ALLOW)?;
    heard(vm, "mcp: sent the third after reading")?;

    asked(vm, "note.export", ALLOW)?;
    heard(vm, "mcp: canceled the export")?;
    vm.expect_anywhere("notes: cancels note.export")?;
    heard(vm, "mcp: read the resource")?;
    // The app never says what the canceled export changed. Until it does,
    // each ID may carry what the client read, so the relaxed answer for
    // this command does not cover it (ADR 1047).
    asked(vm, "note.set-pinned", ALLOW)?;
    heard(vm, "mcp: heard of the change on both")?;
    // The prompt names a note by its ID, which is in doubt still. Its card
    // is actionsd's own, of which the app hears nothing.
    heard(vm, "notes: completes a note")?;
    on_the_card(vm, ALLOW)?;
    heard(vm, "mcp: completed a prompt")
}

/// Step 9, and step 14: what alice types is hers, and others are refused.
fn the_person_types(vm: &mut Vm) -> Result<(), String> {
    by_hand(vm, "actions call request_access '{\"app\":\"notes\"}'")?;
    // The first card of hers, and the app's.
    on_the_card(vm, ALLOW)?;
    on_the_card(vm, ALLOW)?;
    by_hand(vm, "actions call notes_note_list '{}'")?;
    heard(vm, "notes: runs note.list for What you type in Terminal window")?;
    by_hand(vm, "actions")?;
    types(vm, "logger listed \"$?\"")?;
    vm.expect("alice: listed 0")?;
    by_hand(vm, "actions log --json")?;
    types(vm, "logger logged \"$?\"")?;
    vm.expect("alice: logged 0")?;
    types(vm, "logger scripted \"$(actions 2>&1)\"")?;
    vm.expect(&format!("alice: scripted {TYPE_IT}"))?;
    types(vm, "logger scripted-log \"$(actions log 2>&1)\"")?;
    vm.expect(&format!("alice: scripted-log {TYPE_IT}"))?;

    types(vm, "$T mcp direct")?;
    heard(vm, "mcp: a program of its own: Connect through the command `actions mcp`.")?;
    types(
        vm,
        "$T mcp knock /system/live/bundled/tmp/$(id -u)/org.example.notes/runtime/dukui/\
         org.example.notes.sock",
    )?;
    heard(vm, "mcp: the app's socket: permission denied")?;
    types(vm, "logger folders \"$(ls /system/state/actionsd 2>&1 | grep -c denied)\"")?;
    vm.expect("alice: folders 1")
}

/// Steps 10 and 11: a card whose client ends goes, and one waits through
/// the lock screen.
fn cards_that_wait(vm: &mut Vm, alice: u64) -> Result<(), String> {
    types(vm, "$T mcp asker &")?;
    heard(vm, "mcp: the asker asks")?;
    std::thread::sleep(CARD_SHOWS);
    types(vm, "touch ~/go-queue")?;
    heard(vm, "mcp: asks to send behind another card")?;
    heard(vm, "notes: asks note.send for Terminal's client")?;
    types(vm, "touch ~/go-stop")?;
    heard(vm, "mcp: the asker ends")?;
    // The card that was taken back says so for a moment before the next.
    std::thread::sleep(CARD_SHOWS);
    on_the_card(vm, ALLOW)?;
    heard(vm, "mcp: sent after the other card ended")?;

    types(vm, "touch ~/go-lock")?;
    heard(vm, "notes: asks note.send for Terminal's client")?;
    std::thread::sleep(CARD_SHOWS);
    vm.press(&["meta_l-l"])?;
    heard(vm, &format!("sessiond: session {alice} is locked"))?;
    heard(vm, &format!("sessiond: the screens show the lock of session {alice}"))?;
    vm.type_text(&format!("{ALICE_PASSWORD}\n"))?;
    heard(vm, &format!("sessiond: session {alice} is unlocked"))?;
    on_the_card(vm, ALLOW)?;
    heard(vm, "mcp: sent after the lock")
}

/// Steps 12 and 15's no: the app is killed during a call, and a card is
/// refused for good.
fn app_ends(vm: &mut Vm) -> Result<(), String> {
    types(vm, "touch ~/go-export")?;
    asked(vm, "note.export", ALLOW)?;
    let process = number_after(vm, "notes: exports as process ")?;
    types(vm, &format!("kill {process}"))?;
    heard(vm, "mcp: heard that the app stopped")?;
    heard(vm, "mcp: started the app again")?;

    types(vm, "touch ~/go-never")?;
    asked(vm, "note.send", NEVER)?;
    heard(vm, "mcp: was told no for good")?;
    // What only shows a note asks too, for the same reason: the exports
    // left each ID in doubt, and the app can send data out.
    asked(vm, "note.show", ALLOW)?;
    heard(vm, "mcp: done with the first client")?;
    vm.expect_anywhere("notes: opens a window")
}

/// At console 1: the log says who did what, and actionsd ends with
/// bundled(8), which root restarts. No signal reaches a program of a screen
/// session from outside it, root's neither (ADR 0214).
fn console_reads_and_restarts(vm: &mut Vm, alice: u64) -> Result<(), String> {
    vm.press(&["ctrl-alt-f1"])?;
    alice_at_console(vm)?;
    unlock(vm)?;
    answer_prompt(
        vm,
        "$",
        "clear; elevate sh -c 'cat /system/state/actionsd/*/log/*.jsonl' > ~/log; echo \"copied \
         $?\"",
    )?;
    vm.expect_screen(&["copied 0"])?;
    // Her own call is in the log as hers.
    answer_prompt(
        vm,
        "$",
        "clear; echo \"typed $(grep '\"action\":\"note.list\"' ~/log | grep -c 'What you type')\"",
    )?;
    vm.expect_screen(&["typed 1"])?;
    // The sends: all, with a relaxed answer, allowed once, and refused for
    // good. The one left went with no card.
    answer_prompt(
        vm,
        "$",
        "clear; grep '\"action\":\"note.send\"' ~/log > ~/sends; echo \"sends $(wc -l < ~/sends) \
         $(grep -c '\"answer\":\"relaxed\"' ~/sends) $(grep -c '\"answer\":\"allowed\"' \
         ~/sends) $(grep -c '\"answer\":\"never\"' ~/sends)\"",
    )?;
    vm.expect_screen(&["sends 6 1 3 1"])?;
    answer_prompt(vm, "$", "clear; elevate service bundled restart; echo \"restarted $?\"")?;
    vm.expect_screen(&["restarted 0"])?;
    heard(vm, "bundled is gone: ")?;
    heard(vm, "the service for AI clients ended: ")?;
    vm.press(&["alt-f7"])?;
    vm.expect(&format!("sessiond: session {alice} is in front"))
}

/// Steps 15 and 13: the no holds in the service started again, and `actions
/// remove` takes the grant and the no back.
fn after_the_restart(vm: &mut Vm) -> Result<(), String> {
    types(vm, "$T mcp again &")?;
    heard(vm, "mcp: asks again after the restart")?;
    on_the_card(vm, ALLOW)?;
    on_the_card(vm, ALLOW)?;
    heard(vm, "mcp: is still told no after the restart")?;
    // Alone on its line and with its answer on the terminal, or it is no
    // line the person typed (nukesh(1)).
    by_hand(vm, "actions remove \"Terminal's client\" notes")?;
    types(vm, "logger removed \"$?\"")?;
    vm.expect("alice: removed 0")?;
    types(vm, "touch ~/go-removed")?;
    heard(vm, "mcp: asks again after remove")?;
    on_the_card(vm, ALLOW)?;
    heard(vm, "mcp: has the app again")?;
    // Only what the person types takes back a no for good too, so that the
    // action asks once more.
    asked(vm, "note.send", ALLOW)?;
    heard(vm, "mcp: sent once the no was taken back")
}
