// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An app that runs from its developer's folder says what it was refused (ADR
//! 1245). Alice signs in, as the owner. The kernel shows a program's stack to
//! the maker of a process that has not run, and to nobody once it runs. She
//! makes a bundle of userspace/posix/advicetest.c and runs it with bundle
//! develop --news. First it asks for no permission, and does a thing for each
//! permission that a refused call shows the lack of: it looks a name up,
//! makes a socket, reads a picture and changes a letter of hers, makes memory
//! that is writable and executable, and shows a notification; and it looks
//! for files that are not there, as programs do. The news has each of these
//! once, with its permission, how often it came and a place in the program,
//! which is in the function that did it, and has nothing of the files. Then
//! it asks for network.outbound: the news has the address of the local
//! network it connected to and the port it listened on, and that it used the
//! one permission it has. Installed, it is refused the same and nobody
//! follows it: the kernel says that it is not traced, and so it says when it
//! runs from its folder and nobody hears of it. The power button ends it.

use super::super::*;

/// The test.
pub const CASE: Case = Case {
    name: "sdk-advice",
    about: "an app that runs from its developer's folder says what it was refused (ADR 1245): the permission each refused thing would have taken, in words, how often it came and the place in the program that did it, once each; nothing of files that are not there; which of its permissions it used; the kernel shows a program's stack to nobody but the maker of a process that has not run; and an installed app, or one that nobody listens to, is not followed",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    // As a normal boot: Spark starts the services, bundled and notifyd
    // among them.
    cmdline: "lockdep",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: &[],
    script: sdk_advice,
    disks: &[],
    second: None,
};

/// The program that is the app; outside every sandbox, it reads the news of
/// it and checks the kernel's rules.
const PROGRAM: &str = "/system/tests/posix/advicetest";

/// The app's permissions for its second run, as its manifest writes them.
const ONLINE: &str = r#"{"network.outbound": {"need": "required"}}"#;

fn sdk_advice(vm: &mut Vm, case: &Case) -> Result<(), String> {
    owner_signs_in(vm, case)?;
    vm.expect_anywhere("bundled: 0 bundles installed; answering at /system/live/bundled/socket")?;
    // An app's notification is one that is not shown only where one would
    // have been.
    vm.expect_anywhere("consoled: showing notifications from notifyd")?;
    answer_prompt(vm, "$", &format!("clear; {PROGRAM} rules; echo \"rules $?\""))?;
    vm.expect_screen(&["advicetest: every check passed", "rules 0"])?;
    answer_prompt(
        vm,
        "$",
        &format!(
            "clear; cd; mkdir -p pictures letters; echo cat > pictures/cat.txt; bundle new \
             org.example.notes notes > /dev/null; cp {PROGRAM} notes/bin/notes; bundle sign notes \
             > /dev/null; echo \"signed $?\""
        ),
    )?;
    vm.expect_screen(&["signed 0"])?;
    is_followed(vm, "alone")?;
    answer_prompt(
        vm,
        "$",
        &format!(
            "clear; sed -i 's/\"permissions\": {{}}/\"permissions\": {ONLINE}/' \
             notes/manifest.json; bundle sign notes > /dev/null; echo \"signed $?\""
        ),
    )?;
    vm.expect_screen(&["signed 0"])?;
    is_followed(vm, "online")?;
    is_left_alone(vm)?;
    vm.press_power_button()?;
    vm.expect("spark: every service has stopped")?;
    vm.expect("Power: `spark` asked to power off the machine; syncing the filesystems")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}

/// Runs the app from its folder as `part`, with its news in a file, and has
/// the news checked. What is wrong is on the screen, or in the file, which
/// holds the app's own words too.
fn is_followed(vm: &mut Vm, part: &str) -> Result<(), String> {
    answer_prompt(
        vm,
        "$",
        &format!(
            "clear; bundle develop notes --news -- {part} > news.txt; echo \"{part} $?\"; \
             {PROGRAM} news news.txt {part}; echo \"read $?\""
        ),
    )?;
    vm.expect_screen(&[&format!("{part} 0"), "advicetest: every check passed", "read 0"])
}

/// The app that nobody listens to, and then the installed one: neither is
/// traced. The folder goes before the bundle is installed, as the test
/// image's homes have no room for both.
fn is_left_alone(vm: &mut Vm) -> Result<(), String> {
    // Without network.outbound again, as the program checks what it is
    // refused.
    answer_prompt(
        vm,
        "$",
        &format!(
            "clear; sed -i 's/\"permissions\": {ONLINE}/\"permissions\": {{}}/' \
             notes/manifest.json; bundle sign notes > /dev/null; bundle develop notes -- \
             installed; echo \"unheard $?\""
        ),
    )?;
    vm.expect_screen(&["advicetest: every check passed", "unheard 0"])?;
    answer_prompt(
        vm,
        "$",
        "clear; bundle pack notes -o notes.dkv > /dev/null; bundle remove --purge \
         org.example.notes.dev > /dev/null; rm -r notes; bundle install --yes notes.dkv | tail \
         -1; rm notes.dkv; notes installed; echo \"installed $?\"",
    )?;
    vm.expect_screen(&[
        "installed org.example.notes 0.1.0, for you",
        "advicetest: every check passed",
        "installed 0",
    ])
}
