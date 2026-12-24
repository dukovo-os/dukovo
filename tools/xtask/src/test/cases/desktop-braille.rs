// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A braille display in the desktop (ADRs 0882, 0883), with no speech:
//! the display of the `braille` case, answered by the test. Alice
//! signs in at the console and starts the desktop with the terminal. Nothing reads the screens to her yet, and the
//! desktop runs no reader. Then the display is plugged in: consoled
//! tells the window server that a display reads, the window server
//! starts desktop-reader(8), and what the reader is on is what the
//! display shows, through the window server and consoled:
//!
//! - the line of the terminal's screen the shell's cursor is on;
//! - a routing key moves the shell's cursor, by the keys BRLTTY types,
//!   which consoled tells the window server and the window server
//!   gives the terminal: what is typed next goes where the key was;
//! - the window menu, which is the window server's own;
//! - consoled's own menu after Ctrl+Alt+Delete, on its own row under
//!   the desktop's, and the terminal's line again after Esc.
//!
//! The display is unplugged, the terminal's shell ends, the desktop
//! with it, and nothing was said of an error at her console.

use std::time::{Duration, Instant};

use super::super::*;
use super::braille::Display;
use super::desktop_terminal::{DISKS, alice_signs_in_to_the_terminal, window_shows};
use super::desktop_windows::{REST, point};

/// The machine's graphics card with its tablet, and the braille
/// display on its line.
const MACHINE: &[&str] = &[
    "-vga",
    "none",
    "-device",
    "virtio-gpu-pci,id=gpu0,xres=1024,yres=768",
    "-device",
    "virtio-tablet-pci,display=gpu0",
    "-chardev",
    BRAILLE_LINE,
    "-device",
    "usb-braille,bus=xhci.0,chardev=braille,id=display",
];

/// The test.
pub const CASE: Case = Case {
    name: "desktop-braille",
    about: "a braille display in the desktop, with no speech (ADRs 0882, 0883): plugged in while alice's desktop runs, the window server starts desktop-reader for it; the display shows the line of the terminal the shell's cursor is on, its routing key moves the shell's cursor through consoled and the window server, it shows the window menu, and consoled's own menu after Ctrl+Alt+Delete on its own row",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "lockdep",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: MACHINE,
    script: desktop_braille,
    disks: DISKS,
    second: None,
};

/// How long the display is served after a routing key, for BRLTTY to
/// type the keys that move the cursor and see it moved.
pub(super) const ROUTING: Duration = Duration::from_secs(4);

/// Serves the display's line for `time`.
pub(super) fn serve_for(display: &mut Display, time: Duration) -> Result<(), String> {
    let until = Instant::now() + time;
    while Instant::now() < until {
        display.serve()?;
    }
    Ok(())
}

fn desktop_braille(vm: &mut Vm, case: &Case) -> Result<(), String> {
    alice_signs_in_to_the_terminal(vm, case)?;
    vm.expect_anywhere("brailled: looking for a braille display")?;
    answer_prompt(vm, "$", "clear; desktop terminal; echo \"desktop $?\"")?;
    vm.expect("consoled: the screens are lent to another program")?;
    // The terminal's window shows before anything is typed into it.
    window_shows(vm)?;
    point(vm, REST)?;
    // A short prompt, so that the lines below fit the display's 40
    // cells. The log's line says the terminal's shell runs.
    vm.type_text("PS1='% '; logger shell ready\n")?;
    vm.expect("alice: shell ready")?;

    // Plugged in under a desktop that had no reader: the line the
    // shell's cursor is on.
    let mut display = Display::plug_in(&braille_line(vm.dir(), case.name))?;
    vm.expect_anywhere(
        "brailled: found Baum SuperVario 40 on /devices/ttyUSB0: starting BRLTTY with its bm driver",
    )?;
    vm.expect_anywhere("consoled: braille display connected")?;
    vm.type_text("logger dukovo-braille")?;
    let shown = display.expect("% logger dukovo-braille")?;
    // The routing key over the d moves the cursor there: what is
    // typed next goes before it.
    let d = shown.find("dukovo").ok_or("no dukovo")?;
    display.route(d)?;
    serve_for(&mut display, ROUTING)?;
    vm.type_text("x\n")?;
    vm.expect("alice: xdukovo-braille")?;

    // The window server's own menu, with the cursor on its first
    // letter, whose dots 7 and 8 hide that it is a capital.
    vm.press(&["alt-spc"])?;
    display.expect("indow menu")?;
    vm.press(&["esc"])?;
    display.expect("% ")?;

    // consoled's own row, below the desktop's: its menu, in front of
    // the desktop, and the terminal's line again behind it.
    vm.press(&["ctrl-alt-delete"])?;
    display.expect("trl+Alt+Delete")?;
    vm.press(&["esc"])?;
    display.expect("% ")?;

    // Unplugged, BRLTTY is stopped, and the desktop goes on.
    vm.monitor("device_del display")?;
    drop(display);
    vm.expect_anywhere("brailled: Baum SuperVario 40 was unplugged: stopping BRLTTY")?;
    vm.type_text("logger still here\n")?;
    vm.expect("alice: still here")?;

    // Her shell's end closes the terminal, and the desktop with it.
    vm.type_text("exit\n")?;
    vm.expect_screen(&["desktop 0"])?;
    vm.expect_screen_without("error")
}
