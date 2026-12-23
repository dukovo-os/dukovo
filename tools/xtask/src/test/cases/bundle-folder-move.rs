// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An installed system whose other slot holds a release from before
//! apps' folders were named by their names keeps the IDs, and moves to
//! the names once that slot is gone (ADR 0930), and so with a release that
//! looks for apps' data in the homes (ADR 1099). On the installed image,
//! alice, the owner, makes the other slot a snapshot of the running one
//! through elevate, and takes from it the marks that its release reads the
//! names and finds the data out of the homes, as an older release has
//! neither; bundled, started again without the answer that it gave at the
//! machine's start, keeps the IDs and the homes, so that a rollback to that
//! slot finds every app and its data. She installs
//! org.example.notes, whose folder is then applications/org.example.notes
//! in her home, and whose data is app-data/org.example.notes there, where
//! its program keeps a file. She removes the other slot and starts bundled
//! again: it moves the folder to applications/notes, with a link at the
//! ID, and the data to its name. That stays in her home, as an app that runs
//! may write to it, until the machine starts, for which she removes bundled's
//! answer again: it moves to /users/.app-data/1000/notes. The audit log says
//! each move. The program then reads the file it kept, and `bundle info`
//! names the new folders. The power button ends it.

use super::super::*;
use super::help_session::as_root;

pub const CASE: Case = Case {
    name: "bundle-folder-move",
    about: "an installed system whose other slot holds a release from before names keeps apps' folders by their IDs, and bundled moves them to their names at its start once that slot is gone (ADR 0930): org.example.notes, installed then into applications/org.example.notes with its data in app-data/org.example.notes, moves to applications/notes, with a link at its ID, and its data, which such a release looks for in the home, to /users/.app-data/1000/notes (ADR 1099); the audit log says each move, and its program reads the file it kept",
    firmware: Firmware::Uefi,
    media: Media::Disk,
    cmdline: "",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Installed,
    cpu_model: None,
    qemu: &[],
    script: bundle_folder_move,
    disks: &[],
    second: None,
};

/// What a root shell runs to make the other slot, which the installed
/// image has none of, hold a release from before names and from before data
/// left the homes: a snapshot of the running one, `@system.a`, without the
/// marks.
const OLDER: &str = "d=$(dirname /volumes/*/@system.a); subvolume snapshot $d/@system.a \
                     $d/@system.b > /dev/null && rm $d/@system.b/resources/bundled/folder-names \
                     $d/@system.b/resources/bundled/app-data";

/// What a root shell runs to have bundled find its folder in `/system/live`
/// as at a start of the machine, which empties that: with no answer to where
/// apps' data is, nor a socket that says that there was one.
const FORGETS: &str = "rm /system/live/bundled/app-data /system/live/bundled/socket";

/// What a root shell runs to remove the other slot.
const GONE: &str = "subvolume delete $(dirname /volumes/*/@system.a)/@system.b > /dev/null";

/// What alice types to make `org.example.notes`, pack it with her
/// developer key and install it for herself. Its program says where its
/// data is and what file it kept there, and keeps one.
const INSTALL: &str = "clear; cd; bundle new org.example.notes > /dev/null; printf '#!/bin/sh\\necho \
                       home $HOME\\ncat $HOME/kept 2>/dev/null || echo nothing kept\\necho kept \
                       since the IDs > $HOME/kept\\n' > notes/bin/notes; chmod 755 \
                       notes/bin/notes; bundle pack notes -o notes.dkv > /dev/null; bundle \
                       install --yes notes.dkv | tail -1; rm -r notes notes.dkv";

/// What alice types to see her apps' folders and their data's in her home,
/// and where `bundle info` says they are.
const FOLDERS: &str = concat!(
    "clear; echo \"applications: [$(ls applications | tr '\\n' ' ' | sed 's/ $//')]\"; ",
    "echo \"app-data: [$(ls app-data 2> /dev/null | tr '\\n' ' ' | sed 's/ $//')]\"; ",
    "bundle info org.example.notes | grep -e '  In ' -e '  Its data'",
);

fn bundle_folder_move(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    owner_made(vm)?;
    vm.expect_anywhere("bundled: 0 bundles installed; answering at /system/live/bundled/socket")?;
    // The other slot holds a release from before names: bundled, started
    // again, keeps the IDs.
    vm.skip_output();
    answer_prompt(
        vm,
        "$",
        &format!(
            "clear; {} && {} > /dev/null; echo \"older $?\"",
            as_root(&format!("sh -c '{OLDER} && {FORGETS}'")),
            as_root("service bundled restart"),
        ),
    )?;
    vm.expect_screen(&["older 0"])?;
    vm.expect("bundled: 0 bundles installed; answering at /system/live/bundled/socket")?;
    answer_prompt(vm, "$", INSTALL)?;
    vm.expect_screen(&["installed org.example.notes 0.1.0, for you"])?;
    answer_prompt(vm, "$", "clear; notes")?;
    vm.expect_screen(&["home /users/alice/app-data/org.example.notes", "nothing kept"])?;
    answer_prompt(vm, "$", FOLDERS)?;
    vm.expect_screen(&[
        "applications: [commands org.example.notes]",
        "app-data: [org.example.notes]",
        "  In /users/alice/applications/org.example.notes",
        "  Its data: /users/alice/app-data/org.example.notes",
    ])?;
    // With that slot gone, bundled moves them to their names at its start.
    vm.skip_output();
    answer_prompt(
        vm,
        "$",
        &format!(
            "clear; {} && {} > /dev/null; echo \"gone $?\"",
            as_root(&format!("sh -c '{GONE}'")),
            as_root("service bundled restart"),
        ),
    )?;
    vm.expect_screen(&["gone 0"])?;
    vm.expect("bundled: 1 bundles installed; answering at /system/live/bundled/socket")?;
    // Said on standard output, which may reach the log in another order
    // than what it says on standard error.
    vm.expect_anywhere(
        "bundled: moved /users/alice/applications/org.example.notes to \
         /users/alice/applications/notes",
    )?;
    vm.expect_anywhere(
        "bundled: moved /users/alice/app-data/org.example.notes to /users/alice/app-data/notes",
    )?;
    // The data stays in her home until the machine starts again.
    answer_prompt(vm, "$", FOLDERS)?;
    vm.expect_screen(&["app-data: [notes]", "  Its data: /users/alice/app-data/notes"])?;
    vm.skip_output();
    let starts = format!("sh -c '{FORGETS} && service bundled restart'");
    answer_prompt(
        vm,
        "$",
        &format!("clear; {} > /dev/null; echo \"starts $?\"", as_root(&starts)),
    )?;
    vm.expect_screen(&["starts 0"])?;
    vm.expect_anywhere(
        "bundled: moved /users/alice/app-data/notes to /users/.app-data/1000/notes",
    )?;
    answer_prompt(vm, "$", FOLDERS)?;
    vm.expect_screen(&[
        "applications: [commands notes org.example.notes]",
        "app-data: []",
        "  In /users/alice/applications/notes",
        "  Its data: /users/.app-data/1000/notes",
    ])?;
    answer_prompt(
        vm,
        "$",
        "clear; echo \"link to $(readlink applications/org.example.notes)\"; notes",
    )?;
    vm.expect_screen(&["link to notes", "home /users/alice/app-data/notes", "kept since the IDs"])?;
    vm.press_power_button()?;
    vm.expect("spark: every service has stopped")?;
    vm.expect("Power: `spark` asked to power off the machine; syncing the filesystems")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}
