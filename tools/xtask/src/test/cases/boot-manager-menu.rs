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
//! Before that, the screen's picture: Down chooses the second choice, and
//! the screen must show, pixel for pixel, the picture that the host draws
//! with the boot manager's own look from the letters `ob` built the boot
//! manager with, for the plan and menu of a fresh installed image. On a
//! difference, the case's folder holds the screen, the expected picture
//! and where they differ, as PNG files named boot-boot-manager-menu-*.
//!
//! This machine has no sound card, so Ctrl+Alt+S, which turns the boot
//! manager's speech on, cannot play: the serial port gets the line "Speech
//! cannot play:" with its reason, the screen goes on, and Enter still starts
//! Dukovo. The low double tone on the PC speaker is not heard here.

use super::super::*;
use super::start_menu::cut_short;
use super::update_stage::{power_off, started};

/// The test.
pub const CASE: Case = Case {
    name: "boot-manager-menu",
    about: "after a start cut short, the boot manager's start-trouble screen, drawn pixel for pixel as its look draws it, says on the serial port that Dukovo did not finish starting last time and offers Start normally, Start only the essentials, Rescue and More choices, Ctrl+Alt+S says it cannot speak with no sound card, and Enter starts Dukovo within 40 seconds (design 1.2 step 1a and 1c)",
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

/// How long the screen has to show the picture after a key.
const PICTURE_WAIT_S: u64 = 15;

/// Waits until the screen shows the expected start-trouble screen with its
/// second choice chosen, and fails with the pictures if it does not.
fn shows_the_start_trouble_screen(vm: &mut Vm) -> Result<(), String> {
    let ctx = Ctx::load(false).map_err(|why| why.to_string())?;
    let letters = ctx.target.join("boot-assets/letters.bin");
    let letters = std::fs::read(&letters).map_err(|why| {
        format!("reading {}: {why} (ob builds it with the boot manager)", letters.display())
    })?;
    let until = std::time::Instant::now() + Duration::from_secs(PICTURE_WAIT_S);
    loop {
        let screen = vm.screenshot_of(None)?;
        let (width, height) = (screen.width, screen.height);
        let expected =
            crate::look::start_trouble(&letters, width, height).map_err(|why| why.to_string())?;
        let shown: Vec<u32> = (0..width * height)
            .map(|at| {
                let [red, green, blue] = screen.pixel(at % width, at / width);
                u32::from(red) << 16 | u32::from(green) << 8 | u32::from(blue)
            })
            .collect();
        let wrong =
            shown.iter().zip(&expected).filter(|(shown, expected)| shown != expected).count();
        if wrong == 0 {
            return Ok(());
        }
        if std::time::Instant::now() < until {
            std::thread::sleep(Duration::from_millis(300));
            continue;
        }
        let first = shown
            .iter()
            .zip(&expected)
            .position(|(shown, expected)| shown != expected)
            .unwrap_or(0);
        let diff: Vec<u32> = shown
            .iter()
            .zip(&expected)
            .map(
                |(shown, expected)| {
                    if shown == expected { (expected >> 2) & 0x3f_3f_3f } else { 0xff_00_00 }
                },
            )
            .collect();
        let mut kept = Vec::new();
        for (what, pixels) in [("screen", &shown), ("expected", &expected), ("diff", &diff)] {
            let file = vm.dir().join(format!("boot-boot-manager-menu-{what}.png"));
            let png = crate::look::png(width, height, pixels).map_err(|why| why.to_string())?;
            std::fs::write(&file, png)
                .map_err(|why| format!("writing {}: {why}", file.display()))?;
            kept.push(file.display().to_string());
        }
        return Err(format!(
            "the screen does not show the start-trouble screen the boot manager's look draws: \
             {wrong} of {} pixels differ, the first at ({}, {}); the pictures are {}",
            width * height,
            first % width,
            first / width,
            kept.join(", ")
        ));
    }
}

/// Shows the screen, and starts Dukovo with Enter.
fn boot_manager_menu(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    cut_short(vm)?;
    vm.expect("Start only the essentials")?;
    vm.expect("Rescue: repair, restore or reinstall")?;
    vm.press(&["down"])?;
    shows_the_start_trouble_screen(vm)?;
    // Back to the first choice, which Enter starts as a start normally does.
    vm.press(&["up"])?;
    vm.press(&["ctrl-alt-s"])?;
    vm.expect("Speech cannot play:")?;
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
