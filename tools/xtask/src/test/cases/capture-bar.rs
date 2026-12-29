// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The bar of a picture of the screen (ADR 1317), as a person has it who
//! hears the desktop. The first boot sets the machine up as desktop-start's
//! does. The second has the kernel flag *speech* and *reader-log*, with which
//! readerd logs each thing it says: that is how the case knows what the bar
//! shows and what was taken.
//!
//! - Print opens the bar, whose first choice has the keyboard. A drag takes a
//!   part, the reader says how large it is, and the small picture at the
//!   corner says that it is copied. Super+A puts the keyboard on it and back.
//!   Once that is gone its file is in alice's folder, with the size of the
//!   frame.
//! - Print again, and with the keys alone a window, after a wait of 3
//!   seconds: the bar's Window, an arrow to her terminal, the wait from the
//!   menu, and Take it.
//! - She locks the session while the small picture of that stands, and finds
//!   the file once she has unlocked it.
//!
//! The pixels of a picture are desktop-picture's to compare.

use super::super::*;
use super::desktop_reader::{SAYS, said};
use super::desktop_start::{alice_has_a_desktop, boot_untouched};
use super::desktop_windows::drag_within;
use super::session_prompts::{rest_of_line, terminal};
use super::session_sign_in::{ALICE_PASSWORD, DISKS, powers_off};

/// The machine's graphics card with its tablet, and the sound card readerd
/// plays on.
const MACHINE: &[&str] = &[
    "-vga",
    "none",
    "-device",
    "virtio-gpu-pci,id=gpu0,xres=1024,yres=768",
    "-device",
    "virtio-tablet-pci,display=gpu0",
    "-audiodev",
    "none,id=snd0",
    "-device",
    "virtio-sound-pci,audiodev=snd0",
];

/// The test.
pub const CASE: Case = Case {
    name: "capture-bar",
    about: "the bar of a picture of the screen (ADR 1317), by what the screen reader says: Print opens it with Area at the keyboard, a drag takes a part, whose size is said, the small picture says that it is copied, and the file in pictures/screenshots has the size of the frame; with the keys alone the terminal's window is taken after a wait of 3 seconds; a session that is locked while the small picture stands has the file all the same",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "lockdep",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: MACHINE,
    script: boot_untouched,
    disks: DISKS,
    second: Some(SecondBoot {
        cmdline: "lockdep speech reader-log",
        before: nothing_between,
        script: captures,
    }),
};

/// How long the marking may take to be on the screen, and what the reader
/// says of a key to be in the log, on a machine without KVM.
const SHOWS: Duration = Duration::from_secs(4);

/// How long the reader may take to say something of a key.
const SAYS_WITHIN: Duration = Duration::from_secs(60);

/// The wait that is chosen on the bar.
const WAIT: Duration = Duration::from_secs(3);

/// What the reader says as the small picture comes to the corner.
const SMALL_COMES: &str = "goes to the small picture";

/// The folder of alice's pictures.
const FOLDER: &str = "/users/alice/pictures/screenshots";

/// The corner of the part that is dragged over, and its size.
const PART: ((i32, i32), (i32, i32)) = ((600, 200), (200, 120));

/// The most presses of Tab from one of the bar's controls to another.
const TABS_MOST: usize = 9;

/// Keeps a picture of the screen, for the drawings' sake.
fn shot(vm: &mut Vm, name: &str) -> Result<(), String> {
    let folder = std::env::current_dir().map_err(|err| err.to_string())?.join("out/tour-27");
    std::fs::create_dir_all(&folder).map_err(|err| err.to_string())?;
    vm.keep_screen(&folder.join(format!("{name}.ppm")))
}

fn captures(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    let (alice, _) = alice_has_a_desktop(vm)?;
    terminal(vm, alice)?;
    takes_a_part(vm)?;
    takes_a_window(vm)?;
    // It stands for twenty seconds from here, as the reader is on. A lock that
    // comes later still finds the file, which was written as it went.
    said(vm, SMALL_COMES)?;
    vm.press(&["meta_l-l"])?;
    vm.expect(&format!("sessiond: session {alice} is locked"))?;
    vm.expect(&format!("sessiond: the screens show the lock of session {alice}"))?;
    vm.type_text(&format!("{ALICE_PASSWORD}\n"))?;
    vm.expect(&format!("sessiond: session {alice} is unlocked"))?;
    std::thread::sleep(SHOWS);
    has_pictures(vm, 2)?;
    powers_off(vm)
}

