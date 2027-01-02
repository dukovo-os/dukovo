// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Grants and the trusted prompt (ADR 0224), the Phase 13 exit's bundle.
//! Alice signs in, as the owner, and installs into her applications a
//! bundle that asks to read and change her documents folder and, if she
//! lets it, to use a serial port. Run the first time, it is asked about
//! on the console's bottom line, which consoled draws: A allows her
//! documents from now on, D leaves out the serial port, and the audit log
//! says so. It writes in her documents but not in her downloads, and is
//! not asked about again. It connects to no socket in her documents, where
//! her ssh-agent listens (ADR 1482). Taking the folder away while it runs
//! stops it, with what it started and is no longer its child, and so what an
//! earlier run left running when it ended (ADR 1483);
//! run again it stops at once, saying how to give the folder back. bundle
//! grant gives it her documents to read only, after the prompt's Y, and
//! bundle info shows what she said. The install says what an app that works in
//! folders of her choice can do there (ADR 1471), and she takes that away
//! whole. The power button ends it.

use super::super::*;

/// The test.
pub const CASE: Case = Case {
    name: "bundle-grants",
    about: "grants and the trusted prompt (ADR 0224): an app asks for alice's documents on its first run, A allows them from now on and D leaves out the serial port; it writes in her documents but not her downloads, and reaches no socket there (ADR 1482); bundle revoke stops it at once, with what it and an earlier run left running (ADR 1483); bundle grant gives her documents to read only after the prompt's Y; what an app does in folders of her choice is said at the install and can be taken away (ADR 1471)",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    // As a normal boot: Spark starts the services, bundled, authd and
    // consoled among them.
    cmdline: "lockdep",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: &[],
    script: bundle_grants,
    disks: &[],
    second: None,
};

/// The bundle's command: a script that writes in alice's documents and
/// downloads, and lists her documents; with `wait`, says it started in a
/// file of her documents, where her shell sees it, and waits; with `agent`,
/// asks the ssh-agent that listens there for its keys. `wait` and `leave`,
/// which ends at once, each leave a process that is no child of theirs and
/// adds to a file there every second.
const NOTES: &str = "#!/bin/sh\\nd=/users/alice/documents\\nbeats() { (exec > /dev/null 2>&1; \
                     while :; do echo x >> $d/$1; sleep 1; done &); }\\ncase $1 in wait) beats \
                     one; touch $d/started; sleep 60; echo woke; exit 0;; leave) beats two; exit \
                     0;; agent) SSH_AUTH_SOCK=$d/agent ssh-add -l; echo agent $?; exit 0;; \
                     esac\\ntouch $d/note\\necho documents $?\\ntouch \
                     /users/alice/downloads/note\\necho downloads $?\\nls $d\\n";

/// Its permissions, as its manifest writes them.
const PERMISSIONS: &str = r#"{"files.folder": {"need": "required", "folders": {"documents": "read-write"}}, "devices.serial": {"need": "optional"}, "files.in-place": {"need": "optional"}}"#;

/// What tells whether `files`, which the processes that an app left add to
/// every second, stay as they are, and how many runners are left.
pub(super) fn nothing_beats(files: &str) -> String {
    format!(
        "clear; sleep 3; before=$(cat {files} | wc -l); sleep 3; [ $before -gt 0 ] && [ $before \
         = $(cat {files} | wc -l) ] && echo they stopped; echo \"left $(pgrep -f run-started | wc \
         -l)\""
    )
}

