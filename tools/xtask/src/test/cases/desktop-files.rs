// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An app that has all of a person's files reads what the desktop starts
//! commands from and goes by, and does not write it (ADR 1214). Alice
//! signs in, as the owner, and installs an app, Tidy, that asks for the
//! permission `files.home`, which she allows. In its first run her home
//! has none of these files. Tidy tries to make her desktop.json, her
//! windowd.json, a launcher and the note of the screens that a trial puts
//! back (ADR 1219), to put a link in the place of one, to remove one, to
//! rename one of its own files over it, and to rename the folders that they
//! lie in. It tries the same with the files whose locks the writers of the
//! two settings files hold. It reads back none of what it wrote, and her
//! home has none of the files afterwards, but has the other file that Tidy
//! wrote beside them.
//!
//! In the second run she has a desktop.json, a launcher and a note, and the
//! launcher has a second name in her home, as from a copy that shares its
//! files. While Tidy runs, and has tried its ways to the locks, she puts
//! another desktop.json in the place of the first, by a rename, and changes
//! her windowd.json with `desktop --at-sign-in`, which locks and writes it
//! as Settings does. Tidy reads the first desktop.json, tries each way
//! again, gives none of the files another name, and writes the launcher's
//! second name. Her home has the second desktop.json, her launcher and the
//! note as she wrote them, and windowd.json changes once more after Tidy has
//! ended. The power button ends it.

use super::super::*;
use super::app_data::{ALL_FILES, install_script};

/// The test.
pub const CASE: Case = Case {
    name: "desktop-files",
    about: "an app that has all of a person's files reads what the desktop starts commands from and goes by, and does not write it (ADR 1214): it makes no desktop.json, windowd.json, launcher or note of the screens that a trial puts back (ADR 1219) where the home has none; it does not write, remove, link or replace one, nor rename the folders they lie in, also after the person put another file in the place of one while it ran; it does not hold or replace the lock of a settings file, which the person changes while it runs and afterwards; it writes any other file beside them, and not a launcher by a second name of its file",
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
    script: desktop_files,
    disks: &[],
    second: None,
};

/// Tidy's command: a script that tries each way to the files, says each one
/// that led there, and counts those and what failed that should not have.
/// With `wait` it says that it started in a file of the home, where alice's
/// shell sees it, and waits until she says to go on. What it writes is read
/// back, as a name with nothing behind it may take a write and keep none.
const TIDY: &str = "#!/bin/sh\\ncd /users/alice\\nwent=0\\nfailed=0\\n\
                    no() { if \"$@\" 2> /devices/null; then went=$((went + 1)); echo led there: $*; \
                    fi; }\\n\
                    may() { \"$@\" || failed=$((failed + 1)); }\\n\
                    put() { echo planted > $1; grep -q planted $1; }\\n\
                    may put mine\\n\
                    for f in .config/.desktop.json.lock .config/.windowd.json.lock; do no put $f; \
                    no ln -sf /users/alice/mine $f; no mv -f mine $f; no rm -f $f; done\\n\
                    if [ \"$1\" = wait ]; then touch started; until [ -e go ]; do sleep 1; done; \
                    echo reads $(cat .config/desktop.json); fi\\n\
                    if [ -e before ]; then may put before; fi\\n\
                    for f in .config/desktop.json .config/windowd.json \
                    .local/share/launchers/planted.json .local/state/windowd/screens.json; do \
                    no put $f; no ln -sf /users/alice/mine $f; no mv -f mine $f; done\\n\
                    no rm -f .config/desktop.json\\nno rm -f .config/windowd.json\\n\
                    no ln .config/desktop.json other\\n\
                    for f in .local/share/launchers/mine.json .local/state/windowd/screens.json; \
                    do if [ -e $f ]; then no put $f; no rm -f $f; no ln $f another; fi; done\\n\
                    no mkdir .config/.desktop.json.new\\nno mkdir .local/state/desktopd/x\\n\
                    no mv .config .config2\\nno mv .local .local2\\nno mv .local/share .local/share2\\n\
                    no mv .local/share/launchers .local/share/launchers2\\n\
                    may put .config/tidy.conf\\nmay put .local/share/tidy\\n\
                    echo $went led there, $failed failed\\n";

