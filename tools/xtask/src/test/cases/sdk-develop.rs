// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An app runs from its developer's folder (ADR 1244). Alice and bob sign in
//! as in signin. Alice makes a bundle, installs it, and runs it from its
//! folder with bundle develop as well, beside the installed one: it has the
//! ID with .dev behind it and data of its own, so that neither ever reads
//! what the other kept. It is listed with its folder. The folder does not run
//! once a file of it changed, when another key signed it, when bob's
//! developer key did, when its manifest asks for the installed app's data,
//! or when it says it needs a later system. The key of another computer that
//! she adds runs a folder, installs nothing, is listed, and runs nothing once
//! it is removed (ADR 1252). An app that does not end when it is asked to is
//! killed, and the news of it says so. Removing the app takes its data and
//! leaves the folder and the installed app. An administrator turns running
//! from folders off for everyone. The power button ends it.

use super::super::*;
use super::help_session::as_root;

/// The test.
pub const CASE: Case = Case {
    name: "sdk-develop",
    about: "bundle develop runs an app from its developer's folder (ADR 1244), beside the installed one of the same ID and with data of its own; a changed file, a stranger's key, another person's developer key, and a manifest that asks for the installed app's data or a later system are refused; a key of another computer that was added runs a folder and installs nothing, until it is removed (ADR 1252); an app that does not end when it is asked to is killed, and its news says so; removing it leaves the folder and the installed app; an administrator turns it off",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    // As bundles: Spark starts the services, bundled among them, and
    // signintest as root, which makes bob once alice is made.
    cmdline: "lockdep -- --services --posix /system/tests/posix/signintest",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: &[],
    script: sdk_develop,
    disks: &[],
    second: None,
};

/// The app's program: it says its home and what the run before kept there,
/// and keeps its first argument. As `notes deaf` it takes no SIGTERM.
const PROGRAM: &str = "#!/bin/sh\\nif [ \"$1\" = deaf ]; then trap \"\" TERM; echo deaf; while :; \
                       do sleep 1; done; fi\\necho home $HOME\\necho before $(cat \
                       $HOME/kept)\\necho $1 > $HOME/kept\\n";

fn sdk_develop(vm: &mut Vm, case: &Case) -> Result<(), String> {
    owner_signs_in(vm, case)?;
    bob_signs_in(vm)?;
    vm.expect_anywhere("signintest: every check passed")?;
    vm.expect_anywhere("bundled: 0 bundles installed; answering at /system/live/bundled/socket")?;
    // Bob's developer key, which bundled knows as his.
    answer_prompt(vm, "$", "clear; bundle key > key.txt; echo \"made $?\"")?;
    vm.expect_screen(&["made 0"])?;
    vm.press(&["alt-f1"])?;
    runs_beside_the_installed(vm)?;
    refuses(vm)?;
    takes_an_added_key(vm)?;
    ends_and_goes(vm)?;
    vm.press_power_button()?;
    vm.expect("spark: every service has stopped")?;
    vm.expect("Power: `spark` asked to power off the machine; syncing the filesystems")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}

/// The app is installed, and runs from its folder too: each has data of its
/// own.
fn runs_beside_the_installed(vm: &mut Vm) -> Result<(), String> {
    answer_prompt(
        vm,
        "$",
        &format!(
            "clear; cd; bundle new org.example.notes notes > /dev/null; printf '{PROGRAM}' > \
             notes/bin/notes; chmod 755 notes/bin/notes; bundle pack notes -o notes.dkv > \
             /dev/null; bundle install --yes notes.dkv | tail -1; rm notes.dkv; bundle sign notes \
             > /dev/null; notes sealed; echo \"status $?\""
        ),
    )?;
    vm.expect_screen(&[
        "installed org.example.notes 0.1.0, for you",
        "home /users/alice/app-data/notes",
        "status 0",
    ])?;
    answer_prompt(vm, "$", "clear; bundle develop notes -- built; echo \"status $?\"")?;
    vm.expect_screen(&["home /users/alice/app-data/notes-dev", "status 0"])?;
    vm.expect_screen_without("before sealed")?;
    vm.expect_anywhere("bundled: alice runs org.example.notes.dev 0.1.0 from /users/alice/notes")?;
    // Each finds what it kept itself.
    answer_prompt(
        vm,
        "$",
        "clear; notes again; bundle run org.example.notes.dev; bundle list | cut -c1-21,57-",
    )?;
    vm.expect_screen(&[
        "before sealed",
        "before built",
        "org.example.notes.dev",
        "(developing), from /users/alice/notes",
    ])
}

/// Runs `command` in `notes`, which is to end with the status 1 for a reason
/// that has `said`: `pattern` finds that and does not hold it, as the command
/// is on the screen too.
fn is_refused(vm: &mut Vm, command: &str, pattern: &str, said: &str) -> Result<(), String> {
    answer_prompt(
        vm,
        "$",
        &format!(
            "clear; {command}; bundle develop notes > said.txt 2>&1; echo \"status $?\"; tr '\\n' \
             ' ' < said.txt | grep -o '{pattern}'"
        ),
    )?;
    vm.expect_screen(&["status 1", said])
}

