// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Several windows at a glance, by the keys and the pointer, in a screen
//! session (ADRs 1215 to 1217). The first boot sets the machine up as
//! desktop-start's does. In the second, alice signs in and starts three
//! terminals. Each shell is given a name, so that a line typed after a
//! step says which window has the keyboard.
//!
//! Alt+Tab let go at once goes to the window used before; with Alt held,
//! Tab twice goes to the third. Super+W and a window's title and Enter go
//! to that window. Super+D clears the desk and brings it back. Super+Ctrl+D
//! makes a desktop, and Super+Tab, an arrow and Enter go back to the first.
//! Super+Z with two digits and Enter put two windows side by side. A window
//! kept on top by its menu stays in front of the one that has the keyboard.
//! A terminal started from a shell and stopped there does not answer:
//! Alt+F4 brings the box that says so, and "End it" ends its process, while
//! the shell that started it goes on.
//!
//! The screen says only what no shell can: whether the windows are off it.
//! That Alt+Tab let go at once shows no panel is the window server's own
//! tests' to say.

use crate::screen::Image;

use super::super::*;
use super::games_play::shown;
use super::desktop_start::{alice_has_a_desktop, prepare_untouched, start};
use super::desktop_terminal::window_shows;
use super::desktop_windows::click;
use super::session_prompts::rest_of_line;
use super::session_sign_in::powers_off;

/// The display that the card, the tablet and the second keyboard are bound
/// to.
const CARD: &str = "gpu0";

/// The card and the tablet of the desktop's other tests, and a keyboard
/// whose keys can be held down, which those of QMP's `send-key` cannot.
const MACHINE: &[&str] = &[
    "-vga",
    "none",
    "-device",
    "virtio-gpu-pci,id=gpu0,xres=1024,yres=768",
    "-device",
    "virtio-tablet-pci,display=gpu0",
    "-device",
    "virtio-keyboard-pci,display=gpu0",
];

const DISKS: &[Disk] =
    &[Disk { label: image::ROOT_LABEL, ..btrfs_disk(Bus::Virtio, 512, ROOT, root_checked) }];

/// The test.
pub const CASE: Case = Case {
    name: "desktop-glance",
    about: "several windows at a glance (ADRs 1215 to 1217): in alice's session, three terminals; Alt+Tab let go at once and held for two Tabs; Super+W finds a window by its title; Super+D clears the desk and brings it back; a second desktop, and back by Super+Tab; Super+Z puts two windows side by side; a window kept on top by its menu stays in front; a terminal stopped with SIGSTOP and closed brings the box that says it does not answer, and End it ends it while the shell that started it goes on",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "lockdep",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: MACHINE,
    script: set_up,
    disks: DISKS,
    second: Some(SecondBoot { cmdline: "lockdep", before: nothing_between, script: at_a_glance }),
};

/// How long a panel, a menu or a motion of windows may take on a machine
/// without KVM.
const SETTLES: Duration = Duration::from_secs(3);

/// How long after one Tab the next is pressed: longer than the 150 ms after
/// which a held Alt+Tab shows its panel.
const BETWEEN_TABS: Duration = Duration::from_millis(500);

/// How long the shell waits before it stops the terminal it started, which
/// by then has its window.
const BEFORE_THE_STOP: u32 = 20;

/// How long after a window is activated it counts as not answering: the
/// window server's 5 seconds, and room for a slow machine.
const UNANSWERED: Duration = Duration::from_secs(8);

/// How many rows up from no choice "Keep on top" is in the window's menu:
/// Close, Take a picture of it, Full title bar for this app, Hide contents
/// in previews, Keep out of recordings and sharing, Show on all desktops,
/// Keep on top. It is counted from the end, as the lines above it vary with
/// the screens and the desktops.
const UP_TO_KEEP_ON_TOP: usize = 7;

/// Places of the 1024 by 768 screen: one in the left half that no window
/// of the usual size reaches, one in the right half, and one in the left
/// half that a window in the middle covers.
const LEFT: (i32, i32) = (40, 500);
const RIGHT: (i32, i32) = (980, 500);
const UNDER_THE_MIDDLE: (i32, i32) = (350, 384);

fn set_up(vm: &mut Vm, case: &Case) -> Result<(), String> {
    prepare_untouched(vm, case)?;
    powers_off(vm)
}

