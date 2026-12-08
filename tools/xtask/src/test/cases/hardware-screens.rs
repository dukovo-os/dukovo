// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! *hardware check screens* has a person look at each screen (ADR
//! 0890), on a machine with two screens of a virtio graphics card.
//! alice, the owner, signs in at the console and starts a desktop whose
//! command is the check, as an administrator through elevate.
//! screen-check(8) fills the first screen with its pages: the host
//! waits for the page of words, and then for each of the eight
//! pictures, which it compares with what the manual page says the
//! picture is, pixel for pixel over the whole screen, and presses the
//! space bar. At the question it answers Y: the screen was whole. The
//! pages come again on the second screen, at that screen's size, where
//! it answers N and marks the lines.
//!
//! The check ends, and the desktop with it. Its result has the first
//! screen passed, at its size, and the second failed for its lines
//! (HW-182), with status 1, and *hardware last* shows the same.

use super::super::*;
use crate::screen::Image;

/// The size of the first screen, and of the monitor the host plugs
/// into the second.
const FIRST: (usize, usize) = (1024, 768);
const SECOND: (usize, usize) = (800, 600);

/// alice's password.
const PASSWORD: &str = "queen of hearts";

/// How long a page has to show after the key that asks for it.
const PATIENCE: Duration = Duration::from_secs(30);

/// The colors of the last picture's bars, from the left
/// (screen-check(8), THE PICTURES).
const BARS: [[u8; 3]; 8] = [
    [255, 255, 255],
    [255, 255, 0],
    [0, 255, 255],
    [0, 255, 0],
    [255, 0, 255],
    [255, 0, 0],
    [0, 0, 255],
    [0, 0, 0],
];

/// The pictures' names, in the order they show.
const PICTURES: [&str; 8] =
    ["red", "green", "blue", "white", "black", "the gray ramp", "the grid", "the color bars"];

/// The test.
pub const CASE: Case = Case {
    name: "hardware-screens",
    about: "hardware check screens on two screens of a virtio graphics card (ADR 0890): alice starts a desktop whose command is the check, through elevate; screen-check fills the first screen with each of its eight pictures, compared pixel for pixel with what its manual page says they are, and is answered Y at its question; on the second screen, at that screen's size, the same pictures, answered N with the lines marked; the result has the first screen passed and the second failed with HW-182, the status is 1, and hardware last shows the same",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    // As a normal boot: Spark starts the services, consoled, authd and
    // inputd among them.
    cmdline: "lockdep",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: &[
        "-vga",
        "none",
        "-device",
        "virtio-gpu-pci,id=gpu0,max_outputs=2,xres=1024,yres=768",
        "-vnc",
        screens::SCREEN_VIEW[0],
        "-vnc",
        screens::SCREEN_VIEW[1],
    ],
    script: hardware_screens,
    disks: &[],
    second: None,
};

/// What the pixel (`x`, `y`) of picture `nth` is on a screen of
/// `width` by `height` pixels, as screen-check(8) says the pictures
/// are: three plain colors, white, black, a ramp of 32 grays from black
/// at the left to white at the right, a grid of gray lines every 32
/// pixels on black inside a white line at the screen's edge and a red
/// one next to it, and eight bars of color.
fn pictured(nth: usize, (width, height): (usize, usize), (x, y): (usize, usize)) -> [u8; 3] {
    match nth {
        0 => [255, 0, 0],
        1 => [0, 255, 0],
        2 => [0, 0, 255],
        3 => [255; 3],
        4 => [0; 3],
        5 => [((x * 32 / width).min(31) * 255 / 31) as u8; 3],
        6 => match x.min(y).min(width - 1 - x).min(height - 1 - y) {
            0 => [255; 3],
            1 => [255, 0, 0],
            _ if x % 32 == 0 || y % 32 == 0 => [128; 3],
            _ => [0; 3],
        },
        _ => BARS[(x * 8 / width).min(7)],
    }
}

/// Why `image` is not picture `nth` on a screen of `size`, or `None`
/// if it is, to the last pixel.
fn not_pictured(image: &Image, nth: usize, size: (usize, usize)) -> Option<String> {
    if (image.width, image.height) != size {
        return Some(format!("it is {}x{}, not {size:?}", image.width, image.height));
    }
    let places = (0..size.1).flat_map(|y| (0..size.0).map(move |x| (x, y)));
    let mut wrong = places.filter(|&(x, y)| image.pixel(x, y) != pictured(nth, size, (x, y)));
    let (x, y) = wrong.next()?;
    Some(format!(
        "{} pixels are not the picture's, the first at ({x}, {y}): {:?}, not {:?}",
        wrong.count() + 1,
        image.pixel(x, y),
        pictured(nth, size, (x, y))
    ))
}

/// Why `image` is no page of words, or `None` if it is one: white
/// letters on black over the whole screen of `size`. No picture is
/// that, and neither is the desktop's ground. A console with a line
/// typed on it is, which is why the consoles are cleared before the
/// check starts.
fn not_words(image: &Image, size: (usize, usize)) -> Option<String> {
    if (image.width, image.height) != size {
        return Some(format!("it is {}x{}, not {size:?}", image.width, image.height));
    }
    let places = || (0..size.1).flat_map(|y| (0..size.0).map(move |x| (x, y)));
    let of = |color: [u8; 3]| places().filter(|&(x, y)| image.pixel(x, y) == color).count();
    let (all, black, white) = (size.0 * size.1, of([0; 3]), of([255; 3]));
    let edge = (0..size.0).all(|x| image.pixel(x, 0) == [0; 3]);
    let words = edge && black * 10 > all * 8 && white * 1000 > all && white * 10 < all;
    (!words).then(|| format!("{black} of its {all} pixels are black and {white} white"))
}

