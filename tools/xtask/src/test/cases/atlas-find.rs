// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Finding files (ADR 1230), on a Dukovo root of Btrfs. Alice makes files at
//! her console, and search(1) has docd(8) start findd(8), which takes them
//! into her index: a folder of hers alone, which another account cannot look
//! into and an app does not see. *zeppelin* is then found by name first and
//! by what is inside after that, and not where it is hidden, made by a tool
//! or deep in a repository. A word of a letter is found as well, which a
//! process of its own reads, file-worker(8).
//!
//! Then the index keeps up: with a folder that got another name, a file that
//! came, one that went, and a folder that files.json(5) leaves out from now
//! on. A folder that is in no index is looked through, and search says so.
//! When findd is killed, the next question finds the same. Last, 3,000 files
//! more are in the index within a minute, and one of them is found at once.
//! The power button ends it.

use super::super::*;

const DISKS: &[Disk] =
    &[Disk { label: image::ROOT_LABEL, ..btrfs_disk(Bus::Virtio, 512, ROOT, root_checked) }];

/// The test.
pub const CASE: Case = Case {
    name: "atlas-find",
    about: "finding files (ADR 1230): findd takes the owner's home into an index that no other account and no app sees, and search finds a word by name and by what is inside, but not where it is hidden, made by a tool or deep in a repository; the index follows a renamed folder, new, changed and deleted files and files.json; a folder in no index is looked through; a killed findd is started again; 3,000 more files are taken in quickly, and one of them is found at once",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "lockdep",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: &[],
    script: finds,
    disks: DISKS,
    second: None,
};

/// How long findd may take to have 3,000 more names, in seconds, and how
/// long a search for one of them may, in milliseconds, with the start of
/// the command.
const TAKES: u32 = 60;
const AT_ONCE: u32 = 1500;

/// Files with the word in the name, inside, and where it is left out; and a
/// letter that only file-worker(8) can read.
const FILES: &[&str] = &[
    "mkdir -p documents/trip .hidden development/site/.git",
    "mkdir -p development/site/src development/site/target",
    "echo the zeppelin lands at noon >documents/trip/plan.txt",
    "echo 1 >\"documents/Zeppelin 2026.txt\"",
    "for at in .hidden development/site/target; do echo zeppelin >$at/zeppelin.txt; done",
    "echo zeppelin >development/site/src/airship.txt",
    "echo zeppelin >development/site/readme.txt",
    "echo application/vnd.oasis.opendocument.text >mimetype",
    "echo '<text><text:p>by balloon</text:p></text>' >content.xml",
    "zip -q0 documents/letter.odt mimetype content.xml; rm mimetype content.xml",
];

/// Waits until findd has everything it is to have, as `whole` in the shell.
const WHOLE: &str = "whole() { for i in $(seq 120); do search --status | grep -q ^Everything \
                     && break; sleep 1; done; search --status | head -1; }";

/// An app that looks for the index and the socket.
const PEEK: &str = "#!/bin/sh\\nls -d /system/state/files /system/live/authd/files 2>&1\\n\
                    echo peeked\\n";

fn asks(vm: &mut Vm, line: &str, shows: &[&str]) -> Result<(), String> {
    answer_prompt(vm, "$", &format!("clear; {line}"))?;
    vm.expect_screen(shows)
}

