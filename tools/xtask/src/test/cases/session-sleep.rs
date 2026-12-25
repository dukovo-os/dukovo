// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The machine's sleep at the screens (ADR 1183), on session-laptop's
//! machine: the test's SSDT closes and opens the lid, pulls the adapter and
//! empties the battery, some of it while the machine sleeps.
//!
//! The first boot sets sessiond up as session-sign-in does, with nothing
//! that locks or turns the screens off on its own time, and an idle time of
//! 20 seconds on battery. In the second boot alice signs in at the sign-in
//! screen and plugs the adapter in from console 1. With her desktop in
//! front the lid closes: her session locks, the screens turn off and the
//! machine sleeps, and wakes as the lid opens, to the lock screen. A lid
//! that opens again before the machine sleeps calls the sleep off. The
//! sleep key of her desktop puts it to sleep, and a key wakes it. Then the
//! adapter is pulled and nobody touches the machine: it sleeps after 20
//! seconds, and the battery, which is almost empty a while later, wakes it.
//! sessiond says so, and a minute later the machine powers off by itself.

use super::super::*;
use super::session_prompts::people_in_front;
use super::session_sign_in::{ALICE_PASSWORD, DISKS, opened, prepare, write_script};
use super::session_switching::alice_at_console;

/// The machine's graphics card and its tablet, as session-sign-in's, and
/// the test's SSDT.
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
    name: "session-sleep",
    about: "the machine's sleep at the screens (ADR 1183), on session-laptop's machine: closing the lid locks alice's session and puts the machine to sleep, and opening it wakes it to the lock screen; one opened at once calls the sleep off; the sleep key her window server hears puts it to sleep, and a key wakes it; on battery it sleeps after sleep-on-battery without input, and an almost empty battery wakes it, which sessiond says and has the machine power off a minute later",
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
        script: sleeps,
    }),
};

/// `later.sh METHOD...`: once alice's desktop is in front, and a moment
/// more, has the kernel run each of the SSDT's test methods named, with a
/// moment for sessiond to hear of it, and one written as
/// `NAME.MILLISECONDS` that much later, while the machine sleeps.
const LATER_LINES: &[&str] = &[
    "until session list | grep -q \" alice .*front\"; do sleep 0.5; done",
    "sleep 2",
    "for name in \"$@\"; do",
    "printf \"%s\\n\" \"\\_SB.TEST.$(echo $name | tr . \" \")\" > /kernel/test/acpi-method",
    "sleep 0.1",
    "done",
];

fn set_up_first(vm: &mut Vm, case: &Case) -> Result<(), String> {
    // Zero is never, for lock_after and for the times of session.toml.
    let session = ["screen-off = 0", "screen-off-on-battery = 0", "sign-in-screen-off = 0"];
    prepare(
        vm,
        case,
        0,
        &[&session[..], &["sleep-on-battery = 20", "battery-critical = 4"]].concat(),
    )?;
    write_script(vm, "~/later.sh", LATER_LINES)?;
    vm.press_power_button()?;
    vm.expect("spark: every service has stopped")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}

fn sleeps(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    people_in_front(vm)?;
    vm.press(&["ret"])?;
    vm.expect("sessiond: the screens show the panel of alice")?;
    vm.type_text(&format!("{ALICE_PASSWORD}\n"))?;
    let alice = opened(vm, "alice")?;
    vm.expect(&format!("sessiond: session {alice} is in front"))?;

    // On mains the machine does not sleep of itself, by default.
    later(vm, alice, "ACON LIDO.4000 LIDC")?;
    vm.expect("sessiond: Charging, 75%")?;
    vm.expect("sessiond: the lid closed")?;
    vm.expect(&format!("sessiond: the lid locks session {alice}"))?;
    vm.expect(&format!("sessiond: took the front back from session {alice}"))?;
    vm.expect("sessiond: the lid turns the screens off")?;
    vm.expect("sessiond: the lid puts the machine to sleep")?;
    vm.expect("Power: going to sleep")?;
    vm.expect("Power: woken by the lid after ")?;
    vm.expect("sessiond: the lid opened")?;
    vm.expect_anywhere(" s of sleep, woken by the lid")?;
    unlocks(vm, alice)?;

    // A lid opened again in the half second that programs have before the
    // machine sleeps calls the sleep off.
    later(vm, alice, "LIDC LIDO")?;
    vm.expect("sessiond: the lid puts the machine to sleep")?;
    vm.expect("sessiond: the lid opened")?;
    vm.expect("spark: the machine stays awake: who asked for its sleep is gone")?;
    unlocks(vm, alice)?;

    // The desktop's window server hears the key, and asks sessiond.
    vm.press(&["sleep"])?;
    vm.expect("sessiond: the sleep key puts the machine to sleep")?;
    vm.expect("Power: going to sleep")?;
    std::thread::sleep(Duration::from_secs(3));
    vm.press(&["x"])?;
    vm.expect("Power: woken by a key after ")?;
    vm.expect("sessiond: awake after ")?;
    unlocks(vm, alice)?;

    // Nobody is there, and the battery runs down.
    later(vm, alice, "BATE.30000 ACOF")?;
    vm.expect("sessiond: On battery, 75%")?;
    vm.expect("sessiond: idle puts the machine to sleep")?;
    vm.expect("Power: going to sleep")?;
    vm.expect("Power: woken by a low battery after ")?;
    vm.expect("sessiond: the battery is almost empty: 2%; shut-down in 60 s")?;
    vm.expect("sessiond: the machine powers off as the sign-in asked")?;
    vm.expect("spark: every service has stopped")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}

/// Has root run the methods `names` from the background with `later.sh`,
/// from console 1, and shows alice's desktop meanwhile.
fn later(vm: &mut Vm, alice: u64, names: &str) -> Result<(), String> {
    vm.press(&["ctrl-alt-f1"])?;
    alice_at_console(vm)?;
    unlock(vm)?;
    // With its own descriptors elsewhere, elevate gives the command no
    // terminal of its own, whose end would hang later.sh up (elevate(8)).
    answer_prompt(
        vm,
        "$",
        &format!(
            "clear; elevate sh -c 'sh /users/alice/later.sh {names} > /dev/null 2>&1 &' \
             < /dev/null > /dev/null 2>&1; echo \"later $?\""
        ),
    )?;
    vm.expect_screen(&["later 0"])?;
    vm.press(&["alt-f7"])?;
    vm.expect(&format!("sessiond: session {alice} is in front"))
}

/// Alice's password unlocks her session `alice` once the machine is awake.
fn unlocks(vm: &mut Vm, alice: u64) -> Result<(), String> {
    vm.type_text(&format!("{ALICE_PASSWORD}\n"))?;
    vm.expect(&format!("sessiond: session {alice} is unlocked"))?;
    vm.expect(&format!("sessiond: session {alice} is in front"))
}
