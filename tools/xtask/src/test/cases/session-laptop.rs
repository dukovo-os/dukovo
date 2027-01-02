// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The lid, the brightness and the battery at the screens (ADRs 1134 to
//! 1136), on the machine of `acpi-power`: QEMU with the test's SSDT,
//! whose methods the kernel's test hook runs (`selftest=acpi-method`) to
//! close and open the lid, press a brightness key and plug the adapter
//! in and out.
//!
//! The first boot sets sessiond up as session-sign-in does, with nothing
//! that locks or turns the screens off on its own time, and a lid that
//! locks where it would put the machine to sleep, which session-sleep
//! tests; and writes alice
//! two scripts: one that runs a method, and one that runs methods from
//! the background once her desktop is in front, so that they come while
//! it shows. In the second boot alice signs in at the sign-in
//! screen, and at console 1 plugs the adapter in, which sessiond says
//! (`Charging, 75%`). Back at her desktop, the lid closes: sessiond
//! locks her session and turns the screens off, a key turns them on to
//! the lock screen, and the lid opening is said. The brightness key
//! that comes next reaches her window server, which asks sessiond for
//! the step: the backlight goes a step up, as its class file says, her
//! desktop shows the level pixel for pixel as window-frame draws it,
//! and `brightness` says how bright that looks. Pulling the adapter is
//! said (`On battery, 75%`), and `battery` says so. The power button then
//! turns the machine off: Spark has sessiond sign her out before it stops
//! the first service (ADR 1129).
//!
//! Not checked here: the battery in the sign-in screens' corner, which
//! session-screens' host tests compare pixel for pixel.

use window_frame::level::{self, Icon, Level, Shows};
use window_frame::letters::{Fixed, Fonts, Letters};
use window_frame::theme::Source;
use window_frame::{Canvas, Theme};

use super::super::*;
use super::session_prompts::people_in_front;
use super::session_sign_in::{ALICE_PASSWORD, DISKS, opened, prepare, write_script};
use super::session_switching::alice_at_console;
use crate::screen::Image;

/// The machine's graphics card and its tablet, as session-sign-in's,
/// and the test's SSDT.
const QEMU: &[&str] = &[
    "-vga",
    "none",
    "-device",
    "virtio-gpu-pci,id=gpu0,xres=1024,yres=768",
    "-device",
    "virtio-tablet-pci,display=gpu0",
    "-acpitable",
    POWER_TABLE,
];

/// The test.
pub const CASE: Case = Case {
    name: "session-laptop",
    about: "the lid, the brightness and the battery at the screens (ADRs 1134 to 1136), on acpi-power's machine: with alice signed in at the sign-in screen, plugging the adapter in is said by sessiond; closing the lid locks her session and turns the screens off, a key turns them on to the lock screen; a brightness key that her window server hears moves the backlight a step through sessiond, as the class file and brightness say; pulling the adapter is said, and battery says so; the power button signs her out before the services stop",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "lockdep",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: QEMU,
    script: set_up_first,
    disks: DISKS,
    second: Some(SecondBoot {
        cmdline: "lockdep selftest=acpi-method init-after-selftest",
        before: nothing_between,
        script: laptop,
    }),
};

/// `method.sh NAME`: runs the SSDT's test method `NAME`, as
/// acpi-power's `run_method` does.
const METHOD_LINES: &[&str] = &["printf \"%s\\n\" \"\\_SB.TEST.$1\" > /kernel/test/acpi-method"];

/// `later.sh NAME...`: once alice's desktop is in front, and 3 seconds
/// more for the host to take its picture, runs each method named, 10
/// seconds apart.
const LATER_LINES: &[&str] = &[
    "until session list | grep -q \" alice .*front\"; do sleep 0.5; done",
    "sleep 3",
    "for name in \"$@\"; do sh /users/alice/method.sh $name; sleep 10; done",
];

