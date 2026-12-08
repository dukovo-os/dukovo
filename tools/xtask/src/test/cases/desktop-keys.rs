// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The desktop's aids for the keyboard (desktop(1), KEYS), on a machine
//! with a virtio graphics card and a tablet. Spark starts window-test,
//! which runs the desktop with itself in it (`window-test keys`) and
//! shows two windows. At each of the program's steps the host presses
//! keys, one at a time, each let go before the next, and the program
//! goes on to its next step once its windows have heard what those keys
//! should do:
//!
//! - Shift five times turns sticky keys on (ADR 0889): Alt, and then
//!   Tab, go to the window used before, as the two held together do;
//! - Shift five times turns them off: Alt, and then Tab, are a key of
//!   the program's, and the window stays;
//! - with the pointer on the first window, Alt+Left Shift+Num Lock
//!   turns mouse keys on (ADR 0893): 6 of the number pad moves the
//!   pointer a pixel to the right at each tap, 5 presses the left
//!   button, and after Minus the right one;
//! - Alt+Left Shift+Num Lock turns them off, and the pad's 6 is a key
//!   of the program's again;
//! - Super+Shift+N closes the desktop's notices that said so, all at
//!   once; the program sends a notification that stays, and the key
//!   closes that too: each time the screen then shows the two windows
//!   and nothing over them, pixel for pixel.
//!
//! The space bar ends the last step: the program ends, the desktop with
//! it, and the consoles show.

use super::super::*;
use super::desktop_windows::{CARD_AND_TABLET, REST, point};

/// The first window's title.
const TITLE: &str = "window-test";

/// The test.
pub const CASE: Case = Case {
    name: "desktop-keys",
    about: "the desktop's aids for the keyboard on a virtio graphics card (desktop(1), KEYS), each checked by what the program's two windows hear: Shift five times turns sticky keys on, and Alt and then Tab go to the window used before; five times more turns them off, and Tab is the program's key (ADR 0889); Alt+Left Shift+Num Lock turns mouse keys on, the pad's 6 moves the pointer a pixel a tap, 5 presses the left button and after Minus the right one, and with mouse keys off the pad's 6 is a key again (ADR 0893); Super+Shift+N closes the notices that said so, all that show, and then a notification that stays, and the screen shows the windows with nothing over them, pixel for pixel",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "lockdep console-sign-in=off -- --services --posix /system/tests/posix/window-test in-desktop keys",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: CARD_AND_TABLET,
    script: desktop_keys,
    disks: &[],
    second: None,
};

/// Presses each of `keys` and lets it go, one after the other.
fn taps(vm: &mut Vm, keys: &[&str]) -> Result<(), String> {
    keys.iter().try_for_each(|key| vm.press(&[key]))
}

/// The keys that turn sticky keys on or off, and then Alt and Tab in
/// turn.
const SHIFTS_ALT_TAB: [&str; 7] = ["shift", "shift", "shift", "shift", "shift", "alt", "tab"];

/// The chord that turns mouse keys on or off.
const MOUSE_KEYS: &str = "alt-shift-num_lock";

/// The chord that closes the notifications that show.
const CLOSE_NOTICES: &str = "meta_l-shift-n";

fn desktop_keys(vm: &mut Vm, case: &Case) -> Result<(), String> {
    boot_report(vm, case)?;
    vm.expect("Boot complete.")?;
    let mut watch = screens::Watch::of_desktop(vm);
    point(vm, REST)?;

    // Sticky keys on, and off.
    watch.arrive(vm, "two")?;
    taps(vm, &SHIFTS_ALT_TAB)?;
    watch.arrive(vm, "stuck")?;
    taps(vm, &SHIFTS_ALT_TAB)?;

    // The pointer, on the first window's own pixels.
    watch.arrive(vm, "unstuck")?;
    let surface = watch.window(TITLE)?.layout.surface;
    let middle = (surface.x + surface.w / 2, surface.y + surface.h / 2);
    point(vm, watch.window(TITLE)?.at(middle.0, middle.1))?;

    // Mouse keys.
    watch.arrive(vm, "pointed")?;
    taps(vm, &[MOUSE_KEYS, "kp_6", "kp_6", "kp_6"])?;
    watch.arrive(vm, "moved")?;
    taps(vm, &["kp_5"])?;
    watch.arrive(vm, "pressed")?;
    taps(vm, &["kp_subtract", "kp_5"])?;
    watch.arrive(vm, "right")?;
    taps(vm, &[MOUSE_KEYS, "kp_6"])?;

    // The desktop's notices that sticky keys and mouse keys went on and
    // off show still, unless their time is over: the key closes all
    // that do. The pointer is off the windows by then.
    watch.arrive(vm, "walked")?;
    point(vm, REST)?;
    vm.press(&[CLOSE_NOTICES])?;
    watch.look(vm).map_err(|why| format!("after Super+Shift+N closed the notices: {why}"))?;
    screens::Watch::go_on(vm)?;

    // The notification that stays is over what the program said, the
    // only one now, until the key closes it.
    watch.arrive(vm, "noticed")?;
    watch.covered(vm)?;
    vm.press(&[CLOSE_NOTICES])?;
    watch.look(vm).map_err(|why| format!("after Super+Shift+N: {why}"))?;
    screens::Watch::go_on(vm)?;

    screens::desktop_passed(vm)?;
    vm.expect_screen(&[&super::desktop_window::console_line(1), "# "])?;
    vm.expect_screen_without("error")
}
