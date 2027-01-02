// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! AI clients use an app's actions through actionsd and `actions`
//! (ADRs 1044, 1045, 1048, 1097 and 1098). The app is the DukUI app of
//! notes, `dukui-test sample`, packed as `org.example.notes` with the
//! manifest that the bundle build makes from its `commands/` and `skills/`,
//! and the clients are window-test's. The first boot sets the machine up as
//! session-sign-in's does, with idle locking and the screens' timeouts off,
//! and installs the app from the test's disk. In the second alice signs in,
//! opens a terminal and answers each card with the keyboard.
//!
//! One client of both revisions of the protocol, in one process, asks for
//! the app and is allowed; its query starts the app, which opens no window
//! and is waited for while its notes load. Its commands are asked about,
//! declined and allowed, with their undo, and relaxed on the card; so are
//! calls by an action's ID in the revision without a handshake. A sensitive
//! query is asked about, and the relaxed command that sends is asked about
//! again after it. A long command's progress and cancel pass, a resource is
//! read and its change heard of in both revisions, a prompt is completed and
//! got, and a command answers with a value.
//!
//! What alice types at the prompt is known as hers, and `actions` is
//! refused to a script. A client that ends takes its card back, a card
//! waits while the screen is locked, a program that is not `actions` is
//! turned away, and one that reaches for the app's socket is refused by the
//! system. The app killed during a call is told of and started again, and
//! what the call may have changed is asked about again. In the window that
//! alice then opens, a command whose chain reaches one that is asked about
//! each time is held for a second card, and one that leaves a permission out
//! of its `uses` is refused, as the app's log says. The app has a note to
//! send that this client had changed, and asks for its own card, on which
//! alice always allows it: the next such note goes with no card. She closes
//! the app, the client's query starts it with no window, and its call for
//! what the window shows opens the window behind her terminal.
//!
//! At console 1 root reads the log for who did what and ends actionsd. The
//! app, which alice closed, is then started by her with another note to send
//! that the client had changed, and asks for its own card with no client
//! connected. The next client starts another actionsd, which keeps the no
//! given for good; its call is answered with the window minimized, the
//! command `actions remove` takes the grant back, and a call that names no
//! window skips a private one.
//!
//! The app can send data out, so what a client read or wrote may leave
//! through it, and the ID of a note that a client changed carries data
//! (section 43.5 of the design). Each step that is to need no card names a
//! note that no client had changed, and each that needs one says why.
//!
//! Each program of the terminal answers to the terminal, and the person is
//! asked about at most three new clients and apps of one owner an hour,
//! which is why one process does what needs a grant before the restart.
//!
//! Not checked here: what the cards show, as the screens are pixels, so
//! that the note a card carries after a read shows only in the card being
//! asked again, and "Always allow" only in the log and in the next note that
//! goes; the grant of a client that lasts across a restart, as no
//! app's sandbox reaches actionsd's socket; and the official SDKs as
//! clients, which the disks of this tree do not carry.

use super::super::*;
use super::desktop_windows::CARD_AND_TABLET;
use super::dukui_window::{LABEL, VOLUME};
use super::help_session::as_root;
use super::session_prompts::{
    CARD_SHOWS, alice_in_front, by_hand, heard, number_after, on_the_card, terminal,
};
use super::session_sign_in::{ALICE_PASSWORD, prepare};
use super::session_switching::alice_at_console;
use crate::app::OfTheTree;

/// The file the disk has the app's bundle in.
const BUNDLE_FILE: &str = "org.example.notes-0.1.0.dkv";

/// Where `dukui-test` is built for the apps it is.
const TARGET: &str = "programs-sample";

/// The app's command. What the program and DukUI say goes to the file
/// `said` of the app's data, which `window-test relays` passes on: the
/// standard output of an app that is started for a client is nowhere.
const ENTRY: &str =
    "#!/bin/sh\nexec \"$(dirname \"$0\")/dukui-test\" sample \"$@\" >>\"$HOME/said\" 2>&1\n";

/// The app's `bundle.toml`.
const SAYS: &str = r#"
id = "org.example.notes"
name = "Notes"
icon = "notes"

