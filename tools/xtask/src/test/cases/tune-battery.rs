// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The performance profile follows the battery (ADR 1185), on the machine
//! that `acpi-power` has: QEMU with the test's SSDT, whose methods the
//! kernel's test hook runs (`selftest=acpi-method`), and a card reader on
//! USB that no driver runs.
//!
//! The machine starts on its battery, so the *tune* service gives the kernel
//! what the default profile lists for that, and the card reader is suspended
//! (ADR 1184). Plugged in, every setting goes back to its start value and the
//! card reader is awake; pulled, it is suspended again. An almost empty
//! battery has power-saver in use, as `tune` says, until an administrator
//! turns that off. What has the profile follow is the *tune-battery*
//! service, whose lines the log has.
//!
//! Then `power usage` (ADR 1186) says the 9 W that the battery gives, how
//! much the processors rested, and the programs that woke them.
//!
//! What QEMU's machine lacks is not tested here: a processor with a control
//! of its speed, links that can rest and a drive that can. The drivers' unit
//! tests have those, and the lab's laptop.

use super::super::*;

/// The test.
pub const CASE: Case = Case {
    name: "tune-battery",
    about: "the performance profile follows the battery (ADRs 1184 to 1186), on acpi-power's machine with a USB card reader that no driver runs: on the battery the default profile saves power and the card reader is suspended, plugged in every setting is back at its start value and the reader awake, an almost empty battery has power-saver in use until tune set --saver-below 0; power usage says what the battery gives and which programs woke the processors",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "lockdep selftest=acpi-method init-after-selftest console-sign-in=off",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: &["-acpitable", POWER_TABLE, "-device", "usb-ccid,bus=xhci.0"],
    script: tune_battery,
    disks: &[],
    second: None,
};

/// Prints what the settings that save power are, and whether the card
/// reader, which QEMU gives the number 08e6:4433, is suspended.
const SHOW: &str = "for s in sched.slice_us sata.link_power nvme.idle_power usb.unused; do \
                    cat /kernel/settings/$s; done | tr '\\n' ' '; d=$(dirname $(grep -l 08e6 \
                    /kernel/bus/usb/devices/*/idVendor)); echo \"reader $(cat \
                    $d/power/runtime_status)\"";

/// Runs `command` at the console, and waits for the settings and the card
/// reader to be as `wanted`, which a service does a moment later.
fn becomes(vm: &mut Vm, command: &str, wanted: &str) -> Result<(), String> {
    answer_prompt(
        vm,
        "#",
        &format!(
            "clear; {command}; i=0; until [ \"$({SHOW})\" = \"{wanted}\" ] || [ $i = 100 ]; do \
             sleep 0.1; i=$((i + 1)); done; {SHOW}"
        ),
    )?;
    vm.expect_screen(&[wanted])
}

fn tune_battery(vm: &mut Vm, case: &Case) -> Result<(), String> {
    const SAVES: &str = "3000 save save suspended reader suspended";
    const RESTS_NOTHING: &str = "3000 performance performance on reader active";

    boot_report(vm, case)?;
    vm.expect("spark: started consoled (/system/commands/consoled) as process ")?;
    vm.expect_screen(&[&format!("{RELEASE} {VERSION} (tty1)"), "# "])?;
    vm.expect_anywhere("tune: profile balanced on the battery: set ")?;
    vm.expect_anywhere("tune: cpu.energy_preference: this machine cannot have balance_power")?;
    becomes(vm, "true", SAVES)?;
    answer_prompt(vm, "#", "clear; tune")?;
    vm.expect_screen(&[
        "Profile: balanced, the default",
        "In use: its settings for a machine that runs on its battery.",
        "* usb.unused",
    ])?;

    becomes(vm, &run_method("ACON"), RESTS_NOTHING)?;
    vm.expect_anywhere("tune-battery: profile balanced: set ")?;
    becomes(vm, &run_method("ACOF"), SAVES)?;
    vm.expect_anywhere("tune-battery: profile balanced on the battery: set ")?;

    // Before the battery is empty, as its time left is of its charge.
    answer_prompt(vm, "#", "clear; power usage --for 3s")?;
    vm.expect_screen(&[
        "The machine drew 9.0 W from its battery: it lasts about 4 h at that.",
        "of the time, and woke ",
        "WAKES/S",
        "PROGRAM",
    ])?;

    becomes(vm, &run_method("BATE"), "4000 save save suspended reader suspended")?;
    vm.expect_anywhere("tune-battery: profile power-saver for a low battery: set ")?;
    answer_prompt(vm, "#", "clear; tune")?;
    vm.expect_screen(&["In use: power-saver, as the battery is at 20% or less."])?;
    becomes(vm, "tune set --saver-below 0", SAVES)?;
    answer_prompt(
        vm,
        "#",
        "clear; cat /system/settings/tune.toml /system/live/tune/state/now.toml",
    )?;
    vm.expect_screen(&["saver-below = 0", "in_use = \"balanced\"", "low = false"])?;

    vm.press_power_button()?;
    vm.expect("spark: every service has stopped")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}
