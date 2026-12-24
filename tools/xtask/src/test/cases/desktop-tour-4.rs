// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A tour of Settings, Run, the clipboard's history and the taskbar's looks
//! that keeps a picture of each, to be laid beside its drawing. It checks
//! next to nothing, and is not a part of the tests: `./ob test boot
//! desktop-tour-4` writes `out/tour/4-NAME.ppm`.

use super::super::*;
use super::desktop_start::{alice_has_a_desktop, prepare_untouched};
use super::session_prompts::terminal;
use super::session_sign_in::powers_off;

const CARD: &str = "gpu0";
const SCREEN: (i32, i32) = (1280, 760);
/// An empty part of the taskbar, its first pinned app, the clock, and a
/// part of the desktop with nothing on it.
const BAR: (i32, i32) = (700, 740);
const PINNED: (i32, i32) = (78, 740);
const ORB: (i32, i32) = (27, 740);
const CLOCK: (i32, i32) = (1232, 740);
const POWER: (i32, i32) = (1150, 740);
const NOTHING: (i32, i32) = (1220, 420);
/// The cross of the card that shows at the first sign-in.
const CLOSES: (i32, i32) = (414, 504);
/// In the page of Settings, for the wheel.
const PAGE: (i32, i32) = (900, 420);

const TOUR_DISKS: &[Disk] =
    &[Disk { label: image::ROOT_LABEL, ..btrfs_disk(Bus::Virtio, 512, ROOT, root_checked) }];

pub const CASE: Case = Case {
    name: "desktop-tour-4",
    about: "a tour that keeps a picture of each page of Settings and each panel of its part",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "lockdep",
    cpus: 2,
    memory: "2G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: &[
        "-vga",
        "none",
        "-device",
        "virtio-gpu-pci,id=gpu0,xres=1280,yres=760",
        "-device",
        "virtio-tablet-pci,display=gpu0",
        "-audiodev",
        "none,id=snd0",
        "-device",
        "virtio-sound-pci,audiodev=snd0",
        "-netdev",
        "user,id=n0",
        "-device",
        "virtio-net-pci,netdev=n0",
    ],
    script: set_up,
    disks: TOUR_DISKS,
    second: Some(SecondBoot { cmdline: "lockdep", before: nothing_between, script: tour }),
};

/// Every page, as `settings PAGE` names it, with the number of its drawing.
const PAGES: [(&str, &str); 17] = [
    ("16", "display"),
    ("05", "notifications"),
    ("06", "clipboard"),
    ("24", "power"),
    ("09", "wallpaper"),
    ("07", "colors"),
    ("15", "desktop"),
    ("07", "taskbar"),
    ("11", "super-menu"),
    ("04", "layouts"),
    ("17", "mouse"),
    ("18", "keyboard"),
    ("26", "shortcuts"),
    ("20", "startup-apps"),
    ("20", "added-by-you"),
    ("25", "date-and-time"),
    ("19", "accessibility"),
];

/// Three copies, in base64: an address, two lines of words and a command.
const COPIES: [&str; 3] = [
    "MTkyLjE2OC4xLjQw",
    "VGhlIGdhdGUgY29kZSBjaGFuZ2VzIG9uIHRoZSBmaXJzdCBvZiBldmVyeSBtb250aC4gQXNrIGF0IHRoZSBkZXNrLg==",
    "c2VydmljZSByZXN0YXJ0IHNzaGQ=",
];

/// Alice's files, made at the console: her settings, a script to run, one
/// that copies, and the looks that Run copies over the settings later.
const FILES: &str = r#"set -e
cd
mkdir -p .config
us='"locale":{"languages":["en-US"]},"region":{"formats":"en-US","hours":"12"}'
echo "{$us}" > .config/windowd.json
echo "{$us,\"look\":{\"theme\":\"light\"}}" > light
echo "{$us,\"look\":{\"theme\":\"high-contrast\"}}" > contrast
echo "{$us}" > dark
echo "{$us,\"screens\":{\"virtio0/0\":{\"mode\":\"1024x768\"}}}" > smaller
echo '{"clipboard":{"history":true}}' > .config/desktop.json
for size in 28 56 72; do echo "{\"taskbar\":{\"size\":$size}}" > size$size; done
for clear in 0 60 100; do echo "{\"taskbar\":{\"transparency\":$clear}}" > clear$clear; done
echo '{"taskbar":{"edge":"left"}}' > left
echo '{"clipboard":{"history":true}}' > plain
printf '#!/bin/sh\nexit 0\n' > backup-photos.sh
chmod 755 backup-photos.sh
printf 'printf "\\033]52;c;%%s\\033\\\\" "$1"\n' > copy.sh
"#;

fn set_up(vm: &mut Vm, case: &Case) -> Result<(), String> {
    prepare_untouched(vm, case)?;
    for line in FILES.lines().skip(1) {
        answer_prompt(vm, "$", &format!("clear; {line}"))?;
    }
    answer_prompt(vm, "$", "clear; ls | wc -l; echo \"made $?\"")?;
    vm.expect_screen(&["made 0"])?;
    powers_off(vm)
}

