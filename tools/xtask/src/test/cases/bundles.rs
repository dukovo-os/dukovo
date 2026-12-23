// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! bundled installs, seals and removes bundles (ADR 0223).
//! Alice and bob sign in as in signin. Alice makes a bundle, packs it
//! and installs it for herself: it is signed by her developer key, which
//! bundle new gave bundled, so the sheet warns of nothing; installed, it
//! is root's and read-only, and bundle list and info show it. Bob
//! installs her file only after the warning that this computer does not
//! know its key: no, then --yes. Through elevate alice installs it for
//! everyone, which binds its ID to her key for everyone: bob's own bundle
//! of that ID is refused. Removing asks about the data: alice's goes,
//! bob keeps his, and the one for everyone goes through elevate. The
//! bindings stay: bob's bundle is refused until alice, through elevate,
//! forgets everyone's and bob his own, which sets his kept data aside;
//! then it installs, and the history says both (ADR 0925). A
//! bundle bob zips by hand, with no signature, is refused, and installs
//! with --unsigned, after its warning, signed by his developer key (ADR
//! 0391). The power button ends it.

use super::super::*;

/// The test.
pub const CASE: Case = Case {
    name: "bundles",
    about: "bundled installs, seals and removes bundles (ADR 0223): alice makes, packs and installs one signed by her developer key with no warning; it is root's and read-only, and bundle list and info show it; bob installs her file only after the warning that this computer does not know its key; an administrator installs it for everyone through elevate, after which bob's own bundle of the same ID is refused; removing asks about the data, and deletes it or keeps it; the ID stays bound to her key until bundle forget forgets everyone's binding and bob's own, setting his kept data aside, and then bob's bundle installs (ADR 0925); an unsigned bundle is refused, and installs only with --unsigned, after its warning (ADR 0391)",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    // As signin: Spark starts the services, bundled among them, and
    // signintest as root, which makes bob once alice is made.
    cmdline: "lockdep -- --services --posix /system/tests/posix/signintest",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: &[],
    script: bundles,
    disks: &[],
    second: None,
};

/// Makes the test's bundle, `org.example.notes`, in the current folder,
/// and packs it into `FILE`, signed by the developer key.
fn make_bundle(file: &str) -> String {
    format!(
        "bundle new org.example.notes notes > /dev/null; echo echo notes > notes/bin/notes; chmod \
         755 notes/bin/notes; bundle pack notes -o {file} > /dev/null"
    )
}

/// A row of `bundle list`, as it lines the test's bundle up: from no
/// catalog, so with no flaws to tell (ADR 0389).
fn listed(version: &str, whose: &str, name: &str) -> String {
    format!(
        "{:17}  {:6}  {:7}  {whose:9}  {:5}  {name}",
        "org.example.notes", "notes", version, "-"
    )
}