/// Print, the bar, and a drag over [`PART`], whose file has its size.
fn takes_a_part(vm: &mut Vm) -> Result<(), String> {
    opens_the_bar(vm)?;
    shot(vm, "capture-bar-area")?;
    let ((left, top), (width, height)) = PART;
    let at = |x: i32, y: i32| (f64::from(x), f64::from(y));
    drag_within(vm, at(left, top), at(left + width, top + height))?;
    said(vm, &format!("Picture of a part taken, {width} by {height} pixels"))?;
    said(vm, SMALL_COMES)?;
    said(vm, "On the clipboard")?;
    shot(vm, "capture-bar-small")?;
    vm.press(&["meta_l-a"])?;
    said(vm, &format!("Picture of the screen, {width} by {height} pixels"))?;
    vm.press(&["meta_l-a"])?;
    said(vm, "Terminal")?;
    has_pictures(vm, 1)?;
    vm.type_text(&format!(
        "logger \"picture-is $(xxd -p -s 16 -l 8 \"$(ls -d {FOLDER}/*.png | tail -n 1)\")\"\n"
    ))?;
    vm.expect("alice: picture-is ")?;
    let (is, wanted) = (rest_of_line(vm)?, format!("{width:08x}{height:08x}"));
    if is != wanted {
        return Err(format!("the picture's size is `{is}`, not the frame's, `{wanted}`"));
    }
    Ok(())
}

/// Takes the window of the terminal with the keys alone, after [`WAIT`].
fn takes_a_window(vm: &mut Vm) -> Result<(), String> {
    opens_the_bar(vm)?;
    goes_to(vm, "Window")?;
    vm.press(&["spc"])?;
    said(vm, "window")?;
    vm.press(&["right"])?;
    let window = said(vm, "The window ")?;
    if !window.contains("Terminal") {
        return Err(format!("the one window is not the terminal's: `{window}`"));
    }
    shot(vm, "capture-bar-window")?;
    goes_to(vm, "At once")?;
    vm.press(&["spc"])?;
    said(vm, "At once")?;
    vm.press(&["down"])?;
    said(vm, "After 3 seconds")?;
    shot(vm, "capture-bar-wait")?;
    vm.press(&["ret"])?;
    std::thread::sleep(SHOWS);
    goes_to(vm, "Take it")?;
    let pressed = Instant::now();
    vm.press(&["spc"])?;
    said(vm, "Picture of the window ")?;
    let after = pressed.elapsed();
    if after < WAIT {
        return Err(format!("the window was taken after {after:?}, before the wait was over"));
    }
    Ok(())
}

/// Print, after which the reader says what is to be done and which of the
/// bar's choices has the keyboard.
fn opens_the_bar(vm: &mut Vm) -> Result<(), String> {
    vm.press(&["print"])?;
    said(vm, "Take a picture")?;
    said(vm, "Area")?;
    std::thread::sleep(SHOWS);
    Ok(())
}

/// Presses Tab until the reader says the control of the bar that is called
/// `name`.
fn goes_to(vm: &mut Vm, name: &str) -> Result<(), String> {
    let mut heard = Vec::new();
    for _ in 0..TABS_MOST {
        let from = vm.log().len();
        vm.press(&["tab"])?;
        let until = Instant::now() + SAYS_WITHIN;
        while !vm.log().get(from..).unwrap_or_default().contains(SAYS) {
            if Instant::now() > until {
                return Err(format!("nothing is said of Tab on the bar after {heard:?}"));
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        // It may say the group first, and then the control in it.
        std::thread::sleep(SHOWS);
        let log = vm.log();
        let since = log.get(from..).unwrap_or_default().lines();
        let says = since.filter_map(|line| line.split_once(SAYS)).map(|(_, says)| says.to_owned());
        let says: Vec<String> = says.collect();
        if says.iter().any(|says| says.contains(name)) {
            vm.skip_output();
            return Ok(());
        }
        heard.extend(says);
    }
    Err(format!("Tab did not come to `{name}` on the bar, but to {heard:?}"))
}

/// Waits until alice's folder has `count` pictures, and checks that it has no
/// more. The last is written as the small one goes from the corner.
fn has_pictures(vm: &mut Vm, count: usize) -> Result<(), String> {
    vm.type_text(&format!(
        "sh -c 'until [ $(ls {FOLDER} | wc -l) -ge {count} ]; do sleep 1; done'; \
         logger pictures-now $(ls {FOLDER} | wc -l)\n"
    ))?;
    vm.expect("alice: pictures-now ")?;
    let is = rest_of_line(vm)?;
    if is != count.to_string() {
        return Err(format!("alice has {is} pictures, not {count}"));
    }
    Ok(())
}