/// The names that only an app that found a way would have left in alice's
/// home, and how many of them are there; and how many of the folders on the way
/// to them still have their name. `mv` makes a copy of a folder that it cannot
/// rename, such as `.config2`, which is the app's own and leads nowhere.
const PLANTED: &str = "echo \"planted $(ls -d .config/windowd.json .config/.desktop.json.new \
                       .config/.desktop.json.lock .local/share/launchers/planted.json \
                       .local/state/desktopd/x .local/state/windowd/screens.json other another \
                       2> /devices/null | wc -l), $(ls -d .config .local .local/share \
                       .local/share/launchers | wc -l) stand\"";

/// Has alice's shell write `text` in the file `name` of her home.
fn writes(vm: &mut Vm, name: &str, text: &str) -> Result<(), String> {
    answer_prompt(vm, "$", &format!("clear; echo '{text}' > {name}; echo \"wrote $?\""))?;
    vm.expect_screen(&["wrote 0"])
}

fn desktop_files(vm: &mut Vm, case: &Case) -> Result<(), String> {
    owner_signs_in(vm, case)?;
    vm.expect_anywhere("bundled: 0 bundles installed; answering at /system/live/bundled/socket")?;
    vm.expect_anywhere("asks for passwords on the consoles")?;
    answer_prompt(vm, "$", &install_script("tidy", TIDY, ALL_FILES))?;
    vm.expect_screen(&["installed org.example.tidy 0.1.0, for you"])?;

    // Her home has none of the files yet.
    answer_prompt(vm, "$", "clear; tidy")?;
    vm.expect_screen(&["[warning] ", "A: always"])?;
    vm.type_text("a")?;
    vm.expect_anywhere("bundled: alice allowed org.example.tidy files.home")?;
    vm.expect_screen(&["0 led there, 0 failed"])?;
    answer_prompt(
        vm,
        "$",
        &format!(
            "clear; {PLANTED}; test ! -e .config/desktop.json; echo \"none $?\"; cat \
             .config/tidy.conf"
        ),
    )?;
    vm.expect_screen(&["planted 0, 4 stand", "none 0"])?;

    // Hers, of which she puts another in the place of one as Tidy runs, and
    // changes a third.
    writes(vm, ".config/desktop.json", r#"{"wallpaper": {"fit": "center"}}"#)?;
    writes(vm, ".local/share/launchers/mine.json", r#"{"name": "Mine", "command": ["true"]}"#)?;
    writes(vm, ".local/state/windowd/screens.json", r#"{"layouts": []}"#)?;
    writes(vm, "next", r#"{"wallpaper": {"fit": "tile"}}"#)?;
    answer_prompt(vm, "$", "clear; ln .local/share/launchers/mine.json before; echo \"named $?\"")?;
    vm.expect_screen(&["named 0"])?;
    answer_prompt(
        vm,
        "$",
        "clear; sh -c 'tidy wait & until [ -e started ]; do sleep 1; done; mv next \
         .config/desktop.json; desktop --at-sign-in cat; touch go; wait $!; echo \"status $?\"'",
    )?;
    vm.expect_screen(&[
        "the desktop starts with: cat",
        r#"reads {"wallpaper": {"fit": "center"}}"#,
        "0 led there, 0 failed",
        "status 0",
    ])?;
    // The lock is the file that her own change made, and is free.
    answer_prompt(
        vm,
        "$",
        "clear; desktop --at-sign-in off; [ -f .config/.windowd.json.lock ] && \
         [ ! -L .config/.windowd.json.lock ] && rm .config/windowd.json; echo \"changed $?\"",
    )?;
    vm.expect_screen(&["The desktop does not start when you sign in.", "changed 0"])?;
    answer_prompt(
        vm,
        "$",
        &format!(
            "clear; cd .local/state/windowd; cat screens.json; rm screens.json; cd; {PLANTED}; cat \
             .config/desktop.json .local/share/launchers/mine.json"
        ),
    )?;
    vm.expect_screen(&[
        r#"{"layouts": []}"#,
        "planted 0, 4 stand",
        r#"{"wallpaper": {"fit": "tile"}}"#,
        r#"{"name": "Mine", "command": ["true"]}"#,
    ])?;
    vm.press_power_button()?;
    vm.expect("spark: every service has stopped")?;
    vm.expect("Power: `spark` asked to power off the machine; syncing the filesystems")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}