/// The backlight of the SSDT's video bus, as the kernel names it.
const BACKLIGHT: &str = "/kernel/class/backlight/acpi_video0";

fn set_up_first(vm: &mut Vm, case: &Case) -> Result<(), String> {
    // Zero is never, for lock_after and for both screens' times.
    let lines = ["screen-off = 0", "sign-in-screen-off = 0", "lid-close = \"lock\""];
    prepare(vm, case, 0, &lines)?;
    write_script(vm, "~/method.sh", METHOD_LINES)?;
    write_script(vm, "~/later.sh", LATER_LINES)?;
    vm.press_power_button()?;
    vm.expect("spark: every service has stopped")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}

fn laptop(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    vm.expect_anywhere("sessiond: the brightness is acpi_video0's, a firmware backlight")?;
    people_in_front(vm)?;
    vm.press(&["ret"])?;
    vm.expect("sessiond: the screens show the panel of alice")?;
    vm.type_text(&format!("{ALICE_PASSWORD}\n"))?;
    let alice = opened(vm, "alice")?;
    vm.expect(&format!("sessiond: session {alice} is in front"))?;

    // The SSDT's battery starts at 75%, discharging.
    vm.press(&["ctrl-alt-f1"])?;
    alice_at_console(vm)?;
    unlock(vm)?;
    answer_prompt(vm, "$", "clear; elevate sh ~/method.sh ACON; echo \"plugged $?\"")?;
    vm.expect("sessiond: Charging, 75%")?;
    vm.expect_screen(&["plugged 0"])?;

    lid(vm, alice)?;
    brightness(vm, alice)?;

    answer_prompt(vm, "$", "clear; elevate sh ~/method.sh ACOF; echo \"pulled $?\"")?;
    vm.expect("sessiond: On battery, 75%")?;
    answer_prompt(vm, "$", "clear; battery")?;
    vm.expect_screen(&["75% on battery"])?;

    vm.press_power_button()?;
    vm.expect("spark: shutting down to power off: signing out the screens")?;
    vm.expect("sessiond: the machine shuts down: signing out alice")?;
    vm.expect(&format!("sessiond: session {alice} ended: forced"))?;
    vm.expect("spark: shutting down to power off: stopping ")?;
    vm.expect("spark: every service has stopped")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}

/// Has root run the methods `names` from the background with
/// `later.sh`, and shows alice's desktop meanwhile.
fn later(vm: &mut Vm, alice: u64, names: &str) -> Result<(), String> {
    // With its own descriptors elsewhere, elevate gives the command no
    // terminal of its own, whose end would hang later.sh up (elevate(8)).
    answer_prompt(
        vm,
        "$",
        &format!(
            "clear; elevate sh -c 'sh /users/alice/later.sh {names} > /dev/null 2>&1 &' \
             < /dev/null > /dev/null 2>&1; echo \"later $?\""
        ),
    )?;
    vm.expect_screen(&["later 0"])?;
    vm.press(&["alt-f7"])?;
    vm.expect(&format!("sessiond: session {alice} is in front"))
}

/// The lid closes with alice's desktop in front, and opens after a key
/// turned the screens on.
fn lid(vm: &mut Vm, alice: u64) -> Result<(), String> {
    later(vm, alice, "LIDC LIDO")?;
    vm.expect("sessiond: the lid closed")?;
    vm.expect(&format!("sessiond: the lid locks session {alice}"))?;
    vm.expect(&format!("sessiond: session {alice} is locked"))?;
    vm.expect(&format!("sessiond: took the front back from session {alice}"))?;
    vm.expect("sessiond: the lid turns the screens off")?;
    vm.press(&["esc"])?;
    vm.expect("sessiond: input turns the screens on")?;
    vm.expect(&format!("sessiond: the screens show the lock of session {alice}"))?;
    vm.expect("sessiond: the lid opened")?;
    vm.type_text(&format!("{ALICE_PASSWORD}\n"))?;
    vm.expect(&format!("sessiond: session {alice} is unlocked"))?;
    vm.expect(&format!("sessiond: session {alice} is in front"))
}

