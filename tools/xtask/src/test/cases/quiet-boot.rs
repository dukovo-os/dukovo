// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A quiet boot (ADR 0426): with `quiet`, as an installed system's menu
//! entry gives it, the kernel draws the startup screen in place of its
//! log, the mark above a ring on the navy ground (ADR 0964), and the ring
//! fills as the boot goes on. The log is kept: the serial port gets all of
//! it, and Esc shows it on the screen. Spark runs one program here,
//! sleep(1), so that no console service takes the screen while it is
//! looked at.

use radix_look::color;

use super::super::*;

/// The test.
pub const CASE: Case = Case {
    name: "quiet-boot",
    about: "a quiet boot draws the startup screen in place of the log, its ring filled as Spark starts its programs, while the serial port gets the log; Esc shows the log on the screen (ADR 0426)",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "lockdep quiet -- --posix /system/commands/sleep 600",
    cpus: 2,
    memory: "512M",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: &[],
    script: quiet_boot,
    disks: &[],
    second: None,
};

/// The startup screen shows until Esc, then the log does.
fn quiet_boot(vm: &mut Vm, case: &Case) -> Result<(), String> {
    boot_report(vm, case)?;
    vm.expect("Boot complete.")?;
    vm.expect_ahead("spark: started /system/commands/sleep as process ")?;

    // The startup screen: its navy in the corner, a ring filled past the
    // half Spark's start gives it, and none of the log.
    let image = vm.screenshot()?;
    if image.pixel(0, 0) != color::NAVY {
        return Err(format!(
            "the corner of the screen is {:02x?}, not the startup screen's navy",
            image.pixel(0, 0)
        ));
    }
    let filled = ring_filled(&image);
    if filled <= 500 {
        return Err(format!(
            "the startup screen's ring is filled {filled} of 1000, not past Spark's start"
        ));
    }
    let text = vm.screen()?;
    if text.iter().any(|line| line.contains("Boot complete.")) {
        return Err("the log shows on the screen behind the startup screen".into());
    }

    // Esc shows the log, all of it kept from before.
    vm.press(&["esc"])?;
    vm.expect_screen(&["Boot complete.", "spark: started /system/commands/sleep as process "])?;
    let image = vm.screenshot()?;
    if image.pixel(0, 0) == color::NAVY {
        return Err("the startup screen's navy is still in the corner after Esc".into());
    }
    Ok(())
}

/// How far round the ring's arc goes, of 1000: the middle of its band, at
/// 11/32 of the ring's box from its center, is sampled at each step of a
/// turn from the top clockwise, and the steps where it is the arc's blue
/// (the track and the glow are far less blue) are counted.
fn ring_filled(image: &screen::Image) -> usize {
    const STEPS: usize = 360;
    let (left, top, size, _) = radix_look::Startup::new(image.width, image.height).ring_rect();
    let center = (left as f64 + size as f64 / 2.0, top as f64 + size as f64 / 2.0);
    let radius = size as f64 * 11.0 / 32.0;
    let on_the_arc = (0..STEPS)
        .filter(|&step| {
            let turn = step as f64 * std::f64::consts::TAU / STEPS as f64;
            // Pixel (x, y) covers x to x + 1, so its center is half a pixel on.
            let x = (center.0 + radius * turn.sin() - 0.5).round() as usize;
            let y = (center.1 - radius * turn.cos() - 0.5).round() as usize;
            image.pixel(x, y)[2] > 150
        })
        .count();
    on_the_arc * 1000 / STEPS
}
