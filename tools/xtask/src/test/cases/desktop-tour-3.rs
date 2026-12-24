// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A tour of notifications, quick settings and pictures of the screen that
//! keeps a picture of each surface, to be laid beside its drawing. It checks
//! next to nothing, and is not a part of the tests. The pictures are written
//! to `out/tour/NAME.ppm` by `./ob test boot desktop-tour-3`.

use super::super::*;
use super::desktop_start::{alice_has_a_desktop, prepare_untouched};
use super::help_session::as_root;
use super::session_prompts::terminal;
use super::session_sign_in::powers_off;

const CARD: &str = "gpu0";
const SCREEN: (i32, i32) = (1280, 760);
/// The taskbar's middle, and its signs from the right: the clock is about
/// 80 wide, and each sign before it 26.
const BAR: i32 = 740;
const CLOCK: (i32, i32) = (1232, BAR);
const BELL: (i32, i32) = (1180, BAR);
const VOLUMES: (i32, i32) = (1098, BAR);
/// The center is 344 by 716 from (934, 2): the tiles of the quick settings,
/// their arrows, the sound's output, the gear, a notification and the month.
const QUIET_ARROW: (i32, i32) = (1010, 71);
const NIGHT_TILE: (i32, i32) = (1104, 50);
const NIGHT_ARROW: (i32, i32) = (1122, 71);
const AIDS_TILE: (i32, i32) = (998, 118);
const POWER_ARROW: (i32, i32) = (1131, 145);
const NETWORK_TILE: (i32, i32) = (1210, 118);
const OUTPUT: (i32, i32) = (1205, 180);
const GEAR: (i32, i32) = (1250, 208);
const NOTE: (i32, i32) = (1070, 310);
const MONTH: (i32, i32) = (1105, 650);

/// Dukovo's root, and the stick, as desktop-usb has them.
const TOUR_DISKS: &[Disk] = &[
    Disk { label: image::ROOT_LABEL, ..btrfs_disk(Bus::Virtio, 512, ROOT, root_checked) },
    fat_disk(32 * 1024, 16, "HOLIDAY", Table::None, Bus::Usb("2")),
];

