// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The desktop's looks (windowd(1), LOOKS), on a machine with a virtio
//! graphics card and a tablet. Spark starts window-test, which runs the
//! desktop with itself in it (`window-test looks`), says what the
//! screen shows at each step and waits. The host compares the screen
//! with that, pixel for pixel, the frame and the tips drawn as windowd
//! draws them, by the same library with the same theme, and does the
//! next thing:
//!
//! - rests the pointer on the close button, which lights and is named
//!   by a tip under it (ADR 0874), and presses a key, which takes the
//!   tip away;
//! - rests it on the minimize button for that one's name;
//! - takes it off the window while the program has the desktop take
//!   the light scheme, and rests it on the close button again, whose
//!   tip is the light scheme's;
//! - looks on while the program has the desktop take the high contrast
//!   scheme, the dark one in a named window colour at the most
//!   intensity, the light one in a colour of the person's own and a
//!   theme whose file the program wrote (ADRs 0870 to 0872);
//! - looks on while it takes frames of glass (ADR 0879), rests the
//!   pointer on the close button, which then glows onto its frame over
//!   a tip with a soft shadow all around it, and takes it off again
//!   for glass in the light scheme in another window colour;
//! - and last looks on while the desktop takes the look it starts in.
//!
//! The program changes the look as a person does: it writes
//! windowd.json and sends the desktop SIGUSR1 (ADR 0722). After each
//! change a second window of its own that asks for a part of its title
//! bar is told the bar's tone in the new look (ADR 0876). Last the host
//! clicks the close button: the program ends, the desktop with it, and
//! the consoles show.

use window_frame::{Button, Part};

use super::super::*;
use super::desktop_windows::{CARD_AND_TABLET, REST, click, place_of, point};

/// The window's title.
const TITLE: &str = "window-test";

/// The test.
pub const CASE: Case = Case {
    name: "desktop-looks",
    about: "the desktop's looks on a virtio graphics card (windowd(1), LOOKS), the screen compared at every step, pixel for pixel, with the frame and the tips drawn on the host with the same theme: the pointer rests on the close button and on the minimize button, each named by a tip under it that a key takes away (ADR 0874); the program writes one look after another into windowd.json and sends the desktop SIGUSR1: the light scheme, the high contrast one, the dark one in a named window colour, the light one in a colour of the person's own, a theme whose file it wrote, frames of glass in the dark scheme and in the light one, with the close button glowing under the pointer over a tip whose shadow is soft (ADR 0879), and the look the desktop starts in (ADRs 0870 to 0872); after each change a window that asks for a part of its title bar is told the bar's new tone (ADR 0876); a click on the close button ends the program, and the desktop with it",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "lockdep console-sign-in=off -- --services --posix /system/tests/posix/window-test in-desktop looks",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: CARD_AND_TABLET,
    script: desktop_looks,
    disks: &[],
    second: None,
};

fn desktop_looks(vm: &mut Vm, case: &Case) -> Result<(), String> {
    boot_report(vm, case)?;
    vm.expect("Boot complete.")?;
    let mut watch = screens::Watch::of_desktop(vm);
    let place = |watch: &screens::Watch, button| {
        place_of(&watch.window(TITLE)?, Part::Button(button))
    };

    // The key a step waits for goes down before the pointer moves: a
    // key takes a tip away, and none comes while the pointer stays on
    // its button.
    watch.step(vm, "shown")?;
    screens::Watch::go_on(vm)?;
    point(vm, place(&watch, Button::Close)?)?;

    watch.step(vm, "named")?;
    screens::Watch::go_on(vm)?;

    watch.step(vm, "hushed")?;
    screens::Watch::go_on(vm)?;
    point(vm, place(&watch, Button::Minimize)?)?;

    watch.step(vm, "minimize")?;
    screens::Watch::go_on(vm)?;
    point(vm, REST)?;

    watch.step(vm, "light")?;
    screens::Watch::go_on(vm)?;
    point(vm, place(&watch, Button::Close)?)?;

    watch.step(vm, "light-named")?;
    screens::Watch::go_on(vm)?;
    point(vm, REST)?;

    watch.steps(vm, &["high-contrast", "duke", "own", "plum"])?;

    watch.step(vm, "glass")?;
    screens::Watch::go_on(vm)?;
    point(vm, place(&watch, Button::Close)?)?;

    watch.step(vm, "glass-named")?;
    screens::Watch::go_on(vm)?;
    point(vm, REST)?;

    watch.step(vm, "glass-light")?;
    screens::Watch::go_on(vm)?;

    watch.step(vm, "designed")?;
    screens::Watch::go_on(vm)?;
    click(vm, place(&watch, Button::Close)?)?;
    screens::desktop_passed(vm)?;
    vm.expect_screen(&[&super::desktop_window::console_line(1), "# "])?;
    vm.expect_screen_without("error")
}