/// The brightness key comes with alice's desktop in front: from the
/// firmware's level 4 of 6 the backlight goes to 5, which looks 89%
/// bright on sessiond's curve, and her desktop shows that level.
fn brightness(vm: &mut Vm, alice: u64) -> Result<(), String> {
    vm.press(&["ctrl-alt-f1"])?;
    alice_at_console(vm)?;
    answer_prompt(vm, "$", &format!("clear; echo \"level was $(cat {BACKLIGHT}/brightness)\""))?;
    vm.expect_screen(&["level was 4"])?;
    later(vm, alice, "BRUP")?;
    // Her desktop as it is drawn, before the key comes.
    std::thread::sleep(Duration::from_secs(1));
    let before = vm.screenshot()?;
    vm.expect("sessiond: the brightness of acpi_video0 is 5 (89%)")?;
    level_shows(vm, &before, 89)?;
    vm.press(&["ctrl-alt-f1"])?;
    alice_at_console(vm)?;
    unlock(vm)?;
    answer_prompt(
        vm,
        "$",
        &format!(
            "clear; sh -c 'n=0; until [ \"$(cat {BACKLIGHT}/actual_brightness)\" = 5 ] || \
             [ $n = 40 ]; do sleep 0.5; n=$((n + 1)); done'; \
             echo \"level is $(cat {BACKLIGHT}/actual_brightness)\"; elevate brightness"
        ),
    )?;
    vm.expect_screen(&["level is 5", "89%"])
}

/// Waits for the screen to show the brightness level at `percent` over
/// `before`, the picture of the desktop just before, pixel for pixel as
/// windowd draws it with window-frame in the built-in theme: for up to 3
/// seconds, as the level shows for a second and a half.
fn level_shows(vm: &mut Vm, before: &Image, percent: u8) -> Result<(), String> {
    let theme = Theme::basic();
    // The image's fonts, or the consoles' letters where it has not the
    // theme's family, as windowd chooses.
    let letters: Box<dyn Letters> =
        match Fonts::load(&[vm.fonts().into()], &Source::built_in().fonts()) {
            Ok(fonts) => Box::new(fonts),
            Err(_) => Box::new(Fixed::new()),
        };
    let shown = Level { icon: Icon::Brightness, shows: Shows::Percent(percent) };
    let screen = window_frame::Rect::new(0, 0, before.width as i32, before.height as i32);
    let corner = level::place(&theme, level::size(&theme, letters.as_ref()), screen);
    let bounds = level::bounds(&theme, letters.as_ref());
    let mut drawn = vec![0; Canvas::bytes_of(&bounds)];
    level::draw(&theme, letters.as_ref(), &shown, &mut Canvas::over(bounds, &mut drawn));
    let (left, top) = (corner.0 + bounds.x, corner.1 + bounds.y);
    let wanted: Vec<((usize, usize), [u8; 3])> = drawn
        .as_chunks::<4>()
        .0
        .iter()
        .enumerate()
        .filter_map(|(index, pixel)| {
            let x = usize::try_from(left + index as i32 % bounds.w).ok()?;
            let y = usize::try_from(top + index as i32 / bounds.w).ok()?;
            (x < before.width && y < before.height)
                .then(|| ((x, y), window_frame::shown_over(*pixel, before.pixel(x, y))))
        })
        .collect();
    let until = Instant::now() + Duration::from_secs(3);
    loop {
        let image = vm.screenshot()?;
        let wrong = wanted.iter().filter(|&&((x, y), pixel)| image.pixel(x, y) != pixel).count();
        if wrong == 0 {
            return Ok(());
        }
        if Instant::now() >= until {
            return Err(format!(
                "the brightness level is not as drawn: {wrong} of its {} pixels differ",
                wanted.len()
            ));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}