fn finds(vm: &mut Vm, case: &Case) -> Result<(), String> {
    owner_signs_in(vm, case)?;
    asks(vm, &format!("cd; {}; {WHOLE}; echo made $?", FILES.join("; ")), &["made 0"])?;
    asks(vm, "whole; ps -C findd -o user=,comm=", &["Everything is in the index.", "alice"])?;
    is_hers_alone(vm)?;

    let all = [
        "/users/alice/documents/Zeppelin 2026.txt",
        "/users/alice/development/site/readme.txt",
        "/users/alice/documents/trip/plan.txt",
        "found 3",
    ];
    asks(vm, "search zeppelin; echo found $(search zeppelin | wc -l)", &all)?;
    asks(
        vm,
        "echo names $(search --names zeppelin | wc -l); search '\"lands at noon\"'; search airship; \
         search balloon; search -- zeppelin -noon -2026; search hindenburg; echo status $?",
        &[
            "names 1",
            "/users/alice/documents/trip/plan.txt",
            "/users/alice/development/site/src/airship.txt",
            "/users/alice/documents/letter.odt",
            "/users/alice/development/site/readme.txt",
            "status 1",
        ],
    )?;
    keeps_up(vm)?;

    asks(
        vm,
        "mkdir /tmp/x; echo 1 >/tmp/x/zeppelin.txt; search --in /tmp/x zeppelin",
        &["search: /tmp/x is not in the index: it was looked through", "/tmp/x/zeppelin.txt"],
    )?;
    asks(
        vm,
        "pkill -KILL findd; search --names readme; sleep 5; whole; search --names readme",
        &["Everything is in the index.", "/users/alice/development/site/readme.txt"],
    )?;
    many(vm)?;

    vm.press_power_button()?;
    vm.expect("spark: every service has stopped")?;
    vm.expect("Power: `spark` asked to power off the machine; syncing the filesystems")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}

/// Nobody but alice looks into the index, and her apps do not either.
fn is_hers_alone(vm: &mut Vm) -> Result<(), String> {
    asks(
        vm,
        "ls -ld /system/state/files/1000 | tr -s ' ' | cut -d' ' -f1,3; \
         stat -c '%a %U %n' /system/live/authd/files/1000/find",
        &["drwx------ alice", "600 alice /system/live/authd/files/1000/find"],
    )?;
    asks(
        vm,
        &format!(
            "bundle new org.example.peek --name Peek >/dev/null; printf '{PEEK}' >peek/bin/peek; \
             chmod 755 peek/bin/peek; bundle pack peek -o peek.dkv >/dev/null; \
             bundle install --yes peek.dkv | tail -1; rm -r peek peek.dkv; peek"
        ),
        &[
            "installed org.example.peek 0.1.0, for you",
            "cannot access '/system/state/files': No such file or directory",
            "cannot access '/system/live/authd/files': No such file or directory",
            "peeked",
        ],
    )
}

/// The index follows what alice does, within seconds.
fn keeps_up(vm: &mut Vm) -> Result<(), String> {
    asks(
        vm,
        "mv documents/trip documents/journey; rm documents/Zeppelin*; \
         echo a dirigible >documents/journey/more.txt; sleep 10; search zeppelin; \
         search dirigible; echo found $(search zeppelin | wc -l)",
        &[
            "/users/alice/documents/journey/plan.txt",
            "/users/alice/documents/journey/more.txt",
            "found 2",
        ],
    )?;
    asks(
        vm,
        "mkdir -p .config; echo '{\"search\": {\"skip\": [\"/users/alice/documents\"]}}' >.config/files.json; \
         sleep 5; whole; search zeppelin; search --status | tail -1; \
         echo found $(search zeppelin | wc -l)",
        &[
            "/users/alice/development/site/readme.txt",
            "Left out: /users/alice/documents",
            "found 1",
        ],
    )
}

fn many(vm: &mut Vm) -> Result<(), String> {
    asks(vm, "mkdir many; for i in $(seq 3000); do : >many/$i.txt; done; echo made", &["made"])?;
    asks(
        vm,
        &format!(
            "for i in $(seq {TAKES}); do [ $(search --names --in many txt | wc -l) = 3000 ] && \
             break; sleep 1; done; echo $(search --names --in many txt | wc -l) are there"
        ),
        &["3000 are there"],
    )?;
    asks(
        vm,
        &format!(
            "s=$(date +%s%N); search --names 2999; s=$((($(date +%s%N) - s) / 1000000)); \
             echo \"found in $s ms\"; [ $s -lt {AT_ONCE} ] && echo at once"
        ),
        &["/users/alice/many/2999.txt", "at once"],
    )
}
