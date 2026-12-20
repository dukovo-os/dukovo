// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the desktop does for a person who sees the screen otherwise
//! (windowd(1), COLOR FILTERS and MAGNIFIER; windowd.json(5), TINT and the
//! key `pointer.locate`), on a machine with a virtio graphics card and
//! a tablet. Spark starts window-test, which runs the desktop with
//! itself in it (`window-test seeing`), says what the screen shows at
//! each step and waits.
//!
//! The program chooses one color filter after another, as a person
//! does: it writes windowd.json and sends the desktop SIGUSR1. At each
//! step the host works out what the screen shows through the filter of
//! the step, with the library windowd filters with, and compares the
//! screen with that pixel for pixel: the window, its frame, its title
//! and the ground (ADR 0887). The program then chooses the screen tint
//! of warmth 60 alone, after grayscale at half strength, and off again
//! (ADR 1171); the host compares the screen with what it shows without
//! either, changed by the filter and then the tint, which the same
//! library composes. After that the program chooses the pointer
//! locator off, then on (ADR 1172), and the host taps Ctrl: off, the
//! screen stays as it is, and so after Ctrl+C; on, the screen differs
//! within 68 points of the pointer's tip for a moment and is as it was
//! a second later, and Ctrl+C shows nothing. Then the host works the
//! keys:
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

use std::time::{Duration, Instant};

use crate::screen::Image;
use screen_colors::filter::{Filter, Kind};
use screen_colors::tint::tint;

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

/// The tint's warmth at its steps, as the program chooses it.
const WARMTH: u8 = 60;

/// How far from the pointer's tip the locator's rings reach at the
/// most, in points, which are pixels at a zoom of one (windowd's
/// `locator`).
const RINGS_REACH: i32 = 68;

/// How long the host looks at a screen that must show nothing new
/// after a tap of Ctrl, a little more than the rings' 600 ms.
const NOTHING_FOR: Duration = Duration::from_millis(1_000);

/// How long the host looks for the rings after a tap, at the most,
/// and how many times it taps again if it saw none.
const RINGS_WITHIN: Duration = Duration::from_millis(1_000);
const RINGS_TAPS: usize = 3;

/// How long after the rings were seen the screen has to be as it was
/// before them.
const GONE_WITHIN: Duration = Duration::from_millis(2_000);