/// Looks at screen `head` of the card until `wrong` finds nothing
/// wrong with it. `what` names what is waited for.
fn shows(
    vm: &mut Vm,
    head: usize,
    what: &str,
    wrong: impl Fn(&Image) -> Option<String>,
) -> Result<(), String> {
    let until = Instant::now() + PATIENCE;
    loop {
        let Some(why) = wrong(&vm.screenshot_of(Some(head))?) else {
            return Ok(());
        };
        if Instant::now() >= until {
            return Err(format!("screen {} does not show {what}: {why}", head + 1));
        }
        std::thread::sleep(Duration::from_millis(300));
    }
}

/// Goes through screen-check's pages on screen `head`, of `size`, up
/// to its question: the page that names the screen, and each picture.
fn looks_at(vm: &mut Vm, head: usize, size: (usize, usize)) -> Result<(), String> {
    shows(vm, head, "the page that names the screen", |image| not_words(image, size))?;
    for (nth, name) in PICTURES.into_iter().enumerate() {
        vm.press(&["spc"])?;
        shows(vm, head, name, |image| not_pictured(image, nth, size))?;
    }
    vm.press(&["spc"])?;
    shows(vm, head, "the question", |image| not_words(image, size))
}

/// A line that says how many lines of `file` match `pattern`, whatever
/// their letters' case, as `label 1` for one.
fn count(label: &str, pattern: &str, file: &str) -> String {
    format!("echo \"{label} $(grep -c -i -E '{pattern}' {file})\"")
}

fn hardware_screens(vm: &mut Vm, case: &Case) -> Result<(), String> {
    owner_signs_in(vm, case)?;
    // A monitor on the second screen: the consoles are on it too, and
    // the desktop will be.
    vm.plug_monitor(case, 1, (SECOND.0 as u16, SECOND.1 as u16))?;
    vm.expect_anywhere("consoled: screen 2: console of ")?;

    // The check, as an administrator, in a desktop of her own that ends
    // when the check does.
    let check = format!(
        "clear; desktop sh -c 'echo \"{PASSWORD}\" | elevate -S hardware check screens \
         > /tmp/screens.txt; echo $? > /tmp/screens.status'"
    );
    answer_prompt(vm, "$", &check)?;
    // The command's own line is white letters on black too, and a key
    // pressed while the consoles still have the keyboard is not the
    // check's: the first page is looked for once the consoles, cleared,
    // have lent the screens.
    vm.expect_anywhere("consoled: the screens are lent to another program")?;

    // The first screen was whole.
    looks_at(vm, 0, FIRST)?;
    vm.press(&["y"])?;
    // The second showed lines: N, the second thing of the list, Enter.
    looks_at(vm, 1, SECOND)?;
    vm.press(&["n"])?;
    vm.press(&["2"])?;
    vm.press(&["ret"])?;

    // The desktop ended with the check. The first screen passed at its
    // size, the second failed for its lines, and the status says so.
    let (first, second) = (
        format!(
            "^screens +[^ ]+ +passed +every picture was whole and even, at {} by {}$",
            FIRST.0, FIRST.1
        ),
        "^screens +[^ ]+ lines +failed +lines or bands were seen".to_string(),
    );
    let reading = [
        "clear; echo \"status $(cat /tmp/screens.status)\"".to_string(),
        count("first", &first, "/tmp/screens.txt"),
        count("second", &second, "/tmp/screens.txt"),
        count("id", "HW-182", "/tmp/screens.txt"),
    ];
    answer_prompt_within(vm, "$", &reading.join("; "), 120)?;
    vm.expect_screen(&["status 1", "first 1", "second 1", "id 1"])?;

    // The run's result is kept: hardware last shows it.
    let last = format!(
        "clear; echo \"{PASSWORD}\" | elevate -S hardware last > /tmp/last.txt; echo \"last $?\"; \
         {}; {}",
        count("last-first", &first, "/tmp/last.txt"),
        count("last-second", &second, "/tmp/last.txt"),
    );
    answer_prompt(vm, "$", &last)?;
    vm.expect_screen(&["last 1", "last-first 1", "last-second 1"])?;

    vm.press_power_button()?;
    vm.expect("spark: every service has stopped")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pictures_are_as_the_manual_page_says() {
        let size = (800, 600);
        // The ramp: black at the left, white at the right, 32 steps.
        assert_eq!(pictured(5, size, (0, 300)), [0; 3]);
        assert_eq!(pictured(5, size, (799, 0)), [255; 3]);
        let steps: std::collections::BTreeSet<u8> =
            (0..800).map(|x| pictured(5, size, (x, 9))[0]).collect();
        assert_eq!(steps.len(), 32);
        // The grid: white at every edge, red next to it, lines every 32
        // pixels and black between.
        for edge in [(0, 0), (799, 599), (400, 0), (0, 300), (799, 5), (64, 599)] {
            assert_eq!(pictured(6, size, edge), [255; 3], "{edge:?}");
        }
        for inside in [(1, 1), (798, 598), (400, 1), (1, 300)] {
            assert_eq!(pictured(6, size, inside), [255, 0, 0], "{inside:?}");
        }
        assert_eq!(pictured(6, size, (64, 50)), [128; 3]);
        assert_eq!(pictured(6, size, (50, 96)), [128; 3]);
        assert_eq!(pictured(6, size, (50, 50)), [0; 3]);
        // The bars: eight, each a hundred pixels of this screen.
        assert_eq!(pictured(7, size, (99, 0)), [255; 3]);
        assert_eq!(pictured(7, size, (100, 0)), [255, 255, 0]);
        assert_eq!(pictured(7, size, (799, 599)), [0; 3]);
    }
}
