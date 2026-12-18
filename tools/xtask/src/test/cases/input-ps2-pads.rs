// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Synaptics and Elantech touchpads on the i8042's second port, each in
//! its own protocol (ADR 1138). QEMU has no such pad, so the kernel, started
//! with `selftest=ps2-pad`, has the root's file _/kernel/test/ps2-pad_:
//! writing a kind's name to it puts one of `radix_input::ps2pad::sim`'s
//! simulated pads behind the port in place of QEMU's mouse, and the thread
//! that reads the port probes it as it would a real pad; `play NAME` makes
//! it send a stream of packets, and `device` gives the port back to QEMU's
//! mouse. `hardware inputs --record` (as root, whoever has the screens)
//! writes what each device read, and the test checks the events in it.
//!
//! An image-sensor Synaptics pad is listed by `hardware inputs` as a
//! clickpad of five fingers with the TrackPoint behind it as a pointing
//! stick, each on `ps2-aux`. Its two fingers read as two slots and a
//! double tap, three as a triple tap, a press as the left button, and the
//! TrackPoint's motion and button on the TrackPoint's own device. A pad
//! that resets itself in the middle of a stream is probed again and read as
//! before. A profile-sensor pad counts three fingers. Elantech's version 4
//! pads, with and without the checksum in their packets, have a TrackPoint
//! and read two fingers; version 3, which gives no resolution, is listed
//! with a size taken as 70 by 50 millimeters. A mouse that answers the
//! Elantech knock and a Synaptics pad that refuses a command of its
//! protocol are read as mice, and no touchpad is listed. Given the port
//! back, QEMU's mouse is a mouse again and reads the motion QEMU
//! sends it.

use super::super::*;
use super::input_follow::{VIDEO, rel};

/// The test.
pub const CASE: Case = Case {
    name: "input-ps2-pads",
    about: "Synaptics and Elantech touchpads on the i8042's second port in their own protocols (ADR 1138), simulated behind the port by selftest=ps2-pad: an image-sensor Synaptics pad is a clickpad of five fingers whose two fingers read as two slots and a double tap, three as a triple tap and a press as the left button, its TrackPoint is a pointing stick of its own whose motion and button read, and a pad that resets itself is probed again and read as before; a profile-sensor pad counts three fingers; Elantech's version 4 pads, with and without checksums, have a TrackPoint and read two fingers, and version 3 is listed with a size of 70 by 50 millimeters; a mouse that answers the Elantech knock and a Synaptics pad that refuses a command are read as mice; given back, QEMU's mouse is a mouse again",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    // No program: Spark starts the console, as on a normal boot.
    cmdline: "selftest=ps2-pad init-after-selftest console-sign-in=off",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    // No USB or virtio pointer, so that QEMU's motion reaches the PS/2
    // mouse once it has the port back.
    qemu: &["-vga", "none", "-device", "VGA,id=video0"],
    script: input_ps2_pads,
    disks: &[],
    second: None,
};

/// The test hook's file.
const HOOK: &str = "/kernel/test/ps2-pad";

/// Where `hardware inputs --record` writes.
const RECORDS: &str = "/system/state/hardware";

/// What the kernel logs for QEMU's mouse, and for any device it reads as a
/// mouse, once its probe ends.
const MOUSE: &str = "Mouse: PS/2 mouse with ";

/// Writes `word` to the hook, which ends once the thread has done it.
fn write_hook(vm: &mut Vm, word: &str) -> Result<(), String> {
    vm.type_text(&format!("clear; echo {word} > {HOOK}\n"))
}

/// Puts the simulated pad `kind` behind the port, and waits for the kernel
/// to say that it reads the pad `name`, that it took the pad's size for
/// 70 by 50 millimeters if `guessed`, and that it reads its TrackPoint if
/// the pad has `stick`.
fn put_pad(vm: &mut Vm, kind: &str, name: &str, stick: bool, guessed: bool) -> Result<(), String> {
    write_hook(vm, kind)?;
    vm.expect("Mouse: a simulated device stands in for the one on the second PS/2 port")?;
    vm.expect(&format!("Mouse: {name} reads into /devices/input/"))?;
    if guessed {
        vm.expect(", its size taken as 70 by 50 mm")?;
    }
    if stick {
        vm.expect("Mouse: its TrackPoint reads into /devices/mouse and /devices/input/")?;
    }
    Ok(())
}

