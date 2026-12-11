// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An installed system whose other slot holds a release from before
//! apps' folders were named by their names keeps the IDs, and moves to
//! the names once that slot is gone (ADR 0930). On the installed image,
//! alice, the owner, makes the other slot a snapshot of the running one
//! through elevate, and takes from it the mark that its release reads the
//! names, as a release from before them has none; bundled, started
//! again, keeps the IDs, so that a rollback to that slot finds every app.
//! She installs org.example.notes, whose folder is then
//! applications/org.example.notes in her home, and whose data is
//! app-data/org.example.notes, where its program keeps a file. She
//! removes the other slot and starts bundled again: it moves the folder
//! to applications/notes, with a link at the ID, and the data to
//! app-data/notes, and the audit log says each move. The program then
//! reads the file it kept, and `bundle info` names the new folders. The
//! power button ends it.

use super::super::*;
use super::help_session::as_root;

pub const CASE: Case = Case {
    name: "bundle-folder-move",
    about: "an installed system whose other slot holds a release from before names keeps apps' folders by their IDs, and bundled moves them to their names at its start once that slot is gone (ADR 0930): org.example.notes, installed then into applications/org.example.notes with its data in app-data/org.example.notes, moves to applications/notes, with a link at its ID, and app-data/notes; the audit log says each move, and its program reads the file it kept",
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
/// image has none of, hold a release from before names: a snapshot of the
/// running one, `@system.a`, without the mark.
const OLDER: &str = "d=$(dirname /volumes/*/@system.a); subvolume snapshot $d/@system.a \
                     $d/@system.b > /dev/null && rm $d/@system.b/resources/bundled/folder-names";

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

/// What alice types to see her apps' folders and their data's, and where
/// `bundle info` says they are.
const FOLDERS: &str = concat!(
    "clear; echo \"applications: [$(ls applications | tr '\\n' ' ' | sed 's/ $//')]\"; ",
    "echo \"app-data: [$(ls app-data | tr '\\n' ' ' | sed 's/ $//')]\"; ",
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
            as_root(&format!("sh -c '{OLDER}'")),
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
    // With that slot gone, bundled moves them at its start.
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
    answer_prompt(vm, "$", FOLDERS)?;
    vm.expect_screen(&[
        "applications: [commands notes org.example.notes]",
        "app-data: [notes]",
        "  In /users/alice/applications/notes",
        "  Its data: /users/alice/app-data/notes",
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