fn at_a_glance(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    let (alice, _) = alice_has_a_desktop(vm)?;
    three_terminals(vm, alice)?;
    switches(vm)?;
    finds_by_title(vm)?;
    clears_the_desk(vm)?;
    two_desktops(vm)?;
    side_by_side(vm)?;
    keeps_on_top(vm)?;
    ends_what_does_not_answer(vm)
}

/// Starts three terminals, whose shells are named `one`, `two` and `three`;
/// the second's window is titled `pelican` too.
fn three_terminals(vm: &mut Vm, alice: u64) -> Result<(), String> {
    let mut shells = Vec::new();
    start(vm, alice, "term")?;
    window_shows(vm)?;
    name_the_new_shell(vm, &mut shells, "one")?;
    for name in ["two", "three"] {
        // Terminal is the taskbar's second button, after Atlas, and with
        // Shift its key starts one more.
        vm.press(&["meta_l-shift-2"])?;
        vm.expect(&format!("sessiond: session {alice} has a new app: process "))?;
        name_the_new_shell(vm, &mut shells, name)?;
        if name == "two" {
            vm.type_text("printf '\\033]2;pelican\\007'\n")?;
        }
    }
    Ok(())
}

/// Waits until the keyboard is in a shell that is none of `shells`, and
/// names it `name`.
fn name_the_new_shell(vm: &mut Vm, shells: &mut Vec<String>, name: &str) -> Result<(), String> {
    for _ in 0..20 {
        std::thread::sleep(SETTLES);
        vm.type_text("logger pid-$$\n")?;
        vm.expect("alice: pid-")?;
        let pid = rest_of_line(vm)?;
        if !shells.contains(&pid) {
            shells.push(pid);
            return vm.type_text(&format!("W={name}\n"));
        }
    }
    Err(format!("the terminal `{name}` never has the keyboard"))
}

/// Fails unless the shell named `name` has the keyboard after `step`.
fn has_the_keyboard(vm: &mut Vm, name: &str, step: &str) -> Result<(), String> {
    std::thread::sleep(SETTLES);
    vm.type_text("logger has-$W\n")?;
    vm.expect("alice: has-").map_err(|why| format!("after {step}, no shell types: {why}"))?;
    let has = rest_of_line(vm)?;
    if has == name {
        Ok(())
    } else {
        Err(format!("after {step}, the keyboard is in `{has}`, not `{name}`"))
    }
}

/// Alt held and Tab pressed twice.
fn alt_tab_twice(vm: &mut Vm) -> Result<(), String> {
    vm.keys_on(CARD, &["alt"], true)?;
    for _ in 0..2 {
        vm.keys_on(CARD, &["tab"], true)?;
        vm.keys_on(CARD, &["tab"], false)?;
        std::thread::sleep(BETWEEN_TABS);
    }
    std::thread::sleep(SETTLES);
    vm.keys_on(CARD, &["alt"], false)
}

fn switches(vm: &mut Vm) -> Result<(), String> {
    vm.press(&["alt-tab"])?;
    has_the_keyboard(vm, "two", "Alt+Tab")?;
    alt_tab_twice(vm)?;
    has_the_keyboard(vm, "one", "Alt held and Tab twice")
}

fn finds_by_title(vm: &mut Vm) -> Result<(), String> {
    vm.press(&["meta_l-w"])?;
    std::thread::sleep(SETTLES);
    vm.type_text("pelican")?;
    std::thread::sleep(SETTLES);
    vm.press(&["ret"])?;
    has_the_keyboard(vm, "two", "Super+W, a title and Enter")
}

/// The share of the pixels in the middle of the screen that differ between
/// `before` and `after`, in percent.
pub(super) fn changed(before: &Image, after: &Image) -> usize {
    let across = before.width / 4..before.width * 3 / 4;
    let down = before.height / 4..before.height * 3 / 4;
    let all = across.len() * down.len();
    let differ = down
        .flat_map(|y| across.clone().map(move |x| (x, y)))
        .filter(|&(x, y)| before.pixel(x, y) != after.pixel(x, y))
        .count();
    differ * 100 / all.max(1)
}

fn clears_the_desk(vm: &mut Vm) -> Result<(), String> {
    let windows = vm.screenshot()?;
    vm.press(&["meta_l-d"])?;
    shown(vm, "a desk cleared of windows", |now| changed(&windows, now) > 50)?;
    vm.press(&["meta_l-d"])?;
    shown(vm, "the windows back on the desk", |now| changed(&windows, now) < 5)?;
    has_the_keyboard(vm, "two", "Super+D twice")
}