/// Lists the devices as `hardware inputs` does, those after the one
/// called `name`, and waits for the screen to show each of `lines`.
fn listed(vm: &mut Vm, name: &str, lines: &[&str]) -> Result<(), String> {
    vm.type_text(&format!("clear; hardware inputs | grep -A3 '{name}'\n"))?;
    vm.expect_screen(lines)
}

/// Defines the shell function `t LABEL PATTERN`, which says `LABEL is yes`
/// if a line of the recording in `$F` matches the pattern, and `LABEL is
/// no` if not. Neither is in the line that is typed.
fn define_check(vm: &mut Vm) -> Result<(), String> {
    vm.type_text("t() { grep -q \"$2\" $F && r=yes || r=no; echo \"$1 is $r\"; }\n")
}

/// What `hardware inputs --record` writes for an event, which ends the
/// line: the time in nanoseconds, the kind, the code and the value. Kinds
/// are 1 for a key and 2 and 3 for a relative and an absolute axis.
fn event(kind: u16, code: u16, value: i32) -> String {
    format!(" {kind} {code} {value}$")
}

/// Records what the device `name` reads while `word` is written to the
/// hook, and waits for the screen to say `yes` for each check of `checks`,
/// a label and the event it needs.
fn plays(vm: &mut Vm, name: &str, word: &str, checks: &[(&str, String)]) -> Result<(), String> {
    vm.type_text(&format!(
        "clear; rm -f {RECORDS}/input-*; hardware inputs --record '{name}' 5 >/dev/null & \
         p=$!; sleep 2; echo {word} > {HOOK}; wait $p; F=$(echo {RECORDS}/input-*)\n"
    ))?;
    let said: Vec<String> =
        checks.iter().map(|(label, pattern)| format!("t {label} '{pattern}'")).collect();
    vm.type_text(&format!("clear; {}\n", said.join("; ")))?;
    let wanted: Vec<String> = checks.iter().map(|(label, _)| format!("{label} is yes")).collect();
    let wanted: Vec<&str> = wanted.iter().map(String::as_str).collect();
    vm.expect_screen(&wanted).map_err(|why| format!("{name} read after `{word}`: {why}"))
}

fn input_ps2_pads(vm: &mut Vm, case: &Case) -> Result<(), String> {
    boot_report(vm, case)?;
    vm.expect("Boot complete.")?;
    vm.expect_anywhere(super::input_follow::PS2_MOUSE)?;
    vm.expect_screen(&[&format!("{RELEASE} {VERSION} (tty1)"), "# "])?;
    define_check(vm)?;
    synaptics_image(vm)?;
    put_pad(vm, "synaptics-profile", "Synaptics touchpad (profile sensor)", false, false)?;
    listed(vm, "profile sensor", &["  Is:        touchpad, 3 fingers,"])?;
    plays(
        vm,
        "Synaptics touchpad (profile sensor)",
        "play two-fingers",
        &[("profile-double", event(1, 333, 1))],
    )?;
    for kind in ["elantech-4", "elantech-4-crc"] {
        elantech_4(vm, kind)?;
    }
    put_pad(vm, "elantech-3", "Elantech touchpad (version 3)", false, true)?;
    listed(vm, "version 3", &["  Is:        touchpad, 3 fingers,"])?;
    plays(
        vm,
        "Elantech touchpad (version 3)",
        "play two-fingers",
        &[("version-3-double", event(1, 333, 1))],
    )?;
    left_as_mice(vm)?;
    qemus_mouse_again(vm)
}