[actions]
description = "Keeps your notes."
kinds = ["notes"]
"#;

const DUKUI_ACTIONS_DISKS: &[Disk] = &[
    Disk { label: image::ROOT_LABEL, ..btrfs_disk(Bus::Virtio, 512, ROOT, root_checked) },
    Disk { fat: DUKUI_ACTIONS_FILES, ..dukui_files_disk(96 * 1024, LABEL) },
];

/// The test.
pub const CASE: Case = Case {
    name: "dukui-actions",
    about: "AI clients use a DukUI app's actions through actionsd and actions (ADRs 1044, 1045, 1048, 1097, 1098): a client of each revision asks for the app, its query starts the app with no window and waits for it to load, and cards ask the person before commands and sensitive queries; a relaxed answer, progress, cancel, resources with their updates, a prompt and a returned value pass; what the person types is known as theirs and is refused to scripts; a card is taken back when its client ends and waits through the lock screen; a program that is not actions and one that reaches for the app's socket are refused; the app killed during a call is started again; a chain that reaches a command asked about each time is held for its own card, and one that leaves a permission out of its uses is refused; the app asks for a card of its own before it sends a note a client changed, which can be always allowed while that client runs, and also with no client connected; a call for what only a window shows opens the first window of an app that runs with none; a call is answered with the window minimized and one that names no window skips a private one; a no for good holds after actionsd started again, and actions remove takes a grant back",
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
    disks: DUKUI_ACTIONS_DISKS,
    second: Some(SecondBoot { cmdline: "lockdep", before: nothing_between, script: clients }),
};

/// The keys on a card, from the button that says no: allow it.
pub(super) const ALLOW: &[&str] = &["left", "ret"];
/// Refuse it.
pub(super) const REFUSE: &[&str] = &["ret"];
/// Tick the box that has the action not asked about again, and allow it.
const RELAX: &[&str] = &["left", "left", "left", "spc", "right", "right", "ret"];
/// Refuse it and stop asking.
const NEVER: &[&str] = &["right", "ret"];
/// Always allow what the app's own work wants. The card of such work has
/// "Always allow" between "Allow" and "Don't allow" while each client that
/// changed what it is about runs and may use the app, and else the buttons
/// of every card.
const ALWAYS: &[&str] = &["left", "ret"];

/// How long after the app says that it queued a message its card may take:
/// the outbox's timer, and the service that the app asks for, which starts.
const SERVICE_COMES: Duration = Duration::from_secs(12);

/// What `actions` says to whoever did not type it.
const TYPE_IT: &str = "actions: Type this at the prompt of a terminal window yourself.";

/// Makes the disk of the app's bundle.
pub fn make_disk(ctx: &Ctx, disk: &Disk, path: &Path) -> Result<(), String> {
    let folder = ctx.root.join("userspace/programs/dukui/dukui-test");
    disk_with(ctx, disk, path, OfTheTree { folder: &folder, says: SAYS }, ENTRY)
}

/// Makes `disk` at `path` with the bundle of the app `of`, which is a mode of
/// `dukui-test` that the script `entry` runs: builds the program for Dukovo
/// and packs it, as `ob app` packs an app's folder.
pub(super) fn disk_with(
    ctx: &Ctx,
    disk: &Disk,
    path: &Path,
    of: OfTheTree<'_>,
    entry: &str,
) -> Result<(), String> {
    let toolchain = crate::ports::find_toolchain(ctx).map_err(|err| err.to_string())?;
    let target = ctx.target.join(TARGET);
    userspace::forget_stale_programs_in(ctx, &toolchain, &target).map_err(|err| err.to_string())?;
    let mut cmd = userspace::std_cargo(ctx, "build", &toolchain).map_err(|err| err.to_string())?;
    cmd.env("CARGO_TARGET_DIR", &target).args(["--release", "-p", "dukui-test"]);
    process::run(ctx, &mut cmd).map_err(|err| err.to_string())?;

    let mut mkfs = std::process::Command::new(fat_tool("mkfs.fat"));
    mkfs.args(["-F", "32", "-n", disk.label, "-i", "4f525449", "-C"])
        .arg(path)
        .arg(disk.kib.to_string());
    host_tool(&mut mkfs)?;
    one_more(ctx, path, of, entry)
}

