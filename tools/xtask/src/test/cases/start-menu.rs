// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An installed system's start menu, under UEFI, after a start cut short
//! (ADRs 0501 and 0964). The first start, seen through, gets a health
//! check that never ends, so that the next start, cut short by a power
//! cut, is not seen through, and the start after it shows the boot
//! manager's start-trouble screen, on the serial port too: "Dukovo did not
//! finish starting last time", then its choices, Start normally first, with
//! More choices last (the test image has no Rescue, so Rescue is not one).
//! Any key stops the countdown, so that the screen stays up past the 10
//! seconds it would take to start Dukovo; Enter then starts Dukovo. The serial text menu is drawn by cursor moves, so the
//! test expects its words, never whole lines. The screen's picture is
//! compared with the look's reference in boot-manager-menu.

use super::super::*;
use super::update_stage::{power_off, restart, run, started};

/// The test.
pub const CASE: Case = Case {
    name: "start-menu",
    about: "an installed system's boot manager shows its start-trouble screen on the serial port after a start cut short, a key stops its countdown, and Enter starts Dukovo (ADRs 0501 and 0964)",
    firmware: Firmware::Uefi,
    media: Media::Disk,
    cmdline: "console-sign-in=off",
    cpus: 2,
    memory: "1G",
    reboot: true,
    image: TestImage::Installed,
    cpu_model: None,
    qemu: &[],
    script: start_menu,
    disks: &[],
    second: None,
};

/// A health check that never ends, so that no start is seen through.
const NEVER_HEALTHY: &str = "[[check]]\\nname = \"wait\"\\ncommand = [\"sleep\", \"600\"]\\nrequired = true\\ntimeout = 600\\n";

/// How long the screen is left up after a key, in seconds: far more than
/// the 1 second the start-trouble screen counts down from on the test
/// image, whose timeout is 0 (ADR 0501), and than the 10 seconds it takes
/// on a machine.
const HELD_SECONDS: u64 = 15;

/// An installed system started and seen through, then started again and
/// cut short once it reaches its services: the next start shows the boot
/// manager's start-trouble screen. Its words are expected on the serial
/// port, which has the screen once: the title, then each choice in order.
pub fn cut_short(vm: &mut Vm) -> Result<(), String> {
    started(vm, 'a')?;
    vm.expect_anywhere(&format!(
        "sysupdate: this start of slot A (Dukovo {VERSION}) is seen through"
    ))?;
    run(
        vm,
        &format!(
            "printf '{NEVER_HEALTHY}' > /system/settings/sysupdate/health.toml && echo \"menu: \
             $((6 * 7))\""
        ),
        &["menu: 42"],
    )?;

    // A start cut short once it reaches its services, before its health
    // check sees it through.
    restart(vm)?;
    vm.expect("spark: started slot a, @system.a")?;
    vm.expect("spark: started logd (")?;
    vm.monitor("system_reset")?;

    // The serial port's screen is the boot manager's own words. The test
    // image has one slot and no Rescue, so the screen offers no previous
    // version and no Rescue.
    vm.expect("did not finish starting")?;
    vm.expect("Start normally")?;
    vm.expect("Start only the essentials")?;
    vm.expect("More choices")
}

/// Shows the screen, and holds it with a key.
fn start_menu(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    cut_short(vm)?;

    // A key stops the countdown: Dukovo does not start by itself.
    vm.press(&["down"])?;
    vm.press(&["up"])?;
    std::thread::sleep(Duration::from_secs(HELD_SECONDS));
    if vm.said("spark: started slot a") {
        return Err(format!(
            "Dukovo started within {HELD_SECONDS} s of a key on the start-trouble screen: the \
             key did not stop its countdown"
        ));
    }
    vm.press(&["ret"])?;
    started(vm, 'a')?;
    power_off(vm)
}