fn bundle_grants(vm: &mut Vm, case: &Case) -> Result<(), String> {
    owner_signs_in(vm, case)?;
    vm.expect_anywhere("bundled: 0 bundles installed; answering at /system/live/bundled/socket")?;
    vm.expect_anywhere("asks for passwords on the consoles")?;
    answer_prompt(
        vm,
        "$",
        &format!(
            "clear; cd; mkdir documents downloads; bundle new org.example.notes --name Notes > \
             /dev/null; printf '{NOTES}' > notes/bin/notes; chmod 755 notes/bin/notes; sed -i \
             's/\"permissions\": {{}}/\"permissions\": {PERMISSIONS}/' notes/manifest.json; \
             bundle pack notes -o notes.dkv > /dev/null; bundle install --yes notes.dkv | grep -e \
             yours -e serial -e 'can run later' -e installed; rm -r notes notes.dkv"
        ),
    )?;
    vm.expect_screen(&[
        "Use these folders of yours: documents (read-write) (on first use)",
        "Use a serial port or USB serial device (on first use, optional)",
        "Work inside folders you choose; what it changes there can run later",
        "installed org.example.notes 0.1.0, for you",
    ])?;
    // Its first run asks, on the bottom line, which no program draws.
    answer_prompt(vm, "$", "clear; notes; echo \"status $?\"")?;
    vm.expect_screen(&["[permission] Notes (org.example", "A: always"])?;
    vm.type_text("a")?;
    vm.expect_anywhere(
        "bundled: alice allowed org.example.notes files.folder (documents=read-write), from now \
         on, on pts/",
    )?;
    vm.expect_screen(&["D: don't allow"])?;
    vm.type_text("d")?;
    vm.expect_anywhere(
        "bundled: alice did not allow org.example.notes devices.serial, from now on, on pts/",
    )?;
    // Her documents, not her downloads: the Phase 13 exit.
    vm.expect_screen(&["documents 0", "downloads 1", "note", "status 0"])?;
    // Asked once: the next run just runs.
    answer_prompt(vm, "$", "clear; notes; echo \"again $?\"")?;
    vm.expect_screen(&["documents 0", "again 0"])?;
    // Her ssh-agent, whose socket is in her documents, answers her and not
    // the app: 1 is an agent without keys, and 2 none at all.
    answer_prompt(
        vm,
        "$",
        "clear; eval $(ssh-agent -a documents/agent) > /dev/null; ssh-add -l > /dev/null; echo \
         \"hers $?\"; notes agent 2> /dev/null; ssh-agent -k > /dev/null",
    )?;
    vm.expect_screen(&["hers 1", "agent 2"])?;
    // Who runs an app goes on once it ended, whatever it left running.
    answer_prompt(
        vm,
        "$",
        "clear; notes leave | cat; echo \"left $(pgrep -f run-started | wc -l)\"",
    )?;
    vm.expect_screen(&["left 1"])?;
    // Taken away while it runs, it stops at once; run again, it stops
    // before it starts, saying how to give it back.
    answer_prompt(
        vm,
        "$",
        "clear; sh -c 'notes wait & until [ -e documents/started ]; do sleep 1; \
         done; bundle revoke org.example.notes files.folder; wait $!; echo \"status $?\"'",
    )?;
    vm.expect_screen(&[
        "took files.folder away from org.example.notes; 2 running told at once",
        "org.example.notes: stopped, as you took files.folder away from it",
        "status 143",
    ])?;
    answer_prompt(vm, "$", &nothing_beats("documents/one documents/two"))?;
    vm.expect_screen(&["they stopped", "left 0"])?;
    vm.expect_anywhere("bundled: alice took files.folder away from org.example.notes")?;
    answer_prompt(vm, "$", "clear; notes; echo \"status $?\"")?;
    vm.expect_screen(&["needs \"Use these folders of yours\" (files.folder),", "status 1"])?;
    // bundle grant gives less than it asks for, after the prompt's Y.
    answer_prompt(
        vm,
        "$",
        "clear; bundle grant org.example.notes files.folder documents=read; echo \"status $?\"",
    )?;
    vm.expect_screen(&["[permission] Give Notes (org.example.notes)", "Y: yes"])?;
    vm.type_text("y")?;
    vm.expect_screen(&["gave org.example.notes files.folder (documents=read)", "status 0"])?;
    answer_prompt(vm, "$", "clear; notes; echo \"status $?\"")?;
    vm.expect_screen(&["documents 1", "downloads 1", "note", "status 0"])?;
    // Folders that she would choose for it are not to be had from then on.
    answer_prompt(
        vm,
        "$",
        "clear; bundle revoke org.example.notes files.in-place; bundle info org.example.notes | \
         grep -e Settled -e allowed",
    )?;
    vm.expect_screen(&[
        "Settled permissions:",
        "devices.serial: not allowed, since",
        "files.folder: allowed: documents=read, since",
        "files.in-place: not allowed, since",
    ])?;
    vm.press_power_button()?;
    vm.expect("spark: every service has stopped")?;
    vm.expect("Power: `spark` asked to power off the machine; syncing the filesystems")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}