/// The test.
pub const CASE: Case = Case {
    name: "desktop-seeing",
    about: "the desktop's color filters and its magnifier on a virtio graphics card (windowd(1), COLOR FILTERS and MAGNIFIER): the program chooses each of the six filters and grayscale at half strength in windowd.json, and the whole screen, the window with its frame and the ground, is compared pixel for pixel with what it shows without one, changed on the host by the library windowd filters with (ADR 0887); the program chooses the screen tint of warmth 60 alone and after grayscale at half strength, compared the same way, and off again (ADR 1171); with the pointer locator off a tap of Ctrl, and of Ctrl+C, changes nothing on the screen, and with it on a tap of Ctrl changes the screen only within 68 points of the pointer's tip and a second later the screen is as it was, while Ctrl+C changes nothing (ADR 1172); Super+Ctrl+C turns the filter off and on; Super+Plus enlarges the screen to twice its size about the pointer, the window's own pixels as squares, the view follows the pointer to the screen's corner, and Super+Esc turns the magnifier off (ADR 0886); Ctrl+Alt+Plus makes everything larger, which the program is told as the screen's zoom, and Ctrl+Alt+Minus puts the screen back as it was (ADR 0888); the desktop keeps what the keys chose in the person's own settings file",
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

/// The filter of `filter` and then the tint of [`WARMTH`], or none if
/// both are.
fn tinted(filter: Option<Filter>) -> Option<Filter> {
    let warm = tint(WARMTH)?;
    Some(filter.map_or(warm.filter(), |filter| filter.tinted(warm)))
}

/// Whether `a` and `b` show the same pixels, and if not, the places
/// where they differ.
fn differing_places(a: &Image, b: &Image) -> Vec<(i32, i32)> {
    if (a.width, a.height) != (b.width, b.height) {
        return vec![(0, 0)];
    }
    let places = (0..a.height).flat_map(|y| (0..a.width).map(move |x| (x, y)));
    places
        .filter(|&(x, y)| a.pixel(x, y) != b.pixel(x, y))
        .map(|(x, y)| (x as i32, y as i32))
        .collect()
}

/// Looks at the screen for `span` and fails if it ever differs from
/// `before`: nothing is to show after the key `key`.
fn stays_as(vm: &mut Vm, before: &Image, span: Duration, key: &str) -> Result<(), String> {
    let until = Instant::now() + span;
    while Instant::now() < until {
        let places = differing_places(before, &vm.screenshot_of(Some(0))?);
        if let Some(place) = places.first() {
            let count = places.len();
            return Err(format!("{count} pixels changed after {key}, the first at {place:?}"));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

/// Taps Ctrl and looks for the rings about the pointer's tip, at `tip`:
/// the screen differs from `before` for a moment, and only within
/// [`RINGS_REACH`] of the tip. Then waits for the screen to be as it
/// was. Taps again, up to [`RINGS_TAPS`] times, if a frame was not
/// taken while they showed.
fn rings_about(vm: &mut Vm, before: &Image, tip: (i32, i32)) -> Result<(), String> {
    for _ in 0..RINGS_TAPS {
        vm.press(&["ctrl"])?;
        let until = Instant::now() + RINGS_WITHIN;
        while Instant::now() < until {
            let places = differing_places(before, &vm.screenshot_of(Some(0))?);
            let far = |&&(x, y): &&(i32, i32)| {
                (x - tip.0).abs() > RINGS_REACH || (y - tip.1).abs() > RINGS_REACH
            };
            if let Some(place) = places.iter().find(far) {
                return Err(format!(
                    "after Ctrl the screen differs at {place:?}, further than {RINGS_REACH} from \
                     the pointer's tip at {tip:?}"
                ));
            }
            if !places.is_empty() {
                return gone(vm, before);
            }
        }
    }
    Err(format!(
        "no rings showed in {RINGS_TAPS} taps of Ctrl, each looked at for {RINGS_WITHIN:?}"
    ))
}

/// Waits until the screen is as `before`, for [`GONE_WITHIN`] at the
/// most, after the rings have been seen. They show for 600 ms, so a
/// second after is the time the person is promised.
fn gone(vm: &mut Vm, before: &Image) -> Result<(), String> {
    std::thread::sleep(Duration::from_millis(1_000));
    let until = Instant::now() + GONE_WITHIN;
    loop {
        let places = differing_places(before, &vm.screenshot_of(Some(0))?);
        if places.is_empty() {
            return Ok(());
        }
        if Instant::now() >= until {
            return Err(format!("{} pixels still differ a second after the rings", places.len()));
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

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
    watch.step(vm, "shown")?;
    // The desktop reads the tablet once it shows: a place pointed at
    // before that is lost, and the pointer stays in the screen's middle.
    point(vm, REST)?;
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

    // The tint, alone and after the filter, and off again.
    watch.filtered(tinted(None));
    watch.step(vm, "warm")?;
    screens::Watch::go_on(vm)?;
    watch.filtered(tinted(half));
    watch.step(vm, "warm-half")?;
    screens::Watch::go_on(vm)?;
    watch.filtered(None);
    watch.step(vm, "cool")?;
    screens::Watch::go_on(vm)?;

    // The locator: the pointer is at rest, and the rings are about its
    // tip. Off, a tap of Ctrl shows nothing, nor does Ctrl+C.
    watch.step(vm, "locate-off")?;
    let tip = REST;
    let before = vm.screenshot_of(Some(0))?;
    vm.press(&["ctrl"])?;
    stays_as(vm, &before, NOTHING_FOR, "a tap of Ctrl with the locator off")?;
    vm.press(&["ctrl-c"])?;
    stays_as(vm, &before, NOTHING_FOR, "Ctrl+C with the locator off")?;
    screens::Watch::go_on(vm)?;

    watch.step(vm, "locate-on")?;
    let before = vm.screenshot_of(Some(0))?;
    rings_about(vm, &before, tip)?;
    vm.press(&["ctrl-c"])?;
    stays_as(vm, &before, NOTHING_FOR, "Ctrl+C with the locator on")?;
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