/// What the folder is not run for.
fn refuses(vm: &mut Vm) -> Result<(), String> {
    is_refused(
        vm,
        "echo '# more' >> notes/bin/notes",
        "bin/notes: [a-z]* since it was",
        "bin/notes: changed since it was",
    )?;
    // A key of nobody's here: made in a folder of its own, and told to
    // nobody.
    is_refused(
        vm,
        "XDG_DATA_HOME=$HOME/laptop bundle sign notes > /dev/null",
        "which is [a-z]* yours",
        "which is not yours",
    )?;
    // Bob's, which bundled has as a developer's.
    answer_prompt(
        vm,
        "$",
        &format!(
            "clear; {}; {}; echo \"given $?\"",
            as_root("cp /users/bob/.local/share/bundle/developer.key /users/alice/bob.key"),
            as_root("chown alice /users/alice/bob.key")
        ),
    )?;
    vm.expect_screen(&["given 0"])?;
    is_refused(
        vm,
        "bundle sign notes --key bob.key > /dev/null",
        "which is [a-z]* yours",
        "which is not yours",
    )?;
    // What no install would give it: another app's data under its own name,
    // and a system there is not.
    is_refused(
        vm,
        "cp notes/manifest.json good.json; sed -i 's/\"permissions\": {}/\"permissions\": \
         {\"files.app-data\": {\"need\": \"optional\", \"why\": \"More\", \"apps\": \
         [\"org.example.notes\"]}}/' notes/manifest.json; bundle sign notes > /dev/null",
        "which is the inst[a-z]* app",
        "which is the installed app",
    )?;
    is_refused(
        vm,
        "sed 's/\"requires_os\": \"1.0\"/\"requires_os\": \"999.0\"/' good.json > \
         notes/manifest.json; bundle sign notes > /dev/null",
        "needs Dukovo [0-9]*",
        "needs Dukovo 999",
    )?;
    // Put right, it runs again, with what it kept.
    answer_prompt(
        vm,
        "$",
        "clear; cp good.json notes/manifest.json; bundle sign notes > /dev/null; bundle develop \
         notes -- right; echo \"status $?\"",
    )?;
    vm.expect_screen(&["home /users/alice/app-data/notes-dev", "status 0"])
}

/// The key of another computer of hers, which signs what `XDG_DATA_HOME`
/// names here.
fn takes_an_added_key(vm: &mut Vm) -> Result<(), String> {
    answer_prompt(
        vm,
        "$",
        "clear; bundle develop --add-key --from laptop < laptop/bundle/developer.pub; bundle \
         develop --keys | cut -c57-; export XDG_DATA_HOME=$HOME/laptop; bundle sign notes > \
         /dev/null; bundle pack notes -o laptop.dkv > /dev/null; unset XDG_DATA_HOME",
    )?;
    vm.expect_screen(&[
        "apps signed on laptop run here as yours, and install nothing",
        "this computer's own",
        "laptop, added ",
    ])?;
    vm.expect_anywhere("bundled: alice added key RW")?;
    answer_prompt(
        vm,
        "$",
        "clear; bundle develop notes -- laptop; echo \"status $?\"; bundle install --yes \
         laptop.dkv > said.txt 2>&1; echo \"install $?\"; notes sealed",
    )?;
    vm.expect_screen(&["before right", "status 0", "install 1", "before again"])?;
    answer_prompt(
        vm,
        "$",
        "clear; bundle develop --remove-key $(sed -n 2p laptop/bundle/developer.pub); bundle \
         develop --keys | wc -l",
    )?;
    vm.expect_screen(&["removed the key of laptop: no app it signs runs here"])?;
    is_refused(vm, "bundle list > /dev/null", "which is [a-z]* yours", "which is not yours")
}

/// A run ends though its app would not, and the app goes and leaves the
/// folder; then nothing runs from a folder any more.
fn ends_and_goes(vm: &mut Vm) -> Result<(), String> {
    answer_prompt(
        vm,
        "$",
        "clear; bundle sign notes > /dev/null; bundle develop notes --news -- deaf > news.txt & \
         until grep -qs deaf news.txt; do sleep 1; done; kill $!; wait $!; echo \"status $?\"; cut \
         -c1-60 news.txt; sleep 2; echo \"left $(pgrep -f run-started | wc -l)\"",
    )?;
    vm.expect_screen(&[
        "status 137",
        "{\"kind\":\"started\",\"id\":\"org.example.notes.dev\"",
        "{\"kind\":\"out\",\"text\":\"deaf",
        "{\"kind\":\"ended\",\"code\":137,\"why\":\"killed, as it did",
        "left 0",
    ])?;
    answer_prompt(
        vm,
        "$",
        "clear; bundle remove --purge org.example.notes.dev; ls notes/bin; bundle develop notes -- \
         anew; notes sealed; bundle remove --purge org.example.notes.dev > /dev/null; echo \"list \
         $(bundle list | wc -l)\"",
    )?;
    // The installed one is listed still, below the names of the columns.
    vm.expect_screen(&["removed org.example.notes.dev", "before sealed", "list 2"])?;
    vm.expect_screen_without("before laptop")?;
    answer_prompt(
        vm,
        "$",
        &format!(
            "clear; bundle develop --allow off; echo \"hers $?\"; {}; echo \"off $?\"",
            as_root("bundle develop --allow off")
        ),
    )?;
    vm.expect_screen(&[
        "is an administrator's to say",
        "hers 1",
        "apps no longer start from folders on this computer",
        "off 0",
    ])?;
    is_refused(
        vm,
        "notes sealed",
        "an adm[a-z]* turned that off",
        "an administrator turned that off",
    )
}
