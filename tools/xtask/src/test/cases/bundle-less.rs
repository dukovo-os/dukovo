// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An app starts programs with less than it has itself (ADR 1472). Alice signs
//! in, as the owner, and installs a bundle whose command is *less-test*
//! (userspace/programs/less-test), which may use all of her files. She has a
//! script in her home, one in `~/.ssh`, and the folders `.config`, `.local`
//! and `work`.
//!
//! As the app, started at her terminal, it checks that
//!
//! - its terminal is refused as what a child reads;
//! - a child sees the folders it was given, each as it was given, no other
//!   file, no service, no process, no descriptor but its three and no network,
//!   reaches nobody who listens in those folders, and signals and slows nobody;
//! - a child has the folder that was open, whatever has its name meanwhile; a
//!   folder that holds places which the sandbox covers is refused, and `work`
//!   is not; a program is refused that the child would not find;
//! - a child that starts programs without end, takes memory without end or
//!   fills its `/tmp` stops at its limit, and another starts meanwhile.
//!
//! It says how long the start of a child takes, which is not checked.
//!
//! What a child leaves behind, in a session of its own and deaf to SIGTERM,
//! is gone when the app hears that the child has ended. It is gone too when
//! alice kills what starts the children and, by the same name, what ends them
//! after it, after which the app starts another, when she kills the app's
//! runner, and when she kills the command that she typed. Meanwhile a second app finds a socket of its own alone, and her shell
//! none; the folder of the socket is open to alice and the system alone. The
//! power button ends it.

use super::super::*;
use super::app_data::{ALL_FILES, install_script};
use super::help_session::as_root;
use super::session_sign_in::DISKS;

/// The test.
pub const CASE: Case = Case {
    name: "bundle-less",
    about: "an app starts programs with less than it has itself (ADR 1472): a child has the folders it was given, to read or to change, and no other file, service, process, descriptor or network, signals nobody, and gets no terminal; a folder that holds places which the sandbox covers and a program that the child would not find are refused; its limits of threads, memory and /tmp hold while another child starts; what it leaves behind ends with it, with what starts the children, with the app's runner and with the command that was typed; no other app and no program of the person's has the socket in its view",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    // As a normal boot: Spark starts the services, bundled and authd among
    // them.
    cmdline: "lockdep",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: &[],
    script: bundle_less,
    disks: DISKS,
    second: None,
};

/// The app's checks start some fifty programs, each in a view of its own, and
/// fill limits.
const APP_SECONDS: u64 = 300;

/// A child starts and ends, its programs two seconds after they were asked to.
const CHILD_SECONDS: u64 = 60;

/// How alice finds what a child started: the brackets keep her own line out.
const LEFT_BEHIND: &str = "pgrep -f 'sleep 5432[1]'";

/// The second app's command: what it finds where it asks for a child, and how
/// many folders with such a socket it finds elsewhere.
const BESIDE: &str = "#!/bin/sh\\necho beside $(ls /system/live/less) $(ls -A /tmp /app-tmp \
                      /system/live/bundled/tmp/1000 2> /devices/null | grep -c less)\\n";

fn bundle_less(vm: &mut Vm, case: &Case) -> Result<(), String> {
    owner_signs_in(vm, case)?;
    vm.expect_anywhere("bundled: 0 bundles installed; answering at /system/live/bundled/socket")?;
    installs(vm)?;
    // Its first run asks about her files.
    run_answering_until(vm, "clear; fewer app; echo \"status $?\"", "status 0", APP_SECONDS)?;
    vm.expect_screen(&["a child starts in ", "less-test: every check passed"])?;
    leaves_nothing(vm)?;
    ends_with_the_rest(vm)?;
    is_the_app_s_alone(vm)?;
    vm.press_power_button()?;
    vm.expect("spark: every service has stopped")?;
    vm.expect("Power: `spark` asked to power off the machine; syncing the filesystems")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}

/// Makes alice's files, and installs both apps for her.
fn installs(vm: &mut Vm) -> Result<(), String> {
    answer_prompt(
        vm,
        "$",
        "clear; cd; mkdir -p .ssh .config .local work; echo '#!/bin/sh' > run.sh; chmod 755 \
         run.sh; cp run.sh .ssh/run.sh; echo \"files $?\"",
    )?;
    vm.expect_screen(&["files 0"])?;
    answer_prompt(
        vm,
        "$",
        &format!(
            "clear; bundle new org.example.fewer fewer > /dev/null; cp \
             /system/tests/posix/less-test fewer/bin/fewer; sed -i 's/\"permissions\": \
             {{}}/\"permissions\": {ALL_FILES}/' fewer/manifest.json; bundle pack fewer -o \
             fewer.dkv > /dev/null; bundle install --yes fewer.dkv | tail -1; rm -r fewer \
             fewer.dkv"
        ),
    )?;
    vm.expect_screen(&["installed org.example.fewer 0.1.0, for you"])?;
    answer_prompt(vm, "$", &install_script("beside", BESIDE, "{}"))?;
    vm.expect_screen(&["installed org.example.beside 0.1.0, for you"])
}

/// When the app hears that its child has ended, nothing that the child left
/// behind runs any more, though the app does.
fn leaves_nothing(vm: &mut Vm) -> Result<(), String> {
    run_within(
        vm,
        &format!(
            "clear; fewer ends > said.txt 2>&1 & until grep -qs -e ended -e FAILED said.txt; do \
             sleep 1; done; cat said.txt; echo \"left $({LEFT_BEHIND} | wc -l)\"; kill -9 $!; wait \
             $!"
        ),
        CHILD_SECONDS,
    )?;
    vm.expect_screen(&["less-test: it has ended", "left 0"])
}

/// What a child started ends with each of those that stand between it and
/// alice. The app outlives what starts its children, and starts another.
fn ends_with_the_rest(vm: &mut Vm) -> Result<(), String> {
    for (ends, says) in [
        ("pkill -9 -f run-less", "less-test: another starts"),
        ("pkill -9 -f run-started", "less-test: it stays"),
        ("kill -9 $!", "less-test: it stays"),
    ] {
        run_within(
            vm,
            &format!(
                "clear; {HOLDS}; echo \"runs $({LEFT_BEHIND} | wc -l)\"; {ends}; while \
                 {LEFT_BEHIND} > /devices/null; do sleep 1; done; echo \"none is left\"; wait $!; \
                 cat said.txt; echo \"failed $(grep -c FAILED said.txt)\""
            ),
            CHILD_SECONDS,
        )?;
        vm.expect_screen(&["runs 1", "none is left", says, "failed 0"])?;
    }
    Ok(())
}

/// Starts the app with a child that stays, and waits until it does.
const HOLDS: &str = "fewer holds > said.txt 2>&1 & until grep -qs -e stays -e FAILED said.txt; do \
                     sleep 1; done";

/// While the app has a child, another app finds the socket of its own, which
/// leads to no child of the first's, and alice's shell finds none.
fn is_the_app_s_alone(vm: &mut Vm) -> Result<(), String> {
    let folder = as_root("sh -c 'stat -c %U-%a /system/live/bundled/tmp/1000/*.less-*'");
    run_within(
        vm,
        &format!(
            "clear; {HOLDS}; beside; ls /system/live/less 2>&1 | cut -d: -f3; {folder}; kill -9 \
             $!; wait $!"
        ),
        CHILD_SECONDS,
    )?;
    vm.expect_screen(&["beside start 0", "No such file or directory", "alice-700"])
}
