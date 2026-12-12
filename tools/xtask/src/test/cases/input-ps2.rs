// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! QEMU's own PS/2 mouse on the i8042's second port (ADR 1133), on a
//! machine with no USB or virtio pointer, so that QMP's relative events
//! reach it. QEMU's firmware tables name it (PNP0F13), so the kernel
//! turns the second port on, probes the mouse with the IntelliMouse and
//! Explorer knocks, and logs it as a mouse with five buttons and a
//! wheel. display-test (`display-test input`, as in `input-devices`)
//! borrows the screens and says that the machine has a PS/2 keyboard and
//! a pointer, at `ps2` and `ps2-aux`. The mouse then reads its motion,
//! with the vertical axis turned over to the screen's down, the left
//! button, a notch of its wheel as 120, and the side and extra buttons
//! of the Explorer protocol, on its own file and on _/devices/mouse_;
//! the PS/2 keyboard reads nothing of it. Given back, the consoles are
//! typed into on the PS/2 keyboard, and `hardware inputs` lists the
//! mouse beside it.

use super::super::*;
use super::input_follow::{CMDLINE, Told, VIDEO, button, rel};

/// The test.
pub const CASE: Case = Case {
    name: "input-ps2",
    about: "QEMU's PS/2 mouse on the i8042's second port (ADR 1133): ACPI names it, so the kernel probes it with the IntelliMouse and Explorer knocks and reads it as a pointer with five buttons and a wheel; its motion with the vertical axis turned over, its buttons and a notch of its wheel as 120 read on its own file and on /devices/mouse, the PS/2 keyboard reads none of it, and hardware inputs lists it",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: CMDLINE,
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    // No USB or virtio pointer: QEMU gives the motion and buttons that no
    // pointer bound to the display takes to the first pointer it has,
    // which is then the PS/2 mouse.
    qemu: &[
        "-vga",
        "none",
        "-device",
        "VGA,id=video0",
        "-chardev",
        SERIAL_LINE[0],
        "-device",
        "isa-serial,index=1,chardev=line0",
    ],
    script: input_ps2,
    disks: &[],
    second: None,
};

/// What the kernel logs of the mouse once its probe ends.
const FOUND: &str = super::input_follow::PS2_MOUSE;
/// The mouse as display-test names it.
const MOUSE: &str = "PS/2 mouse";

fn input_ps2(vm: &mut Vm, case: &Case) -> Result<(), String> {
    let mut told = Told::start_with(vm, case, &[FOUND])?;
    let said = told.tell(vm, "borrow", "input: ours has the screens")?;
    for device in ["PS/2 keyboard is keyboard, at ps2", &format!("{MOUSE} is pointer, at ps2-aux")]
    {
        if !said.contains(&format!("input: device {device}")) {
            return Err(format!("display-test did not say `input: device {device}`:\n{said}"));
        }
    }
    // The mouse moves 10 right and 5 up, presses and lets go of the left
    // button, turns its wheel a notch away from the person, and presses
    // and lets go of the side button and the extra one. QEMU's Y counts
    // down; the PS/2 protocol's counts up, and the kernel turns it over.
    vm.input_events(VIDEO, &[rel("x", 10), rel("y", -5)])?;
    vm.input_events(VIDEO, &[button("left", true)])?;
    vm.input_events(VIDEO, &[button("left", false)])?;
    vm.input_events(VIDEO, &[button("wheel-up", true)])?;
    vm.input_events(VIDEO, &[button("side", true)])?;
    vm.input_events(VIDEO, &[button("side", false)])?;
    vm.input_events(VIDEO, &[button("extra", true)])?;
    vm.input_events(VIDEO, &[button("extra", false)])?;
    let mouse = format!("{MOUSE}, tied to ours");
    told.heard(
        vm,
        &[
            // Codes 272, 275 and 276 are BTN_LEFT, BTN_SIDE and BTN_EXTRA.
            (&mouse, "rel0:10 rel1:-5 +272 -272 rel11:120 +275 -275 +276 -276"),
            (
                "mouse, tied to ours",
                "10,-5,0,0,0,0,0,0 0,0,0,0,0,0,1,0 0,0,0,0,0,0,0,0 0,0,1,0,0,0,0,0 \
                 0,0,0,0,0,0,8,0 0,0,0,0,0,0,0,0 0,0,0,0,0,0,16,0 0,0,0,0,0,0,0,0",
            ),
            ("PS/2 keyboard, tied to ours", "nothing"),
        ],
    )?;
    told.tell(vm, "give", "input: the consoles have the screens")?;
    told.end(vm)?;
    on_the_consoles(vm)
}

/// The consoles' shell is typed into on the PS/2 keyboard, and the
/// command lists the mouse.
fn on_the_consoles(vm: &mut Vm) -> Result<(), String> {
    vm.type_text("clear; hardware inputs | grep -A3 'PS/2 mouse'\n")?;
    vm.expect_screen(&[
        MOUSE,
        "  Is:        pointer",
        "  Connected: PS/2, at ps2-aux",
        "5 buttons; a wheel",
    ])?;
    vm.type_text("poweroff\n")?;
    vm.expect("spark: asked to power off the machine")?;
    vm.expect("spark: every service has stopped")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}