/// An image-sensor Synaptics pad: listed, and its streams and its
/// TrackPoint's read, and one that resets itself comes back.
fn synaptics_image(vm: &mut Vm) -> Result<(), String> {
    const PAD: &str = "Synaptics touchpad (image sensor)";
    put_pad(vm, "synaptics-image", PAD, true, false)?;
    listed(
        vm,
        PAD,
        &["  Is:        touchpad, 5 fingers, clickpad,", "  Connected: PS/2, at ps2-aux"],
    )?;
    listed(
        vm,
        "TrackPoint",
        &[
            "  Is:        pointing stick",
            "  Connected: PS/2, at ps2-aux/trackpoint",
            "  Has:       3 buttons",
        ],
    )?;
    // Two fingers are the first two slots and a double tap, then both lift.
    plays(
        vm,
        PAD,
        "play two-fingers",
        &[
            ("second-slot", event(3, 47, 1)),
            ("two-down", event(1, 333, 1)),
            ("two-up", event(1, 333, 0)),
        ],
    )?;
    plays(vm, PAD, "play three-fingers", &[("three-down", event(1, 334, 1))])?;
    plays(
        vm,
        PAD,
        "play click",
        &[("click-down", event(1, 272, 1)), ("click-up", event(1, 272, 0))],
    )?;
    // The TrackPoint moves 5 along x and -3 along y, which the mouse
    // counts the other way up, and presses and lets go of its left button.
    plays(
        vm,
        "TrackPoint",
        "play stick",
        &[
            ("stick-x", event(2, 0, 5)),
            ("stick-y", event(2, 1, -3)),
            ("stick-press", event(1, 272, 1)),
            ("stick-release", event(1, 272, 0)),
        ],
    )?;
    write_hook(vm, "play reset")?;
    vm.expect(&format!("Mouse: the {PAD} reset itself; probing it again"))?;
    vm.expect(&format!("Mouse: the {PAD} came back as it was"))?;
    plays(vm, PAD, "play two-fingers", &[("again-two-down", event(1, 333, 1))])
}

/// An Elantech pad of version 4, with a TrackPoint, whose two fingers read.
fn elantech_4(vm: &mut Vm, kind: &str) -> Result<(), String> {
    const PAD: &str = "Elantech touchpad (version 4)";
    put_pad(vm, kind, PAD, true, false)?;
    listed(vm, PAD, &["  Is:        touchpad, 5 fingers"])?;
    listed(vm, "TrackPoint", &["  Is:        pointing stick"])?;
    plays(
        vm,
        PAD,
        "play two-fingers",
        &[("version-4-slot", event(3, 47, 1)), ("version-4-double", event(1, 333, 1))],
    )
}

/// A mouse that answers the Elantech knock, and a Synaptics pad that
/// refuses its protocol's first command, are read as mice.
fn left_as_mice(vm: &mut Vm) -> Result<(), String> {
    put_mouse(vm, "knocking-mouse", None)?;
    put_mouse(
        vm,
        "synaptics-refusing",
        Some(
            "Mouse: the Synaptics touchpad refused a command of its protocol; it is read as a mouse",
        ),
    )
}

/// Puts the simulated device `kind`, which the kernel reads as a mouse
/// after saying `why` if it does, and checks that it is listed as one.
fn put_mouse(vm: &mut Vm, kind: &str, why: Option<&str>) -> Result<(), String> {
    write_hook(vm, kind)?;
    vm.expect("Mouse: a simulated device stands in for the one on the second PS/2 port")?;
    if let Some(why) = why {
        vm.expect(why)?;
    }
    vm.expect(MOUSE)?;
    listed(vm, "PS/2 mouse", &["  Is:        pointer", "  Connected: PS/2, at ps2-aux"])?;
    // No device of the pad is left.
    vm.type_text("clear; echo pads $(hardware inputs | grep -c -e touchpad -e TrackPoint)\n")?;
    vm.expect_screen(&["pads 0"])
}

/// Given the port back, QEMU's mouse is probed as the mouse it is, and
/// reads the motion QEMU sends it.
fn qemus_mouse_again(vm: &mut Vm) -> Result<(), String> {
    write_hook(vm, "device")?;
    vm.expect("Mouse: the second PS/2 port is the device's again")?;
    vm.expect(super::input_follow::PS2_MOUSE)?;
    // QEMU moves the mouse 10 right and 5 up once the recording runs.
    vm.type_text(&format!(
        "clear; rm -f {RECORDS}/input-*; hardware inputs --record 'PS/2 mouse' 5 >/dev/null & \
         p=$!; sleep 2; echo ready $((6 * 7)); wait $p; F=$(echo {RECORDS}/input-*); \
         t right '{}'; t up '{}'\n",
        event(2, 0, 10),
        event(2, 1, -5)
    ))?;
    vm.expect_screen(&["ready 42"])?;
    vm.input_events(VIDEO, &[rel("x", 10), rel("y", -5)])?;
    vm.expect_screen(&["right is yes", "up is yes"])?;
    vm.type_text("poweroff\n")?;
    vm.expect("spark: asked to power off the machine")?;
    vm.expect("spark: every service has stopped")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}