fn wait(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

fn point(vm: &mut Vm, (x, y): (i32, i32)) -> Result<(), String> {
    let axis = |name: &str, at: i32, size: i32| {
        let value = (f64::from(at) + 0.5) / f64::from(size - 1) * 32767.0;
        let value = value.clamp(0.0, 32767.0) as i32;
        format!(r#"{{"type":"abs","data":{{"axis":"{name}","value":{value}}}}}"#)
    };
    vm.input_events(CARD, &[axis("x", x, SCREEN.0), axis("y", y, SCREEN.1)])
}

fn button(vm: &mut Vm, button: &str) -> Result<(), String> {
    for down in [true, false] {
        let event = format!(r#"{{"type":"btn","data":{{"button":"{button}","down":{down}}}}}"#);
        vm.input_events(CARD, &[event])?;
        wait(60);
    }
    Ok(())
}

fn press(vm: &mut Vm, which: &str, at: (i32, i32)) -> Result<(), String> {
    point(vm, at)?;
    wait(200);
    button(vm, which)?;
    wait(800);
    Ok(())
}

fn shot(vm: &mut Vm, name: &str) -> Result<(), String> {
    wait(1500);
    let folder = std::env::current_dir().map_err(|err| err.to_string())?.join("out/tour");
    std::fs::create_dir_all(&folder).map_err(|err| err.to_string())?;
    vm.keep_screen(&folder.join(format!("4-{name}.ppm")))
}

fn escape(vm: &mut Vm) -> Result<(), String> {
    vm.press(&["esc"])?;
    wait(600);
    Ok(())
}

/// Runs `line` in the box that Super+R opens.
fn runs(vm: &mut Vm, line: &str) -> Result<(), String> {
    vm.press(&["meta_l-r"])?;
    wait(1200);
    vm.type_text(&format!("{line}\n"))?;
    wait(2500);
    Ok(())
}

/// Has the file `from` be `to`: `cp` runs in a terminal, which a key closes.
fn copies(vm: &mut Vm, from: &str, to: &str) -> Result<(), String> {
    runs(vm, &format!("cp {from} .config/{to}.json"))?;
    vm.press(&["ret"])?;
    wait(1200);
    Ok(())
}

/// Types `line` into the terminal in front.
fn types(vm: &mut Vm, line: &str) -> Result<(), String> {
    vm.type_text(&format!("{line}\n"))?;
    wait(1200);
    Ok(())
}

fn tour(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    let (alice, _) = alice_has_a_desktop(vm)?;
    terminal(vm, alice)?;
    press(vm, "right", ORB)?;
    shot(vm, "32-menu-over-the-card")?;
    escape(vm)?;
    press(vm, "left", CLOSES)?;

    // The copies, and the panel with them, then its menu.
    for copy in COPIES {
        types(vm, &format!("clear; sh copy.sh {copy}"))?;
    }
    vm.press(&["meta_l-v"])?;
    shot(vm, "06-clipboard")?;
    vm.press(&["shift-f10"])?;
    shot(vm, "06-clipboard-menu")?;
    escape(vm)?;
    escape(vm)?;

    // Run: empty, with a command that is there, and once it is added.
    runs(vm, "./backup-photos.sh")?;
    vm.press(&["meta_l-r"])?;
    shot(vm, "06-run")?;
    vm.type_text("./backup-photos.sh")?;
    shot(vm, "06-run-typed")?;
    vm.type_text("x")?;
    shot(vm, "06-run-wrong")?;
    escape(vm)?;
    escape(vm)?;

    // Every page, from its top and to its end, and some in the other looks.
    types(vm, "exit")?;
    vm.press(&["meta_l-i"])?;
    wait(3000);
    for (drawing, page) in PAGES {
        runs(vm, &format!("settings {page}"))?;
        point(vm, NOTHING)?;
        shot(vm, &format!("{drawing}-{page}"))?;
        point(vm, PAGE)?;
        for _ in 0..15 {
            button(vm, "wheel-down")?;
        }
        point(vm, NOTHING)?;
        shot(vm, &format!("{drawing}-{page}-end"))?;
    }
    for look in ["light", "contrast"] {
        copies(vm, look, "windowd")?;
        for page in ["display", "taskbar", "accessibility"] {
            runs(vm, &format!("settings {page}"))?;
            shot(vm, &format!("08-{page}-{look}"))?;
        }
        vm.press(&["meta_l-v"])?;
        shot(vm, &format!("08-clipboard-{look}"))?;
        escape(vm)?;
        vm.press(&["meta_l-r"])?;
        shot(vm, &format!("08-run-{look}"))?;
        escape(vm)?;
    }
    copies(vm, "dark", "windowd")?;
    vm.press(&["alt-f4"])?;
    wait(1500);

    // The taskbar's sizes, its transparency and another edge.
    for look in ["size28", "size56", "size72", "clear0", "clear60", "clear100", "left"] {
        copies(vm, look, "desktop")?;
        point(vm, NOTHING)?;
        shot(vm, &format!("12-{look}"))?;
    }
    copies(vm, "plain", "desktop")?;

    // The menus with "Edit this menu", and the pane it opens.
    for (name, at) in
        [("bar", BAR), ("orb", ORB), ("app", PINNED), ("clock", CLOCK), ("power", POWER)]
    {
        press(vm, "right", at)?;
        shot(vm, &format!("32-menu-{name}"))?;
        escape(vm)?;
    }
    press(vm, "right", BAR)?;
    vm.press(&["end", "ret"])?;
    shot(vm, "32-edit")?;
    escape(vm)?;
    vm.press(&["meta_l"])?;
    shot(vm, "10-super-menu")?;
    escape(vm)?;

    // The card that asks whether to keep a mode.
    runs(vm, "cp smaller .config/windowd.json")?;
    shot(vm, "16-trial")?;
    wait(16000);
    shot(vm, "16-trial-back")?;

    vm.press_power_button()?;
    vm.expect("spark: every service has stopped")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}
