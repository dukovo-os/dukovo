// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Who reads a notification (ADR 1210). Alice, the owner, signs in on the
//! first console and bob on the second. What alice sends shows on her
//! console's bottom line and in her list, not on bob's console or in his
//! list, and the other way round. What root sends shows on both, and on a
//! console that asks for a name, which shows neither of theirs. Root's
//! list has all three. An app of alice's in its sandbox sends one, which
//! alice's list has, and is refused the list itself: what it finds at
//! notifyd's folder is a socket that only takes notifications. The power
//! button ends it.

use super::super::console_client::elevated;
use super::super::*;

/// The test.
pub const CASE: Case = Case {
    name: "notifications",
    about: "who reads a notification (ADR 1210): alice's shows on her console and in her list, and neither on bob's console nor in his list; root's shows on both and on a console that asks for a name; root lists everyone's; an app in a sandbox sends one and is refused the list",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    // Spark starts the services, notifyd and bundled among them, and
    // signintest as root, which makes bob once alice is made.
    cmdline: "lockdep -- --services --posix /system/tests/posix/signintest",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: &[],
    script: notifications,
    disks: &[],
    second: None,
};

/// The app's command: it sends a notification, then asks for the list.
const NOSY: &str = "#!/bin/sh\\nnotify-send Copied\\necho sent $?\\nls /system/live/notify\\n\
                    notifications\\necho read $?\\n";

/// Types `command` at the prompt of the shown console, and fails unless
/// the screen shows each of `shown` and none of `hidden`.
fn shows(vm: &mut Vm, command: &str, shown: &[&str], hidden: &[&str]) -> Result<(), String> {
    answer_prompt(vm, "$", command)?;
    vm.expect_screen(shown)?;
    hidden.iter().try_for_each(|words| vm.expect_screen_without(words))
}

fn notifications(vm: &mut Vm, case: &Case) -> Result<(), String> {
    owner_signs_in(vm, case)?;
    bob_signs_in(vm)?;
    vm.expect_anywhere("signintest: every check passed")?;
    vm.expect_anywhere("consoled: showing notifications from notifyd")?;
    vm.expect_anywhere("bundled: 0 bundles installed; answering at /system/live/bundled/socket")?;

    // Each stays on the line long enough to be there still when the
    // other consoles show, and a console's prompt waits for it to go.
    vm.press(&["alt-f1"])?;
    elevated(vm)?;
    shows(vm, "clear; notify-send -t 30000 'Her letter'", &["notify-send: Her letter"], &[])?;
    vm.press(&["alt-f2"])?;
    shows(
        vm,
        "clear; notifications; echo \"listed $?\"; notify-send -t 30000 'His song'",
        &["listed 0", "notify-send: His song"],
        &["Her letter"],
    )?;
    vm.press(&["alt-f3"])?;
    vm.expect_screen(&["Name:"])?;
    vm.expect_screen_without("Her letter")?;
    vm.expect_screen_without("His song")?;
    vm.press(&["alt-f1"])?;
    vm.expect_screen_without("His song")?;
    shows(
        vm,
        "clear; notifications; echo \"listed $?\"",
        &["  notify-send: Her letter", "listed 0"],
        &["His song"],
    )?;

    // Root's is the system's.
    shows(
        vm,
        "clear; elevate notify-send -t 30000 'For all'; elevate notifications",
        &["  notify-send: Her letter", "  notify-send: His song", "  notify-send: For all"],
        &[],
    )?;
    vm.press(&["alt-f3"])?;
    vm.expect_screen(&["Name:", "notify-send: For all"])?;
    vm.press(&["alt-f2"])?;
    shows(
        vm,
        "clear; notifications",
        &["  notify-send: His song", "  notify-send: For all"],
        &["Her letter"],
    )?;

    // An app in its sandbox sends, and reads nothing.
    vm.press(&["alt-f1"])?;
    answer_prompt(
        vm,
        "$",
        &format!(
            "clear; cd; bundle new org.example.nosy nosy > /dev/null; printf '{NOSY}' > \
             nosy/bin/nosy; chmod 755 nosy/bin/nosy; bundle pack nosy -o nosy.dkv > /dev/null; \
             bundle install --yes nosy.dkv | tail -1; nosy; notifications | tail -1"
        ),
    )?;
    vm.expect_screen(&[
        "installed org.example.nosy 0.1.0, for you",
        "sent 0",
        "socket",
        "an app in a sandbox sends notifications and does not read them",
        "read 1",
        "  org.example.nosy: Copied",
    ])?;

    vm.press_power_button()?;
    vm.expect("spark: every service has stopped")?;
    vm.expect("Power: `spark` asked to power off the machine; syncing the filesystems")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}
