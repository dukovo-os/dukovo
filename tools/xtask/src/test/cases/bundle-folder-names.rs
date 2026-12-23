// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An app's folders are named by the last part of its ID (ADR 0930).
//! Alice signs in, as the owner, and installs bundles of her own whose
//! IDs end alike, each made by `bundle new` with a command of its own.
//! The first, org.example.notes, gets notes: its folder is
//! applications/notes in her home, and its data app-data/notes, where its
//! program keeps a file. The second, com.example.notes, gets notes-2.
//! Removed with its data kept, the first keeps its name, so
//! net.example.notes gets notes-3; installed again, the first is notes
//! once more, and its program reads the file it kept. org.example.linux
//! gets linux-2, as linux is the folder of a person's Linux files. The
//! command `bundle info` names the folders, and `ls --app` the app each
//! data folder is of. `bundle info`, `remove` and `run` take a folder's
//! name for the bundle's ID (ADR 0931). The power button ends it.

use super::super::*;
use super::help_session::as_root;

/// The test.
pub const CASE: Case = Case {
    name: "bundle-folder-names",
    about: "an app's folders are named by the last part of its ID (ADR 0930): org.example.notes gets applications/notes and app-data/notes, com.example.notes notes-2, net.example.notes notes-3 while the first is removed with its data kept, which keeps its name; installed again it is notes and reads its kept file; org.example.linux gets linux-2; bundle info and ls --app name the folders, and bundle info, remove and run take a folder's name (ADR 0931)",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    // As a normal boot: Spark starts the services, bundled among them.
    cmdline: "lockdep",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: &[],
    script: bundle_folder_names,
    disks: &[],
    second: None,
};

/// What alice types to make the bundle `id`, called `name`, whose
/// command is `command`, pack it with her developer key and install it
/// for herself. Its program says where its data is and what file it
/// kept there, and keeps one that names `id`. What it is made from goes
/// once it is installed: the test image's homes are in the root's tmpfs,
/// 1 MiB in all.
fn install(id: &str, name: &str, command: &str) -> String {
    let program = id.rsplit('.').next().unwrap_or(id);
    format!(
        "clear; cd; bundle new {id} made --name {name} > /dev/null; sed -i 's/{{ \"name\": \
         \"{program}\"/{{ \"name\": \"{command}\"/' made/manifest.json; printf '#!/bin/sh\\necho \
         home $HOME\\ncat $HOME/kept 2>/dev/null || echo nothing kept\\necho kept by {id} > \
         $HOME/kept\\n' > made/bin/{program}; chmod 755 made/bin/{program}; bundle pack made -o \
         made.dkv > /dev/null; bundle install --yes made.dkv | tail -1; rm -r made made.dkv"
    )
}

/// What alice types to see the folders in `folder` of her home, on one
/// line.
fn folders(folder: &str) -> String {
    format!("clear; echo \"{folder}: [$(ls {folder} | tr '\\n' ' ' | sed 's/ $//')]\"")
}

fn bundle_folder_names(vm: &mut Vm, case: &Case) -> Result<(), String> {
    owner_signs_in(vm, case)?;
    vm.expect_anywhere("bundled: 0 bundles installed; answering at /system/live/bundled/socket")?;
    // The first takes the last part of its ID.
    answer_prompt(vm, "$", &install("org.example.notes", "Notes", "notes"))?;
    vm.expect_screen(&["installed org.example.notes 0.1.0, for you"])?;
    answer_prompt(vm, "$", "clear; notes")?;
    vm.expect_screen(&["home /users/alice/app-data/notes", "nothing kept"])?;
    answer_prompt(vm, "$", &folders("applications"))?;
    vm.expect_screen(&["applications: [commands notes]"])?;
    // The second, with the same last part, the first number free.
    answer_prompt(vm, "$", &install("com.example.notes", "Jottings", "jottings"))?;
    vm.expect_screen(&["installed com.example.notes 0.1.0, for you"])?;
    answer_prompt(
        vm,
        "$",
        "clear; jottings; bundle info notes-2 | grep -e '  In ' -e '  Its data'",
    )?;
    vm.expect_screen(&[
        "home /users/alice/app-data/notes-2",
        "nothing kept",
        "  In /users/alice/applications/notes-2",
        "  Its data: /users/.app-data/1000/notes-2",
    ])?;
    // Removed, the first keeps its name, and its data stays.
    answer_prompt(vm, "$", "clear; bundle remove --keep-data notes | head -1")?;
    vm.expect_screen(&["removed org.example.notes 0.1.0"])?;
    answer_prompt(vm, "$", &install("net.example.notes", "Memos", "memos"))?;
    vm.expect_screen(&["installed net.example.notes 0.1.0, for you"])?;
    answer_prompt(vm, "$", "clear; bundle run notes-3")?;
    vm.expect_screen(&["home /users/alice/app-data/notes-3", "nothing kept"])?;
    // Installed again, it has its name and its data back.
    answer_prompt(vm, "$", &install("org.example.notes", "Notes", "notes"))?;
    vm.expect_screen(&["installed org.example.notes 0.1.0, for you"])?;
    answer_prompt(vm, "$", "clear; notes")?;
    vm.expect_screen(&["home /users/alice/app-data/notes", "kept by org.example.notes"])?;
    // linux is a person's Linux files' folder, never an app's.
    answer_prompt(vm, "$", &install("org.example.linux", "Penguin", "penguin"))?;
    vm.expect_screen(&["installed org.example.linux 0.1.0, for you"])?;
    answer_prompt(vm, "$", "clear; penguin")?;
    vm.expect_screen(&["home /users/alice/app-data/linux-2", "nothing kept"])?;
    answer_prompt(vm, "$", &folders("applications"))?;
    vm.expect_screen(&["applications: [commands linux-2 notes notes-2 notes-3]"])?;
    // ls names the app each data folder is of, by its manifest's name, to
    // an administrator, who alone sees them (ADR 1099).
    let data = "sh -c 'cd /users/.app-data/1000; ls -ld --app notes notes-2 notes-3 linux-2'";
    answer_prompt(vm, "$", &format!("clear; {} | tr -s ' '", as_root(data)))?;
    vm.expect_screen(&[
        "Notes data notes",
        "Jottings data notes-2",
        "Memos data notes-3",
        "Penguin data linux-2",
    ])?;
    vm.press_power_button()?;
    vm.expect("spark: every service has stopped")?;
    vm.expect("Power: `spark` asked to power off the machine; syncing the filesystems")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}
