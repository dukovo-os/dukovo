// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The boot manager's start menu after a power cut, under UEFI (design 1.2
//! step 1a, 7). An installed system is started and seen through, then
//! started again and cut short once its services run; the next start shows
//! the start-trouble screen. The serial port gets its words: the title
//! "Dukovo did not finish starting last time", then every choice, Start
//! normally first, Start only the essentials, Rescue: repair, restore or
//! reinstall, and More choices last. Enter starts Dukovo within 40 seconds
//! of the key under KVM, from the key to Spark's start of slot A. The
//! serial text menu is drawn by cursor moves, so the test expects words,
//! never whole lines or their columns.
//!
//! The screen's picture, compared with the look's reference picture that
//! the host makes from the same assets, is part 5's (the look's glyph
//! sheets and mark): this case does not compare it yet.

use super::super::*;
use super::start_menu::cut_short;
use super::update_stage::{power_off, started};

/// The test.
pub const CASE: Case = Case {
    name: "boot-manager-menu",
    about: "after a start cut short, the boot manager's start-trouble screen says on the serial port that Dukovo did not finish starting last time and offers Start normally, Start only the essentials, Rescue and More choices, and Enter starts Dukovo within 40 seconds (design 1.2 step 1a)",
    firmware: Firmware::Uefi,
    media: Media::Disk,
    cmdline: "console-sign-in=off",
    cpus: 2,
    memory: "1G",
    reboot: true,
    image: TestImage::Installed,
    cpu_model: None,
    qemu: &[],
    script: boot_manager_menu,
    disks: &[],
    second: None,
};

/// The longest from Enter to the start of slot A, in seconds, under KVM.
const ENTER_BUDGET_S: u64 = 40;

/// Shows the screen, and starts Dukovo with Enter.
fn boot_manager_menu(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    cut_short(vm)?;
    vm.expect("Start only the essentials")?;
    vm.expect("Rescue: repair, restore or reinstall")?;
    let key = std::time::Instant::now();
    vm.press(&["ret"])?;
    started(vm, 'a')?;
    let took = key.elapsed().as_secs();
    eprintln!("          Enter to slot A's tty1: {took} s");
    if vm.kvm && took > ENTER_BUDGET_S {
        return Err(format!(
            "Dukovo started {took} s after Enter on the start-trouble screen, not within \
             {ENTER_BUDGET_S} s"
        ));
    }
    power_off(vm)
}