/// Puts one more bundle on the disk at `path` that [`disk_with`] made.
pub(super) fn one_more(
    ctx: &Ctx,
    path: &Path,
    of: OfTheTree<'_>,
    entry: &str,
) -> Result<(), String> {
    let target = ctx.target.join(TARGET);
    let program = target.join(userspace::STD_TARGET_NAME).join("release").join("dukui-test");
    let script = target.join("entry");
    std::fs::write(&script, entry).map_err(|err| format!("writing {}: {err}", script.display()))?;
    let bundle = crate::app::bundle_of_the_tree(ctx, of, &script, &program)
        .map_err(|err| err.to_string())?;
    let mut copy = std::process::Command::new("mcopy");
    copy.arg("-i").arg(path).arg(bundle).arg("::/");
    host_tool(&mut copy).map(drop)
}

fn set_up_first(vm: &mut Vm, case: &Case) -> Result<(), String> {
    // Zero is never, for lock_after and for both screens' times.
    prepare(vm, case, 0, &["screen-off = 0", "sign-in-screen-off = 0"])?;
    vm.expect_anywhere(&format!("spark: mounted the FAT filesystem of vdb at {VOLUME}"))?;
    answer_prompt(
        vm,
        "$",
        &format!("clear; bundle install --yes {VOLUME}/{BUNDLE_FILE} | tail -1"),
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

/// Waits for the client's line that it is about to call `action`, which the
/// person is asked about, and answers the card with `keys`.
fn asked(vm: &mut Vm, action: &str, keys: &[&str]) -> Result<(), String> {
    heard(vm, &format!("mcp: asks {action}"))?;
    on_the_card(vm, keys)
}

fn clients(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    let alice = alice_in_front(vm)?;
    terminal(vm, alice)?;
    types(vm, "T=/system/tests/posix/window-test")?;
    // The app says what happens in its own data, which none of alice's
    // programs reaches (ADR 1099): one that runs as root passes it on to
    // the log. It has no terminal, so it runs beside what is typed there.
    let relays = as_root("$T relays notes /users/.app-data/1000/notes/said");
    types(vm, &format!("{relays} > /dev/null 2>&1 &"))?;
    types(vm, "$T mcp first &")?;
    calls_and_cards(vm)?;
    the_person_types(vm)?;
    cards_that_wait(vm, alice)?;
    app_ends(vm)?;
    chains(vm)?;
    always_allowed(vm)?;
    shows_with_no_window(vm)?;
    console_reads_and_restarts(vm, alice)?;
    own_card(vm)?;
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
    vm.expect_anywhere("notes: answers note.list")?;
    // The call started the app and waited while its notes loaded.
    let at = |line: &str| vm.log().find(line);
    if !matches!((at("notes: loaded"), at("notes: answers note.list")), (Some(a), Some(b)) if a < b)
    {
        return Err("the query was answered before the notes were loaded".into());
    }
    if vm.log().contains("notes: opens a window") {
        return Err("the query opened a window".into());
    }

    // A change asks each time, until the person relaxes it on the card.
    asked(vm, "note.set-pinned", ALLOW)?;
    heard(vm, "mcp: pinned, with an undo")?;
    asked(vm, "note.set-pinned", REFUSE)?;
    heard(vm, "mcp: was declined")?;
    asked(vm, "note.set-pinned", RELAX)?;
    heard(vm, "mcp: pinned again")?;
    // Of a note that no client changed, whose ID says nothing.
    heard(vm, "mcp: pinned with no card")?;
    // The declined one did not run.
    vm.expect_anywhere("notes: runs note.set-pinned for Terminal's client, 3")?;

    // Another change, which nobody relaxed.
    asked(vm, "note.archive", ALLOW)?;
    heard(vm, "mcp: archived by ID, with an undo")?;
    asked(vm, "note.archive", REFUSE)?;
    heard(vm, "mcp: was declined by ID")?;
    asked(vm, "note.archive", RELAX)?;
    heard(vm, "mcp: took the note back")?;
    heard(vm, "mcp: archived with no card")?;

    asked(vm, "note.send", RELAX)?;
    heard(vm, "mcp: sent the first note")?;
    // It carries words, and the client read nothing since the yes.
    heard(vm, "mcp: sent the second with no card")?;
    // A sensitive query asks.
    asked(vm, "note.read", ALLOW)?;
    heard(vm, "mcp: read a sensitive note")?;
    // What it read is on this card, which is why there is one.
    asked(vm, "note.send", ALLOW)?;
    heard(vm, "mcp: sent the third after reading")?;

    // The first export.
    asked(vm, "note.export", ALLOW)?;
    heard(vm, "mcp: canceled the export")?;
    vm.expect_anywhere("notes: cancels note.export")?;
    // The app said that the export changed nothing. So the client pins a
    // note that none changed, on the relaxed answer, and gets the prompt
    // about another, both with no card.
    heard(vm, "mcp: read the resource")?;
    heard(vm, "mcp: heard of the change on both")?;
    heard(vm, "mcp: completed a prompt")?;
    // The first new note.
    asked(vm, "note.new", ALLOW)?;
    heard(vm, "mcp: made a note")
}

/// Step 9, and step 14: what alice types is hers, and others are refused.
fn the_person_types(vm: &mut Vm) -> Result<(), String> {
    by_hand(vm, "actions call request_access '{\"app\":\"notes\"}'")?;
    // The first card of hers, and the app's.
    on_the_card(vm, ALLOW)?;
    on_the_card(vm, ALLOW)?;
    by_hand(vm, "actions call notes_note_list '{}'")?;
    heard(vm, "notes: answers note.list")?;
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
    // The app has made the words of its card by then.
    std::thread::sleep(CARD_SHOWS);
    types(vm, "touch ~/go-stop")?;
    heard(vm, "mcp: the asker ends")?;
    // The card that was taken back says so for a moment before the next,
    // which asks because the client read since it was relaxed.
    std::thread::sleep(CARD_SHOWS);
    on_the_card(vm, ALLOW)?;
    heard(vm, "mcp: sent after the other card ended")?;

    types(vm, "touch ~/go-lock")?;
    heard(vm, "mcp: asks to send before the lock")?;
    std::thread::sleep(CARD_SHOWS);
    vm.press(&["meta_l-l"])?;
    heard(vm, &format!("sessiond: session {alice} is locked"))?;
    heard(vm, &format!("sessiond: the screens show the lock of session {alice}"))?;
    vm.type_text(&format!("{ALICE_PASSWORD}\n"))?;
    heard(vm, &format!("sessiond: session {alice} is unlocked"))?;
    // For the same reason as the one before.
    on_the_card(vm, ALLOW)?;
    heard(vm, "mcp: sent after the lock")
}

/// Steps 12 and 15's no: the app is killed during a call, and a card is
/// refused for good.
fn app_ends(vm: &mut Vm) -> Result<(), String> {
    types(vm, "touch ~/go-export")?;
    // Allowed once before, and not relaxed.
    asked(vm, "note.export", ALLOW)?;
    let process = number_after(vm, "notes: exports as process ")?;
    types(vm, &format!("kill -9 {process}"))?;
    heard(vm, "mcp: heard that the app stopped")?;
    heard(vm, "mcp: started the app again")?;

    // Which notes the export changed is not known, so the answer that
    // relaxed this command does not cover it (ADR 1047), though no client
    // is known to have changed the note, and a prompt that names another
    // such note asks too, on a card of actionsd's own.
    asked(vm, "note.set-pinned", ALLOW)?;
    heard(vm, "mcp: pinned what the export left in doubt")?;
    asked(vm, "notes_note_summarize", ALLOW)?;
    heard(vm, "mcp: got the prompt after the export")?;

    types(vm, "touch ~/go-never")?;
    // The client read since it was relaxed.
    asked(vm, "note.send", NEVER)?;
    heard(vm, "mcp: was told no for good")
}

/// The window alice opens of the app that runs for the client, behind her
/// terminal: what only shows a note is asked about, a chain is held or
/// refused, and the app has something to send.
fn chains(vm: &mut Vm) -> Result<(), String> {
    types(vm, "bundle run org.example.notes; sleep 3; touch ~/go-show")?;
    vm.expect_anywhere("notes: opens a window")?;
    // What only shows a note asks too, for the same reason: the export left
    // each ID in doubt, and the app can send data out.
    asked(vm, "list.show", ALLOW)?;
    heard(vm, "mcp: showed a note")?;
    vm.expect_anywhere("notes: shows Trip")?;

    // The window's command is a change, which is relaxed here. What it
    // reaches is always asked about, so it is held for a card of its own
    // each time (section 43.4).
    asked(vm, "list.publish-shown", RELAX)?;
    heard(vm, "notes: publishes what the list window shows")?;
    on_the_card(vm, ALLOW)?;
    heard(vm, "mcp: published with a second card")?;
    heard(vm, "mcp: asks list.publish-shown again")?;
    heard(vm, "notes: publishes what the list window shows")?;
    on_the_card(vm, ALLOW)?;
    heard(vm, "mcp: published with the held card alone")?;
    vm.expect_anywhere("notes: publishes note 2 for Terminal's client")?;

    // A change, asked about for the first time.
    asked(vm, "note.backup", ALLOW)?;
    heard(vm, "mcp: was refused the backup")?;
    vm.expect_anywhere("outbox.deliver may not run in the chain that")
}

/// The app sends notes that the client had changed by itself, from its
/// timer, and asks for a card of its own. The client runs still, so the
/// person can always allow it: the next note that the same command had
/// changed goes with no card, as the client reads nothing in between.
fn always_allowed(vm: &mut Vm) -> Result<(), String> {
    types(vm, "bundle run org.example.notes notes://send/2")?;
    heard(vm, "notes: queues a message for Bo")?;
    std::thread::sleep(SERVICE_COMES);
    on_the_card(vm, ALWAYS)?;
    heard(vm, "notes: sends Train at nine")?;
    types(vm, "bundle run org.example.notes notes://send/3")?;
    heard(vm, "notes: queues a message for Bo")?;
    heard(vm, "notes: sends Water the roses")
}

/// The app that a query started has no window, and what only a window shows
/// opens the first one, behind the terminal, which keeps the keyboard.
fn shows_with_no_window(vm: &mut Vm) -> Result<(), String> {
    closes_the_app(vm)?;
    types(vm, "touch ~/go-list")?;
    heard(vm, "mcp: started the app with no window")?;
    // The export left the ID in doubt still, and the client had pinned the
    // note.
    asked(vm, "list.show", ALLOW)?;
    heard(vm, "mcp: showed a note in the first window")?;
    heard(vm, "mcp: done with the first client")?;
    vm.expect_anywhere("notes: shows Garden")?;
    let last = |line: &str| vm.log().rfind(line);
    let lines = ["notes: answers note.list", "notes: opens a window", "notes: shows Garden"];
    let [Some(listed), Some(opened), Some(shown)] = lines.map(last) else {
        return Err("the app did not say what it did".into());
    };
    if !(listed < opened && opened < shown) {
        return Err("the window was not opened for the call that shows a note".into());
    }
    types(vm, "logger behind")?;
    vm.expect("alice: behind")?;
    closes_the_app(vm)
}

/// The app ends with its window, after it wrote its notes and marks.
fn closes_the_app(vm: &mut Vm) -> Result<(), String> {
    types(vm, "bundle run org.example.notes notes://close")?;
    std::thread::sleep(CARD_SHOWS);
    Ok(())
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
    // The app's own card, which alice always allows, and no other.
    answer_prompt(
        vm,
        "$",
        "clear; echo \"always $(grep '\"answer\":\"always\"' ~/log | grep -c 'Send: Trip')\"",
    )?;
    vm.expect_screen(&["always 1"])?;
    answer_prompt(vm, "$", "clear; elevate service bundled restart; echo \"restarted $?\"")?;
    vm.expect_screen(&["restarted 0"])?;
    heard(vm, "bundled is gone: ")?;
    heard(vm, "the service for AI clients ended: ")?;
    vm.press(&["alt-f7"])?;
    vm.expect(&format!("sessiond: session {alice} is in front"))
}

/// The app, started by alice with a note to send that the client changed,
/// asks for a card of its own, with no client connected, and sends at her
/// yes. The client ended and nobody knows it any more, so what she always
/// allowed ended with it, and the card has no "Always allow". Its window
/// then goes where no call finds it in front.
fn own_card(vm: &mut Vm) -> Result<(), String> {
    types(vm, "bundle run org.example.notes notes://send/1 &")?;
    heard(vm, "notes: queues a message for Bo")?;
    std::thread::sleep(SERVICE_COMES);
    on_the_card(vm, ALLOW)?;
    heard(vm, "notes: sends Milk and bread")?;
    std::thread::sleep(CARD_SHOWS);
    // The window has the keyboard, which the terminal then has again.
    vm.press(&["meta_l-down"])?;
    std::thread::sleep(CARD_SHOWS);
    Ok(())
}

/// Steps 15 and 13: the no holds in the service started again, and `actions
/// remove` takes the grant and the no back.
fn after_the_restart(vm: &mut Vm) -> Result<(), String> {
    types(vm, "$T mcp again &")?;
    heard(vm, "mcp: asks again after the restart")?;
    on_the_card(vm, ALLOW)?;
    on_the_card(vm, ALLOW)?;
    heard(vm, "mcp: answered with the window minimized")?;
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
    // What the person types takes back the no for good too, so that the
    // action asks once more.
    asked(vm, "note.send", ALLOW)?;
    heard(vm, "mcp: sent once the no was taken back")?;

    // The private window is used last, and a call that names no window
    // goes to the list's.
    types(vm, "bundle run org.example.notes notes://private; sleep 3; touch ~/go-private")?;
    heard(vm, "mcp: sorted with no window named")?;
    vm.expect_anywhere("notes: sorts the list window")?;
    if vm.log().contains("notes: sorts the private window") {
        return Err("a call reached the private window".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use serde_json::Value;

    use super::*;

    /// The `actions` of the app's manifest, as the bundle build makes them.
    fn actions() -> Value {
        let folder =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../userspace/programs/dukui/dukui-test");
        let says = app_build::bundle::Bundle::parse(SAYS).unwrap();
        let template = manifest::bundle::template(&says.id, &says.name, "alice", "MIT").replace(
            "\"permissions\": {}",
            "\"permissions\": {\"display\": {\"need\": \"required\"}}",
        );
        let text = crate::bundles::actions::add(&folder, &template, &says.actions, &[]).unwrap();
        manifest::bundle::from_json(&text).unwrap();
        serde_json::from_str::<Value>(&text).unwrap()["actions"].take()
    }

    /// The action `id` of `actions`.
    fn action<'a>(actions: &'a Value, id: &str) -> &'a Value {
        let list = actions["list"].as_array().unwrap();
        list.iter().find(|action| action["id"] == id).unwrap_or_else(|| panic!("no {id}"))
    }

    #[test]
    fn each_action_of_the_app_has_the_risk_the_test_expects() {
        let actions = actions();
        for (id, risk) in [
            ("note.list", "read"),
            ("note.title", "read"),
            ("note.read", "sensitive"),
            ("note.set-pinned", "change"),
            ("note.send", "change"),
            ("note.publish", "change"),
            ("note.delete", "destructive"),
            ("note.wipe", "confirm"),
            ("list.sort", "view"),
            ("list.show", "view"),
        ] {
            assert_eq!(action(&actions, id)["risk"], risk, "{id}");
        }
        assert_eq!(action(&actions, "note.publish")["always_ask"], true);
        assert_eq!(action(&actions, "note.export")["long"], true);
        assert_eq!(action(&actions, "note.send")["uses"][0], "network.outbound");
    }

    #[test]
    fn the_app_offers_what_is_private_to_it_to_nobody_and_ships_its_skill() {
        let actions = actions();
        let list = actions["list"].as_array().unwrap();
        for id in ["note.loaded", "outbox.flush", "outbox.queue", "list.opened"] {
            assert!(list.iter().all(|action| action["id"] != id), "{id}");
        }
        assert_eq!(action(&actions, "note.lock")["scriptable"], false);
        assert_eq!(actions["skills"][0]["name"], "notes-review");
        assert_eq!(actions["sends_out"], true);
    }
}