fn two_desktops(vm: &mut Vm) -> Result<(), String> {
    let windows = vm.screenshot()?;
    vm.press(&["meta_l-ctrl-d"])?;
    shown(vm, "a new desktop with no window", |now| changed(&windows, now) > 50)?;
    vm.press(&["meta_l-tab"])?;
    std::thread::sleep(SETTLES);
    // The new desktop is chosen, as it has no window: the first is left of
    // it.
    vm.press(&["left", "ret"])?;
    has_the_keyboard(vm, "two", "Super+Tab, Left and Enter")
}

fn side_by_side(vm: &mut Vm) -> Result<(), String> {
    vm.press(&["meta_l-z"])?;
    std::thread::sleep(SETTLES);
    // The first layout is the halves, and its first zone the left one.
    vm.press(&["1", "1"])?;
    std::thread::sleep(SETTLES);
    // Enter takes the first window offered for the right half, the one
    // used before.
    vm.press(&["ret"])?;
    has_the_keyboard(vm, "one", "Super+Z and Enter")?;
    click(vm, LEFT)?;
    has_the_keyboard(vm, "two", "a press in the left half")?;
    click(vm, RIGHT)?;
    has_the_keyboard(vm, "one", "a press in the right half")
}

fn keeps_on_top(vm: &mut Vm) -> Result<(), String> {
    alt_tab_twice(vm)?;
    has_the_keyboard(vm, "three", "Alt held and Tab twice")?;
    vm.press(&["alt-spc"])?;
    std::thread::sleep(SETTLES);
    vm.press(&["up"; UP_TO_KEEP_ON_TOP])?;
    vm.press(&["ret"])?;
    std::thread::sleep(SETTLES);
    click(vm, LEFT)?;
    has_the_keyboard(vm, "two", "a press beside the window kept on top")?;
    click(vm, UNDER_THE_MIDDLE)?;
    has_the_keyboard(vm, "three", "a press where the window kept on top covers another")
}

fn ends_what_does_not_answer(vm: &mut Vm) -> Result<(), String> {
    click(vm, RIGHT)?;
    has_the_keyboard(vm, "one", "a press in the right half")?;
    vm.type_text(&format!(
        "terminal & P=$!; sleep {BEFORE_THE_STOP}; kill -STOP $P; logger stopped-$?\n"
    ))?;
    vm.expect("alice: stopped-0")?;
    // To the window used before and back: the window server asks a program
    // whether it runs as its window is activated.
    for _ in 0..2 {
        vm.press(&["alt-tab"])?;
        std::thread::sleep(SETTLES);
    }
    std::thread::sleep(UNANSWERED);
    vm.press(&["alt-f4"])?;
    std::thread::sleep(SETTLES);
    // Up is End it, the last of the box's two.
    vm.press(&["up", "ret"])?;
    std::thread::sleep(SETTLES);
    // The keyboard is back in the shell that started it, where `wait` ends
    // once the process has, and its folder under /processes goes with it.
    vm.type_text("wait $P; test -e /processes/$P/status; logger gone-$?\n")?;
    vm.expect("alice: gone-1").map_err(|why| format!("End it did not end the process: {why}"))
}

#[cfg(test)]
mod tests {
    use super::super::desktop_windows::CARD_AND_TABLET;
    use super::*;

    /// A screen of 8 by 8 pixels whose first `lit` rows are white and the
    /// rest black.
    fn screen(lit: usize) -> Image {
        let mut ppm = b"P6 8 8 255\n".to_vec();
        ppm.extend((0..64).flat_map(|at| [if at / 8 < lit { 255u8 } else { 0 }; 3]));
        Image::parse_ppm(&ppm).unwrap()
    }

    #[test]
    fn only_the_middle_of_the_screen_says_whether_the_desk_changed() {
        assert_eq!(changed(&screen(0), &screen(0)), 0);
        // The two rows above the middle change nothing.
        assert_eq!(changed(&screen(0), &screen(2)), 0);
        assert_eq!(changed(&screen(0), &screen(4)), 50);
        assert_eq!(changed(&screen(0), &screen(8)), 100);
    }

    #[test]
    fn the_machine_is_the_desktop_tests_with_a_keyboard_on_the_card() {
        assert!(MACHINE.starts_with(CARD_AND_TABLET));
        assert!(MACHINE.ends_with(&["-device", "virtio-keyboard-pci,display=gpu0"]));
    }
}