pub const CASE: Case = Case {
    name: "desktop-tour-3",
    about: "a tour that keeps a picture of each surface of notifications and quick settings",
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

/// Alice's windowd.json: US English and a 12-hour clock, and `look`.
fn settings(look: &str) -> String {
    format!(
        "{{\"locale\":{{\"languages\":[\"en-US\"]}},\
         \"region\":{{\"formats\":\"en-US\",\"hours\":\"12\"}},\"look\":{{{look}}}}}"
    )
}

/// The two apps whose first notifications ask whether to keep theirs. Their
/// scripts hold no single quote, as `printf` takes them in a pair of them.
const APPS: [(&str, &str); 2] = [
    (
        "family",
        "#!/bin/sh\\nnotify-send -t 0 -A allow=Allow -A no=\"Not now\" \
         \"Sam asks for 30 more minutes\" \"Today, on this computer.\"\\n",
    ),
    (
        "messages",
        "#!/bin/sh\\nnotify-send -t 0 --reply=\"Write a reply\" \"Ana Silva\" \
         \"Are we still on for Thursday at 6?\"\\n",
    ),
];

fn set_up(vm: &mut Vm, case: &Case) -> Result<(), String> {
    prepare_untouched(vm, case)?;
    answer_prompt(
        vm,
        "$",
        &format!("clear; echo '{}' > ~/.config/windowd.json; echo \"set $?\"", settings("")),
    )?;
    vm.expect_screen(&["set 0"])?;
    for (name, script) in APPS {
        answer_prompt(
            vm,
            "$",
            &format!(
                "clear; cd; bundle new org.example.{name} {name} > /dev/null; printf '{script}' \
                 > {name}/bin/{name}; chmod 755 {name}/bin/{name}; bundle pack {name} -o \
                 {name}.dkv > /dev/null; bundle install --yes {name}.dkv | tail -1"
            ),
        )?;
        vm.expect_screen(&[&format!("installed org.example.{name} 0.1.0, for you")])?;
    }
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

fn press(vm: &mut Vm, button: &str, at: (i32, i32)) -> Result<(), String> {
    point(vm, at)?;
    wait(200);
    for down in [true, false] {
        let event =
            format!(r#"{{"type":"btn","data":{{"button":"{button}","down":{down}}}}}"#);
        vm.input_events(CARD, &[event])?;
        wait(80);
    }
    wait(800);
    Ok(())
}

fn keep(vm: &mut Vm, name: &str) -> Result<(), String> {
    let folder = std::env::current_dir().map_err(|err| err.to_string())?.join("out/tour");
    std::fs::create_dir_all(&folder).map_err(|err| err.to_string())?;
    vm.keep_screen(&folder.join(format!("3-{name}.ppm")))
}

fn shot(vm: &mut Vm, name: &str) -> Result<(), String> {
    wait(1500);
    keep(vm, name)
}

fn escape(vm: &mut Vm) -> Result<(), String> {
    vm.press(&["esc"])?;
    wait(600);
    Ok(())
}

/// Opens the center, or closes it.
fn center(vm: &mut Vm) -> Result<(), String> {
    vm.press(&["meta_l-n"])?;
    wait(2000);
    Ok(())
}

/// Types `line` into the terminal in front.
fn run(vm: &mut Vm, line: &str) -> Result<(), String> {
    vm.type_text(&format!("{line}\n"))?;
    wait(1500);
    Ok(())
}

fn tour(vm: &mut Vm, case: &Case) -> Result<(), String> {
    let (alice, _) = alice_has_a_desktop(vm)?;
    vm.expect_anywhere("audiod: playing through virtio0")?;
    terminal(vm, alice)?;

    // The banners: a plain one, one with buttons and one with a reply, the
    // apps' with the question whether to keep theirs.
    run(vm, "clear; notify-send -t 0 'Build done'")?;
    run(vm, "family & messages &")?;
    wait(5000);
    shot(vm, "01-banners")?;
    center(vm)?;
    center(vm)?;

    // Out and in again, so that it comes after volumed's start.
    vm.monitor("device_del stick1")?;
    vm.expect(" is gone; unmounted /volumes/")?;
    let file = vm.dir().join(format!("{}-disk1.img", case.name));
    vm.add_disk_file("again", &file)?;
    vm.monitor("device_add usb-storage,drive=again,bus=xhci.0,port=2,id=again")?;
    vm.expect(" at /volumes/HOLIDAY")?;
    shot(vm, "02-usb-banner")?;
    shot(vm, "03-taskbar")?;
    press(vm, "left", VOLUMES)?;
    shot(vm, "04-volumes")?;
    escape(vm)?;

    // Two more from the terminal, and the system's about an update, whose
    // buttons do nothing.
    run(vm, "clear; notify-send -t 0 -k copy --progress 40 'Copying' '3 files left'")?;
    run(
        vm,
        &format!(
            "{} &",
            as_root(
                "notify-send -a Updates -k updates -A now=\"Restart now\" -A tonight=Tonight \
                 \"Dukovo 1.6.1 is ready\" \"It installs when you restart.\""
            )
        ),
    )?;
    wait(12000);

    center(vm)?;
    point(vm, (640, 300))?;
    shot(vm, "05-center-dark")?;
    for (name, at) in [
        ("06-list-quiet", QUIET_ARROW),
        ("07-list-night", NIGHT_ARROW),
        ("08-list-accessibility", AIDS_TILE),
        ("09-list-power", POWER_ARROW),
        ("10-list-network", NETWORK_TILE),
        ("11-list-output", OUTPUT),
        ("12-list-tiles", GEAR),
    ] {
        press(vm, "left", at)?;
        shot(vm, name)?;
        escape(vm)?;
    }
    for (name, at) in [
        ("13-menu-notification", NOTE),
        ("14-menu-tile", NIGHT_TILE),
        ("15-menu-month", MONTH),
    ] {
        press(vm, "right", at)?;
        shot(vm, name)?;
        escape(vm)?;
    }
    center(vm)?;
    press(vm, "right", BELL)?;
    shot(vm, "16-menu-bell")?;
    escape(vm)?;
    point(vm, CLOCK)?;
    shot(vm, "17-tip-clock")?;
    point(vm, (640, 300))?;
    wait(1500);
    vm.press(&["alt-spc"])?;
    shot(vm, "23-window-menu")?;
    escape(vm)?;

    vm.press(&["print"])?;
    shot(vm, "18-marking")?;
    point(vm, (641, 300))?;
    vm.press(&["tab"])?;
    shot(vm, "19-marking-window")?;
    escape(vm)?;
    vm.press(&["volumeup"])?;
    wait(500);
    keep(vm, "20-volume-level")?;
    wait(4000);

    // The terminal has the keyboard, and its shell writes the looks.
    for (tag, theme) in [("light", "light"), ("contrast", "high-contrast")] {
        let text = settings(&format!("\"theme\":\"{theme}\""));
        run(vm, &format!("clear; echo '{text}' > ~/.config/windowd.json"))?;
        wait(3000);
        center(vm)?;
        point(vm, (640, 300))?;
        shot(vm, &format!("21-center-{tag}"))?;
        center(vm)?;
        vm.press(&["print"])?;
        shot(vm, &format!("22-marking-{tag}"))?;
        escape(vm)?;
    }
    vm.press_power_button()?;
    vm.expect("spark: every service has stopped")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}
