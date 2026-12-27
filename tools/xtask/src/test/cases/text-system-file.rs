// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An app changes the file of a service as an administrator (ADR 1351). The
//! app is `dukui-test mends`, which says what it gets. Its bundle asks for
//! no folder, so it has the file that alice chooses and no other. The first
//! boot sets the machine up, gives root a service that is off and alice the
//! app.
//!
//! In the second boot alice opens the service's file in the app, which hears
//! that an administrator saves it. A text with a setting that no service has
//! is stopped by `service check`, with the line it is on, and nobody is
//! asked. A good text is asked about in the trusted prompt: Escape leaves the
//! file as it was, and her password saves it, with its owner and its rights.
//! The service then runs by the file that the app wrote. Undo asks again, and
//! puts the file back byte for byte. Once root has changed the file, the
//! app's text no longer goes over it, and nobody is asked.
//!
//! Not checked here: what the prompt shows, as the screens are pixels, and a
//! file that changes while the prompt is open, a link put in its place, an
//! access list and a full disk, which the tests of authd, docd and file-job
//! check.

use super::super::*;
use super::atlas_files::{comes_up, goes_to, keys, on_the_disk_beside_work};
use super::desktop_start::{alice_has_a_desktop, prepare_untouched, start};
use super::desktop_windows::CARD_AND_TABLET;
use super::dukui_actions::disk_with;
use super::dukui_window::{LABEL, VOLUME};
use super::help_session::as_root;
use super::session_prompts::{CARD_SHOWS, next_terminal, rest_of_line};
use super::session_sign_in::{ALICE_PASSWORD, powers_off};
use crate::app::OfTheTree;

/// The app, and the file the disk has its bundle in.
const APP: &str = "org.example.mends";

/// The app's command. What the program says goes to the file `said` of the
/// app's data, which `window-test relays` passes on to the log.
const ENTRY: &str =
    "#!/bin/sh\nexec \"$(dirname \"$0\")/dukui-test\" mends \"$@\" >>\"$HOME/said\" 2>&1\n";

/// The app's `bundle.toml`.
const SAYS: &str = r#"
id = "org.example.mends"
name = "Mends"
icon = "notes"
"#;

/// Where the services' files are, and the one that the app changes: the app
/// puts "two" where the text says "one".
const SERVICES: &str = "/system/settings/spark/services";
const FILE: &str = "mended.toml";
const SERVICE: &[&str] = &[
    "# Kept as it is.",
    "service_version = 1",
    "description = \"Says one\"",
    "program = \"/system/commands/sleep\"",
    "arguments = [\"100000\"]",
    "enabled = false",
];

/// The owner and the rights of the file, which each save keeps.
const RIGHTS: &str = "root:admins 640";

const DISKS: &[Disk] = &[
    Disk { label: image::ROOT_LABEL, ..btrfs_disk(Bus::Virtio, 512, ROOT, root_checked) },
    Disk { fat: TEXT_SYSTEM_FILES, ..dukui_files_disk(96 * 1024, LABEL) },
];

/// The test.
pub const CASE: Case = Case {
    name: "text-system-file",
    about: "an app changes a service's file as an administrator (ADR 1351): a text with a mistake is stopped by service check, with its line, and nobody is asked; a good one is asked about in the trusted prompt, where Escape leaves the file as it was and alice's password saves it with its owner and rights; the service runs by it; undo asks again and puts the file back; a file that root changed since is not written over",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "lockdep",
    cpus: 2,
    // The app, docd and the prompt with its password check, beside a desktop.
    memory: "2G",
    reboot: true,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: CARD_AND_TABLET,
    script: set_up,
    disks: DISKS,
    second: Some(SecondBoot { cmdline: "lockdep", before: nothing_between, script: mends }),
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
    let lines: Vec<String> = SERVICE.iter().map(|line| format!("'{line}'")).collect();
    answer_prompt(
        vm,
        "$",
        &format!("clear; printf '%s\\n' {} >first.toml; echo \"made $?\"", lines.join(" ")),
    )?;
    vm.expect_screen(&["made 0"])?;
    // The group may read it, which alice is in as an administrator.
    let (owner, mode) = RIGHTS.split_once(' ').ok_or("the owner and the rights")?;
    let (user, group) = owner.split_once(':').ok_or("the user and the group")?;
    let copy =
        as_root(&format!("install -o {user} -g {group} -m {mode} first.toml {SERVICES}/{FILE}"));
    answer_prompt(vm, "$", &format!("clear; {copy}; echo \"put $?\""))?;
    vm.expect_screen(&["put 0"])?;
    powers_off(vm)
}

