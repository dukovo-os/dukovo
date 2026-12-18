// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The lid, the brightness and the battery at the screens (ADRs 1134 to
//! 1136), on the machine of `acpi-power`: QEMU with the test's SSDT,
//! whose methods the kernel's test hook runs (`selftest=acpi-method`) to
//! close and open the lid, press a brightness key and plug the adapter
//! in and out.
//!
//! The first boot sets sessiond up as session-sign-in does, with nothing
//! that locks or turns the screens off on its own time, and writes alice
//! two scripts: one that runs a method, and one that runs methods a
//! moment later, from the background, so that they come while her
//! desktop is in front. In the second boot alice signs in at the sign-in
//! screen, and at console 1 plugs the adapter in, which sessiond says
//! (`Charging, 75%`). Back at her desktop, the lid closes: sessiond
//! locks her session and turns the screens off, a key turns them on to
//! the lock screen, and the lid opening is said. The brightness key
//! that comes next reaches her window server, which asks sessiond for
//! the step: the backlight goes a step up, as its class file says, and
//! `brightness` says how bright that looks. Pulling the adapter is
//! said (`On battery, 75%`), and `battery` says so.
//!
//! Not checked here: the on-screen level and the battery in the
//! sign-in screens' corner, which only pixels show; windowd's and
//! session-screens' host tests compare them pixel for pixel.

use super::super::*;
use super::session_sign_in::{ALICE_PASSWORD, DISKS, opened, prepare, write_script};
use super::session_switching::alice_at_console;

/// The machine's graphics card and its tablet, as session-sign-in's,
/// and the test's SSDT.
const QEMU: &[&str] = &[
    "-vga",
    "none",
    "-device",
    "virtio-gpu-pci,id=gpu0,xres=1024,yres=768",
    "-device",
    "virtio-tablet-pci,display=gpu0",
    "-acpitable",
    POWER_TABLE,
];

/// The test.
pub const CASE: Case = Case {
    name: "session-laptop",
    about: "the lid, the brightness and the battery at the screens (ADRs 1134 to 1136), on acpi-power's machine: with alice signed in at the sign-in screen, plugging the adapter in is said by sessiond; closing the lid locks her session and turns the screens off, a key turns them on to the lock screen; a brightness key that her window server hears moves the backlight a step through sessiond, as the class file and brightness say; pulling the adapter is said, and battery says so",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "lockdep",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: QEMU,
    script: set_up_first,
    disks: DISKS,
    second: Some(SecondBoot {
        cmdline: "lockdep selftest=acpi-method init-after-selftest",
        before: nothing_between,
        script: laptop,
    }),
};

/// `method.sh NAME`: runs the SSDT's test method `NAME`, as
/// acpi-power's `run_method` does.
const METHOD_LINES: &[&str] = &["echo -E \"\\_SB.TEST.$1\" > /kernel/test/acpi-method"];

/// `later.sh NAME...`: after [`LATER`], runs each method named, 10
/// seconds apart.
const LATER_LINES: &[&str] = &[
    "sleep 6",
    "for name in \"$@\"; do sh /users/alice/method.sh $name; sleep 10; done",
];

/// How long `later.sh` waits before its first method.
const LATER: Duration = Duration::from_secs(6);

/// The backlight of the SSDT's video bus, as the kernel names it.
const BACKLIGHT: &str = "/sys/class/backlight/acpi_video0";

fn set_up_first(vm: &mut Vm, case: &Case) -> Result<(), String> {
    // Zero is never, for lock_after and for both screens' times.
    prepare(vm, case, 0, &["screen-off = 0", "sign-in-screen-off = 0"])?;
    write_script(vm, "~/method.sh", METHOD_LINES)?;
    write_script(vm, "~/later.sh", LATER_LINES)?;
    vm.press_power_button()?;
    vm.expect("spark: every service has stopped")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}