fn bundles(vm: &mut Vm, case: &Case) -> Result<(), String> {
    owner_signs_in(vm, case)?;
    bob_signs_in(vm)?;
    vm.expect_anywhere("signintest: every check passed")?;
    vm.expect_anywhere("bundled: 0 bundles installed; answering at /system/live/bundled/socket")?;
    // Alice makes, packs and installs a bundle of her own.
    vm.press(&["alt-f1"])?;
    answer_prompt(
        vm,
        "$",
        &format!("clear; cd; {}; bundle install notes.dkv", make_bundle("notes.dkv")),
    )?;
    vm.expect_screen(&[
        "notes 0.1.0, for yourself",
        "  org.example.notes, by alice",
        "  Your developer key, which this computer trusts for you alone.",
        "  It asks for no permission.",
        "  Commands: notes",
    ])?;
    vm.expect_screen_without("Warning")?;
    answer_prompt(vm, "Install it? [y/N]", "y")?;
    vm.expect_screen(&["installed org.example.notes 0.1.0, for you"])?;
    vm.expect_anywhere(
        "bundled: alice installed org.example.notes 0.1.0 for alice, signed by key RW",
    )?;
    vm.expect_anywhere("(their developer key)")?;
    // Sealed: root's, read-only, and nothing is added.
    answer_prompt(
        vm,
        "$",
        "clear; ls -ld applications/notes | cut -c1-10; stat -c '%U %a' \
         applications/notes/bin/notes; touch applications/notes/x; echo \
         \"touch $?\"; bundle list; bundle info org.example.notes | tail -3",
    )?;
    vm.expect_screen(&[
        "dr-xr-xr-x",
        "root 555",
        "Permission denied",
        "touch 1",
        &format!("{:17}  {:6}  {:7}  {:9}  {:5}  NAME", "ID", "FOLDER", "VERSION", "FOR", "FLAWS"),
        &listed("0.1.0", "you", "notes"),
        "  Installed on ",
        "  In /users/alice/applications/notes",
        "  Its data: /users/.app-data/1000/notes",
    ])?;
    // Bob gets her file, and is warned of its key: no, then yes.
    answer_prompt(
        vm,
        "$",
        "clear; sudo cp notes.dkv /users/bob/; sudo chown bob /users/bob/notes.dkv; echo \"given $?\"",
    )?;
    answer_prompt(vm, "cp notes.dkv /users/bob/:", "queen of hearts")?;
    // Checking the password takes a while: bob looks once it is his.
    vm.expect_screen(&["given 0"])?;
    vm.press(&["alt-f2"])?;
    answer_prompt(vm, "$", "clear; cd; bundle install notes.dkv; echo \"status $?\"")?;
    vm.expect_screen(&[
        "notes 0.1.0, for yourself",
        "  Warning: this computer does not know this key.",
        "  No catalog it trusts lists this file. That the bundle comes from",
        "  alice is its own word, which nothing has checked: install it",
    ])?;
    answer_prompt(vm, "Install it? [y/N]", "n")?;
    vm.expect_screen(&["bundle: notes.dkv: not installed, as you said", "status 1"])?;
    answer_prompt(vm, "$", "clear; bundle install --yes notes.dkv | tail -1")?;
    vm.expect_screen(&["installed org.example.notes 0.1.0, for you"])?;
    vm.expect_anywhere("(a key this computer did not know)")?;
    // For everyone, through elevate: the ID is now bound to her key for
    // everyone, so bob's own bundle of that ID is refused.
    vm.press(&["alt-f1"])?;
    answer_prompt(
        vm,
        "$",
        "clear; elevate bundle install --for-everyone --yes notes.dkv | tail -1; ls -d /applications/notes",
    )?;
    vm.expect_screen(&["installed org.example.notes 0.1.0, for everyone", "/applications/notes"])?;
    vm.press(&["alt-f2"])?;
    answer_prompt(
        vm,
        "$",
        &format!(
            "clear; cd; mkdir mine; cd mine; {}; bundle install --yes mine.dkv 2> ../why; echo \
             \"status $?\"; cd; grep -q 'bound to key RW.* for everyone, since its first install' \
             why && echo 'refused: bound'",
            make_bundle("mine.dkv")
        ),
    )?;
    vm.expect_screen(&["status 1", "refused: bound"])?;
    // Removing asks about the data: alice's goes with it, bob keeps his.
    // It is in their homes, as from before apps' data left them (ADR 1099).
    vm.press(&["alt-f1"])?;
    answer_prompt(
        vm,
        "$",
        "clear; mkdir -p app-data/notes; echo kept > app-data/notes/notes; \
         bundle remove org.example.notes",
    )?;
    answer_prompt(vm, "[k]eep or [d]elete:", "d")?;
    vm.expect_screen(&["removed org.example.notes 0.1.0, and its data"])?;
    // Only the folder of its commands stays (ADR 0225).
    answer_prompt(
        vm,
        "$",
        "clear; echo \"left $( (ls app-data; ls applications; ls applications/commands) | grep \
         -cvx commands)\"; bundle list",
    )?;
    vm.expect_screen(&["left 0", &listed("0.1.0", "everyone", "notes")])?;
    vm.press(&["alt-f2"])?;
    answer_prompt(
        vm,
        "$",
        "clear; mkdir -p app-data/notes; bundle remove --keep-data org.example.notes; ls -d \
         app-data/notes",
    )?;
    vm.expect_screen(&[
        "removed org.example.notes 0.1.0",
        "its settings and data stay; a later version of it picks them up",
        "app-data/notes",
    ])?;
    vm.press(&["alt-f1"])?;
    answer_prompt(
        vm,
        "$",
        "clear; elevate bundle remove --for-everyone org.example.notes; bundle list",
    )?;
    vm.expect_screen(&["removed org.example.notes 0.1.0", "no bundles are installed"])?;
    vm.expect_anywhere("bundled: root removed org.example.notes 0.1.0 for everyone")?;
    // The bindings outlive the bundles: bob's own bundle is still refused
    // until an administrator forgets everyone's, and he his own (ADR 0925).
    vm.press(&["alt-f2"])?;
    answer_prompt(
        vm,
        "$",
        "clear; cd; bundle install --yes mine/mine.dkv 2> why; echo \"status $?\"; grep -q \
         'bound to key RW.* for everyone' why && echo 'still bound'",
    )?;
    vm.expect_screen(&["status 1", "still bound"])?;
    vm.press(&["alt-f1"])?;
    answer_prompt(vm, "$", "clear; elevate bundle forget --for-everyone org.example.notes")?;
    vm.expect_screen(&["forgot key RW", "of org.example.notes for everyone"])?;
    vm.press(&["alt-f2"])?;
    answer_prompt(
        vm,
        "$",
        "clear; bundle install --yes mine/mine.dkv 2> why; echo \"status $?\"; grep -q 'bound to \
         key RW.* here' why && echo 'bound here'; bundle forget org.example.notes; echo; test \
         ! -e app-data/notes; echo \"left his home $?\"",
    )?;
    vm.expect_screen(&[
        "status 1",
        "bound here",
        "of org.example.notes for you",
        "left his home 0",
    ])?;
    // The answer is long, and wraps: his kept data is seen where it is, by
    // an administrator.
    vm.press(&["alt-f1"])?;
    answer_prompt(vm, "$", "clear; elevate ls /users/.app-data/$(id -u bob)/.set-aside")?;
    vm.expect_screen(&["notes-2"])?;
    vm.press(&["alt-f2"])?;
    answer_prompt(
        vm,
        "$",
        "clear; bundle install --yes mine/mine.dkv | tail -1; echo \"forgotten $(bundle history \
         org.example.notes | grep -c 'forgot its key RW')\"",
    )?;
    vm.expect_screen(&["installed org.example.notes 0.1.0, for you", "forgotten 2"])?;
    // A bundle zipped by hand, with no signature: refused, then installed
    // with the override, signed by bob's developer key (ADR 0391).
    vm.press(&["alt-f2"])?;
    answer_prompt(
        vm,
        "$",
        "clear; cd; bundle new org.example.loose loose > /dev/null; printf '#!/bin/sh\\necho \
         loose ran\\n' > loose/bin/loose; chmod 755 loose/bin/loose; (cd loose && zip -qrX \
         ../loose.dkv .); bundle install --yes loose.dkv; echo \"status $?\"",
    )?;
    vm.expect_screen(&[
        "bundle: loose.dkv: it is not signed: it has no signature",
        "bundle: if you trust where it came from",
        "status 1",
    ])?;
    answer_prompt(vm, "$", "clear; bundle install --unsigned --yes loose.dkv; loose")?;
    vm.expect_screen(&[
        "loose.dkv is not signed: no publisher vouches for it",
        "signed here by your developer key RW",
        "installed org.example.loose 0.1.0, for you",
        "loose ran",
    ])?;
    vm.press_power_button()?;
    vm.expect("spark: every service has stopped")?;
    vm.expect("Power: `spark` asked to power off the machine; syncing the filesystems")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}
