// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the desktop does for a person who sees the screen otherwise
//! (windowd(1), COLOR FILTERS and MAGNIFIER), on a machine with a
//! virtio graphics card and a tablet. Spark starts window-test, which
//! runs the desktop with itself in it (`window-test seeing`), says what
//! the screen shows at each step and waits.
//!
//! The program chooses one color filter after another, as a person
//! does: it writes windowd.json and sends the desktop SIGUSR1. At each
//! step the host works out what the screen shows through the filter of
//! the step, with the library windowd filters with, and compares the
//! screen with that pixel for pixel: the window, its frame, its title
//! and the ground (ADR 0887). Then the host works the keys:
//!
//! - Super+Ctrl+C turns the filter off, and the screen shows its colors
//!   as they are; pressed again it turns the filter on;
//! - with the pointer near the screen's middle, Super+Plus enlarges the
//!   screen to twice its size about the pointer (ADR 0886): the
//!   window's own pixels show as squares of four, and the ground is the
//!   ground;
//! - the pointer goes to the screen's bottom right corner, and the view
//!   follows it there;
//! - Super+Esc turns the magnifier off, and the screen shows as it did;
//! - Ctrl+Alt+Plus makes everything on the screen larger, which the
//!   program is told as the screen's zoom, and Ctrl+Alt+Minus smaller
//!   again: the screen then shows what it did, pixel for pixel.
//!
//! Last the program reads the person's own settings file, where the
//! desktop kept what the keys chose, and ends, and the desktop with it.

use window_frame::filter::{Filter, Kind};

use super::super::*;
use super::desktop_windows::{CARD_AND_TABLET, REST, point, point_within};

/// The screen the desktop is on, as the program names it, and its
/// size.
const SCREEN: (&str, (usize, usize)) = ("virtio0/0", (1024, 768));

/// Where the pointer is when the screen is enlarged: a quarter into a
/// pixel next to the screen's middle. From the middle of a pixel, a
/// view twice as large would begin half a pixel in, on a rounding tie.
const ABOUT: (f64, f64) = (512.25, 384.25);

/// How many of the screen's pixels at the least show the window's own
/// while the screen is enlarged about [`ABOUT`], where the window is.
const OWN_LEAST: usize = 100_000;

/// The test.
pub const CASE: Case = Case {
    name: "desktop-seeing",
    about: "the desktop's color filters and its magnifier on a virtio graphics card (windowd(1), COLOR FILTERS and MAGNIFIER): the program chooses each of the six filters and grayscale at half strength in windowd.json, and the whole screen, the window with its frame and the ground, is compared pixel for pixel with what it shows without one, changed on the host by the library windowd filters with (ADR 0887); Super+Ctrl+C turns the filter off and on; Super+Plus enlarges the screen to twice its size about the pointer, the window's own pixels as squares, the view follows the pointer to the screen's corner, and Super+Esc turns the magnifier off (ADR 0886); Ctrl+Alt+Plus makes everything larger, which the program is told as the screen's zoom, and Ctrl+Alt+Minus puts the screen back as it was (ADR 0888); the desktop keeps what the keys chose in the person's own settings file",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "lockdep console-sign-in=off -- --services --posix /system/tests/posix/window-test in-desktop seeing",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: CARD_AND_TABLET,
    script: desktop_seeing,
    disks: &[],
    second: None,
};

/// The corner of the enlarged picture that a view twice as large
/// begins at, once the screen was enlarged about `about`: what is
/// under the pointer stays under it.
fn corner_about(about: (f64, f64)) -> (usize, usize) {
    (about.0.round() as usize, about.1.round() as usize)
}

fn desktop_seeing(vm: &mut Vm, case: &Case) -> Result<(), String> {
    boot_report(vm, case)?;
    vm.expect("Boot complete.")?;
    let mut watch = screens::Watch::of_desktop(vm);
    point(vm, REST)?;
    watch.step(vm, "shown")?;
    screens::Watch::go_on(vm)?;

    // Each filter, as its word in the settings names it.
    for kind in Kind::ALL.into_iter().skip(1) {
        watch.filtered(Filter::of(kind, 100));
        watch.step(vm, kind.word())?;
        screens::Watch::go_on(vm)?;
    }

    // Grayscale at half its strength, and the key that turns the
    // chosen filter off and on.
    let half = Filter::of(Kind::Grayscale, 50);
    watch.filtered(half);
    watch.step(vm, "half")?;
    vm.press(&["meta_l-ctrl-c"])?;
    watch.filtered(None);
    watch.look(vm).map_err(|why| format!("after Super+Ctrl+C: {why}"))?;
    vm.press(&["meta_l-ctrl-c"])?;
    watch.filtered(half);
    watch.look(vm).map_err(|why| format!("after the second Super+Ctrl+C: {why}"))?;
    screens::Watch::go_on(vm)?;

    // The magnifier: twice the size about the pointer.
    watch.filtered(None);
    watch.step(vm, "plain")?;
    let (name, (width, height)) = SCREEN;
    point_within(vm, ABOUT)?;
    vm.press(&["meta_l-equal"])?;
    let own = watch.look_enlarged(vm, name, 2, corner_about(ABOUT))?;
    if own < OWN_LEAST {
        return Err(format!("the enlarged screen shows {own} pixels of the window's own"));
    }
    // At the screen's corner the view shows the screen's last quarter.
    point(vm, (width as i32 - 1, height as i32 - 1))?;
    watch.look_enlarged(vm, name, 2, (width, height))?;
    vm.press(&["meta_l-esc"])?;
    watch.look(vm).map_err(|why| format!("after Super+Esc: {why}"))?;
    point(vm, REST)?;

    // Everything larger: the program says its next step once it is
    // told the zoom, and the one after once it is told the zoom of one.
    vm.press(&["ctrl-alt-equal"])?;
    screens::Watch::go_on(vm)?;
    watch.arrive(vm, "larger")?;
    vm.press(&["ctrl-alt-minus"])?;
    screens::Watch::go_on(vm)?;
    watch.step(vm, "back")?;
    screens::Watch::go_on(vm)?;

    screens::desktop_passed(vm)?;
    vm.expect_screen(&[&super::desktop_window::console_line(1), "# "])?;
    vm.expect_screen_without("error")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_view_begins_where_the_pointer_s_place_stays_under_it() {
        // Twice as large about a place: the view begins half as far
        // from the screen's corner, which is that place in the enlarged
        // picture's pixels.
        assert_eq!(corner_about(ABOUT), (512, 384));
        // The tablet says the place to within a sixtieth of a pixel:
        // no nearer to a rounding tie than a fifth.
        for at in [ABOUT.0, ABOUT.1] {
            assert!((at.fract() - 0.5).abs() > 0.2, "{at}");
        }
    }
}