fn laptop(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    vm.expect_anywhere("sessiond: the brightness is acpi_video0's, a firmware backlight")?;
    vm.expect("sessiond: the screens show the people")?;
    vm.press(&["ret"])?;
    vm.expect("sessiond: the screens show the panel of alice")?;
    vm.type_text(&format!("{ALICE_PASSWORD}\n"))?;
    let alice = opened(vm, "alice")?;
    vm.expect(&format!("sessiond: session {alice} is in front"))?;

    // The SSDT's battery starts at 75%, discharging.
    vm.press(&["ctrl-alt-f1"])?;
    alice_at_console(vm)?;
    unlock(vm)?;
    answer_prompt(vm, "$", "clear; elevate sh ~/method.sh ACON; echo \"plugged $?\"")?;
    vm.expect("sessiond: Charging, 75%")?;
    vm.expect_screen(&["plugged 0"])?;

    lid(vm, alice)?;
    brightness(vm, alice)?;

    answer_prompt(vm, "$", "clear; elevate sh ~/method.sh ACOF; echo \"pulled $?\"")?;
    vm.expect("sessiond: On battery, 75%")?;
    answer_prompt(vm, "$", "clear; battery")?;
    vm.expect_screen(&["75% on battery"])?;

    vm.press_power_button()?;
    vm.expect("spark: every service has stopped")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}

/// Has root run the methods `names` from the background with
/// `later.sh`, and shows alice's desktop meanwhile.
fn later(vm: &mut Vm, alice: u64, names: &str) -> Result<(), String> {
    answer_prompt(
        vm,
        "$",
        &format!(
            "clear; elevate sh -c 'sh /users/alice/later.sh {names} > /dev/null 2>&1 &'; \
             echo \"later $?\""
        ),
    )?;
    vm.expect_screen(&["later 0"])?;
    vm.press(&["alt-f7"])?;
    vm.expect(&format!("sessiond: session {alice} is in front"))
}

/// The lid closes with alice's desktop in front, and opens after a key
/// turned the screens on.
fn lid(vm: &mut Vm, alice: u64) -> Result<(), String> {
    later(vm, alice, "LIDC LIDO")?;
    vm.expect("sessiond: the lid closed")?;
    vm.expect(&format!("sessiond: the lid locks session {alice}"))?;
    vm.expect("sessiond: the lid turns the screens off")?;
    vm.press(&["esc"])?;
    vm.expect("sessiond: input turns the screens on")?;
    vm.expect(&format!("sessiond: the screens show the lock of session {alice}"))?;
    vm.expect("sessiond: the lid opened")?;
    vm.type_text(&format!("{ALICE_PASSWORD}\n"))?;
    vm.expect(&format!("sessiond: session {alice} is unlocked"))?;
    vm.expect(&format!("sessiond: session {alice} is in front"))
}

/// The brightness key comes with alice's desktop in front: from the
/// firmware's level 4 of 6 the backlight goes to 5, which looks 89%
/// bright on sessiond's curve.
fn brightness(vm: &mut Vm, alice: u64) -> Result<(), String> {
    vm.press(&["ctrl-alt-f1"])?;
    alice_at_console(vm)?;
    answer_prompt(vm, "$", &format!("clear; echo \"level was $(cat {BACKLIGHT}/brightness)\""))?;
    vm.expect_screen(&["level was 4"])?;
    later(vm, alice, "BRUP")?;
    // No line says the step: the console shows the level once the
    // key has come.
    std::thread::sleep(LATER + Duration::from_secs(4));
    vm.press(&["ctrl-alt-f1"])?;
    alice_at_console(vm)?;
    unlock(vm)?;
    answer_prompt(
        vm,
        "$",
        &format!(
            "clear; timeout 20 sh -c 'until [ \"$(cat {BACKLIGHT}/actual_brightness)\" = 5 ]; \
             do sleep 0.5; done'; echo \"level is $(cat {BACKLIGHT}/actual_brightness)\"; \
             elevate brightness"
        ),
    )?;
    vm.expect_screen(&["level is 5", "89%"])
}