fn mends(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    let (alice, _) = alice_has_a_desktop(vm)?;
    next_terminal(vm, alice)?;
    let relays =
        as_root("/system/tests/posix/window-test relays mends /users/.app-data/1000/mends/said");
    vm.type_text(&format!("{relays} >/dev/null 2>&1 &\n"))?;
    // The keys that follow are for its window, and not for the terminal.
    comes_up(vm, |vm| start(vm, alice, "mends"))?;
    says(vm, "opens a window")?;

    keys(vm, &["ctrl-o"])?;
    goes_to(vm, SERVICES)?;
    vm.type_text(&format!("{FILE}\n"))?;
    says(vm, &format!("has {FILE}, which is AsAdministrator"))?;

    is_stopped(vm)?;
    is_saved(vm, alice)?;
    runs(vm)?;
    is_taken_back(vm, alice)?;
    is_not_written_over(vm)?;
    powers_off(vm)
}

/// Waits for the line of the app.
fn says(vm: &mut Vm, line: &str) -> Result<(), String> {
    vm.expect(&format!("mends: {line}"))
}

/// Waits until the service's file is the same as `text`, a file in alice's
/// home, and has the owner and the rights that it began with.
fn holds(vm: &mut Vm, mark: &str, text: &str) -> Result<(), String> {
    let same = format!("cmp -s {text} {SERVICES}/{FILE}");
    on_the_disk_beside_work(vm, mark, &same, &format!("stat -c '%U:%G %a' {SERVICES}/{FILE}"))?;
    vm.expect(RIGHTS)
}

/// Fails when a prompt opened since `before` prompts did.
fn nobody_was_asked(vm: &Vm, before: usize) -> Result<(), String> {
    if prompts(vm) == before {
        Ok(())
    } else {
        Err("a prompt opened for a text that is not saved".into())
    }
}

/// How many prompts the screens have shown.
fn prompts(vm: &Vm) -> usize {
    vm.log().matches("sessiond: the screens show the prompt of session").count()
}

/// A text with a mistake is told of with its line, and goes nowhere.
fn is_stopped(vm: &mut Vm) -> Result<(), String> {
    let before = prompts(vm);
    vm.press(&["ctrl-b"])?;
    says(vm, &format!("{FILE}:{}: ", SERVICE.len() + 1))?;
    let words = rest_of_line(vm)?;
    if !words.contains("discription") {
        return Err(format!("the mistake is told of as \"{words}\""));
    }
    says(vm, "not saved: 1 mistakes")?;
    nobody_was_asked(vm, before)?;
    holds(vm, "stopped", "first.toml")
}

/// Has the app ask for an administrator by `key`, and answers with `answer`.
pub(super) fn asked(vm: &mut Vm, alice: u64, key: &str, answer: &str) -> Result<(), String> {
    vm.press(&[key])?;
    vm.expect(&format!("sessiond: the screens show the prompt of session {alice}"))?;
    std::thread::sleep(CARD_SHOWS);
    if answer.is_empty() {
        vm.press(&["esc"])?;
    } else {
        vm.type_text(&format!("{answer}\n"))?;
    }
    // The app may say what came of it before the session is in front.
    vm.expect_ahead(&format!("sessiond: session {alice} is in front"))
}

/// Escape saves nothing, and the password does.
fn is_saved(vm: &mut Vm, alice: u64) -> Result<(), String> {
    asked(vm, alice, "ctrl-s", "")?;
    says(vm, "not saved: Canceled")?;
    holds(vm, "canceled", "first.toml")?;
    asked(vm, alice, "ctrl-s", ALICE_PASSWORD)?;
    says(vm, &format!("saved {FILE}"))?;
    on_the_disk_beside_work(vm, "made", "sed s/one/two/ first.toml >second.toml", "true")?;
    holds(vm, "saved", "second.toml")
}

/// Spark reads the file as it starts the service.
fn runs(vm: &mut Vm) -> Result<(), String> {
    let starts = as_root("service mended start");
    let list = "service list | grep '^mended ' | grep running | grep -c 'Says two'";
    on_the_disk_beside_work(vm, "started", &format!("{{ {starts}; }}"), list)?;
    vm.expect("1")
}

/// Undo asks as the save did.
fn is_taken_back(vm: &mut Vm, alice: u64) -> Result<(), String> {
    asked(vm, alice, "ctrl-z", ALICE_PASSWORD)?;
    says(vm, &format!("saved {FILE}"))?;
    holds(vm, "taken back", "first.toml")
}

/// What root wrote meanwhile stays, and nobody is asked for an administrator
/// to write over it.
fn is_not_written_over(vm: &mut Vm) -> Result<(), String> {
    let adds = as_root(&format!("sh -c 'echo \"# By root.\" >>{SERVICES}/{FILE}'"));
    let kept = format!("{{ {adds} && cat {SERVICES}/{FILE} >third.toml; }}");
    on_the_disk_beside_work(vm, "by root", &kept, "tail -1 third.toml")?;
    vm.expect("# By root.")?;
    let before = prompts(vm);
    vm.press(&["ctrl-s"])?;
    says(vm, "not saved: Changed")?;
    nobody_was_asked(vm, before)?;
    holds(vm, "root's stays", "third.toml")
}
