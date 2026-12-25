// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A tour of Atlas that keeps a picture of each surface, to be laid beside
//! its drawing, in out/tour-26. It checks nothing, and is not a part of
//! the tests.

use super::super::*;
use super::atlas_files::{at_full_speed, goes_to, opens_atlas};
use super::desktop_start::{alice_has_a_desktop, prepare_untouched};
use super::session_sign_in::{ALICE_PASSWORD, powers_off};

const CARD: &str = "gpu0";
const SCREEN: (i32, i32) = (1280, 760);
const BAR: i32 = 740;

const DISKS: &[Disk] = &[
    Disk { label: image::ROOT_LABEL, ..btrfs_disk(Bus::Virtio, 512, ROOT, root_checked) },
    fat_disk(256 * 1024, 32, "SANDISK", Table::None, Bus::Usb("2")),
];

pub const CASE: Case = Case {
    name: "atlas-tour",
    about: "a tour that keeps a picture of each surface of Atlas",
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
    ],
    script: set_up,
    disks: DISKS,
    second: Some(SecondBoot { cmdline: "lockdep", before: nothing_between, script: tour }),
};

/// What alice's Documents holds, as in the drawings: name, size, day.
const DOCUMENTS: &[(&str, u64, &str)] = &[
    ("budget.ods", 48_000, "2026-12-22 21:14"),
    ("Christmas letter.odt", 31_000, "2026-12-20 10:00"),
    ("Field guide to birds.epub", 8_200_000, "2026-10-11 10:00"),
    ("notes.txt", 2_000, "2026-12-23 08:02"),
    ("README.md", 4_000, "2026-10-19 10:00"),
    ("duke at the lake.jpg", 3_400_000, "2026-08-14 10:00"),
    ("receipts.zip", 12_000_000, "2026-12-01 10:00"),
    ("backup.sh", 1_000, "2026-11-08 10:00"),
];

fn types(vm: &mut Vm, line: &str) -> Result<(), String> {
    answer_prompt(vm, "$", &format!("clear; {line}; echo \"did $?\""))?;
    vm.expect_screen(&["did "]).map(drop)
}

fn set_up(vm: &mut Vm, case: &Case) -> Result<(), String> {
    prepare_untouched(vm, case)?;
    types(vm, "mkdir -p documents downloads pictures; cd documents")?;
    types(vm, "mkdir -p Projects/site 'Taxes 2026' 'Walks with Duke'")?;
    for (name, size, day) in DOCUMENTS {
        types(vm, &format!("head -c {size} /devices/urandom >'{name}'; touch -d '{day}' '{name}'"))?;
    }
    types(vm, "echo hello >'Taxes 2026/one.txt'; echo hi >Projects/plan.md")?;
    types(vm, "touch -d '2026-12-02 10:00' 'Taxes 2026'; touch -d '2026-11-30 10:00' 'Walks with Duke'")?;
    types(vm, "cd ~/pictures; for i in $(seq 4101 4124); do head -c 3400 /devices/urandom >IMG_$i.jpg; done")?;
    types(vm, "cd ~; mkdir downloads/empty; head -c 62914560 /devices/urandom >downloads/film.mkv")?;
    types(vm, "for i in 1 2 3; do echo $i >downloads/$i.txt; done; echo other >downloads/notes.txt")?;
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
    wait(150);
    for down in [true, false] {
        let event = format!(r#"{{"type":"btn","data":{{"button":"{button}","down":{down}}}}}"#);
        vm.input_events(CARD, &[event])?;
        wait(60);
    }
    Ok(())
}

fn right(vm: &mut Vm, at: (i32, i32)) -> Result<(), String> {
    press(vm, "right", at)
}

fn shot(vm: &mut Vm, name: &str) -> Result<(), String> {
    wait(1200);
    let folder = std::env::current_dir().map_err(|err| err.to_string())?.join("out/tour-26");
    std::fs::create_dir_all(&folder).map_err(|err| err.to_string())?;
    vm.keep_screen(&folder.join(format!("{name}.ppm")))
}

fn key(vm: &mut Vm, keys: &[&str]) -> Result<(), String> {
    for key in keys {
        vm.press(&[key])?;
        wait(700);
    }
    Ok(())
}

/// A picture of what `keys` open, which Escape closes `times` times.
fn opened(vm: &mut Vm, name: &str, keys: &[&str], times: usize) -> Result<(), String> {
    key(vm, keys)?;
    shot(vm, name)?;
    for _ in 0..times {
        key(vm, &["esc"])?;
    }
    Ok(())
}

/// Types `line` to the terminal, the window used before the one in front.
fn behind(vm: &mut Vm, line: &str) -> Result<(), String> {
    key(vm, &["alt-tab"])?;
    wait(1000);
    vm.type_text(&format!("clear; {line}\n"))?;
    wait(2500);
    Ok(())
}

/// The pages of Settings that Atlas has, from the terminal behind Atlas,
/// which is in front again afterwards.
fn settings(vm: &mut Vm) -> Result<(), String> {
    behind(vm, "settings atlas &")?;
    wait(3000);
    shot(vm, "13-settings-atlas")?;
    key(vm, &["pgdn"])?;
    shot(vm, "13-settings-atlas-2")?;
    key(vm, &["alt-f4"])?;
    vm.type_text("clear; settings storage &\n")?;
    wait(5000);
    shot(vm, "32-settings-storage")?;
    key(vm, &["pgdn"])?;
    shot(vm, "32-settings-storage-2")?;
    key(vm, &["alt-f4", "alt-tab"])?;
    wait(1000);
    Ok(())
}

/// The menus of the command bar, where it has them with nothing chosen and
/// with a file chosen.
fn command_bar(vm: &mut Vm) -> Result<(), String> {
    const ROW: i32 = 141;
    goes_to(vm, "~/documents")?;
    for (name, x) in [("organize", 262), ("new", 346), ("views", 1069), ("help", 1166)] {
        press(vm, "left", (x, ROW))?;
        shot(vm, &format!("35-{name}"))?;
        key(vm, &["esc"])?;
    }
    vm.type_text("notes")?;
    press(vm, "left", (335, ROW))?;
    shot(vm, "35-open")?;
    key(vm, &["esc"])
}

/// What an administrator is asked: by Atlas, and then on the prompt of the
/// system.
fn administrator(vm: &mut Vm) -> Result<(), String> {
    goes_to(vm, "~/documents")?;
    vm.type_text("notes")?;
    key(vm, &["ctrl-c"])?;
    goes_to(vm, "/system/settings")?;
    shot(vm, "37-system-folder")?;
    key(vm, &["ctrl-v"])?;
    wait(1500);
    shot(vm, "37-atlas-asks")?;
    key(vm, &["ret"])?;
    wait(4000);
    shot(vm, "37-prompt")?;
    key(vm, &["esc"])?;
    wait(2500);
    shot(vm, "37-refused")?;
    key(vm, &["esc"])
}

/// The icons of apps in title bars and in the taskbar, as large as they are
/// and twice that, and after desktopd was started again.
fn icons(vm: &mut Vm, desktopd: u64) -> Result<(), String> {
    behind(vm, &format!("elevate kill {desktopd}"))?;
    wait(2000);
    vm.type_text(&format!("{ALICE_PASSWORD}\n"))?;
    wait(6000);
    shot(vm, "icons-desktopd-ended")?;
    key(vm, &["alt-tab"])?;
    shot(vm, "icons-desktopd-again")?;
    behind(vm, "echo '{\"screens\":{\"virtio0/1\":{\"scale\":2}}}' > ~/.config/windowd.json")?;
    wait(2500);
    shot(vm, "icons-twice-terminal")?;
    key(vm, &["alt-tab"])?;
    wait(1500);
    shot(vm, "icons-twice-atlas")
}

/// Writes `look` into alice's windowd.json from the terminal behind Atlas.
fn look(vm: &mut Vm, look: &str) -> Result<(), String> {
    key(vm, &["alt-tab"])?;
    wait(1000);
    vm.type_text(&format!("clear; echo '{{\"look\":{{{look}}}}}' > ~/.config/windowd.json\n"))?;
    wait(2500);
    key(vm, &["alt-tab"])?;
    wait(1000);
    Ok(())
}

fn tour(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    let (alice, desktopd) = alice_has_a_desktop(vm)?;
    super::session_prompts::next_terminal(vm, alice)?;
    // The Super menu ends the card that welcomes a new person.
    key(vm, &["meta_l", "esc"])?;
    opens_atlas(vm, alice)?;
    wait(2000);
    shot(vm, "05-home")?;

    goes_to(vm, "~/documents")?;
    shot(vm, "01-documents")?;
    vm.type_text("budget")?;
    shot(vm, "01-chosen")?;
    for view in 1..=9 {
        key(vm, &[&format!("ctrl-{view}")])?;
        shot(vm, &format!("02-view-{view}"))?;
    }
    key(vm, &["ctrl-6"])?;
    opened(vm, "06-file-menu", &["shift-f10"], 1)?;
    opened(vm, "06-several-menu", &["shift-down", "shift-down", "shift-f10"], 1)?;
    vm.type_text("Proj")?;
    opened(vm, "06-folder-menu", &["shift-f10"], 1)?;
    opened(vm, "04-address", &["ctrl-l"], 0)?;
    vm.type_text("~/Do")?;
    shot(vm, "04-address-typed")?;
    key(vm, &["esc", "esc"])?;
    opened(vm, "03-split", &["ctrl-backslash"], 0)?;
    key(vm, &["ctrl-backslash"])?;
    opened(vm, "01-no-sidebar", &["f9"], 0)?;
    key(vm, &["f9"])?;

    vm.type_text("budget")?;
    opened(vm, "10-properties", &["alt-ret"], 0)?;
    for page in 2..=4 {
        key(vm, &["ctrl-tab"])?;
        shot(vm, &format!("10-properties-{page}"))?;
    }
    key(vm, &["esc"])?;
    vm.type_text("Proj")?;
    opened(vm, "39-folder-properties", &["alt-ret"], 1)?;
    opened(vm, "06-renaming", &["f2"], 1)?;
    opened(vm, "42-keys", &["ctrl-shift-slash"], 1)?;
    opened(vm, "42-choose-by-name", &["ctrl-shift-s"], 1)?;

    goes_to(vm, "~/pictures")?;
    shot(vm, "02-pictures")?;
    opened(vm, "11-rename-many", &["ctrl-a", "f2"], 1)?;
    opened(vm, "38-delete-for-good", &["ctrl-a", "shift-delete"], 1)?;

    goes_to(vm, "~/downloads/empty")?;
    shot(vm, "12-empty")?;
    goes_to(vm, "~/downloads/not there")?;
    shot(vm, "12-not-there")?;
    key(vm, &["esc", "esc"])?;
    goes_to(vm, "/users/.app-data")?;
    shot(vm, "12-closed")?;
    key(vm, &["esc"])?;

    goes_to(vm, "~/documents")?;
    vm.type_text("notes")?;
    key(vm, &["ctrl-c"])?;
    goes_to(vm, "~/downloads")?;
    key(vm, &["ctrl-v"])?;
    wait(2000);
    opened(vm, "08-one-clash", &[], 1)?;
    goes_to(vm, "~/documents")?;
    key(vm, &["ctrl-a", "ctrl-c"])?;
    goes_to(vm, "~/downloads")?;
    key(vm, &["ctrl-v"])?;
    wait(4000);
    shot(vm, "07-copied")?;
    key(vm, &["ctrl-v"])?;
    wait(3000);
    opened(vm, "08-clashes", &[], 1)?;

    vm.type_text("1.txt")?;
    key(vm, &["delete"])?;
    shot(vm, "09-thrown-away")?;
    goes_to(vm, "trash")?;
    shot(vm, "09-trash")?;
    vm.type_text("1.txt")?;
    shot(vm, "09-trash-chosen")?;
    opened(vm, "09-trash-menu", &["shift-f10"], 1)?;

    goes_to(vm, "computer")?;
    shot(vm, "05-computer")?;
    opened(vm, "38-drive-menu", &["down", "right", "shift-f10"], 1)?;
    opened(vm, "39-drive-properties", &["alt-ret"], 1)?;

    goes_to(vm, "~/downloads")?;
    vm.type_text("film")?;
    key(vm, &["ctrl-c"])?;
    goes_to(vm, "/volumes/SANDISK")?;
    vm.monitor("block_set_io_throttle /machine/peripheral/stick1/stick1.0/legacy[0] 2097152 0 0 0 0 0")?;
    key(vm, &["ctrl-v"])?;
    wait(5000);
    shot(vm, "07-copying")?;
    right(vm, (78, BAR))?;
    shot(vm, "36-taskbar-list")?;
    key(vm, &["esc"])?;
    at_full_speed(vm, "stick1")?;
    wait(8000);
    shot(vm, "07-done")?;

    command_bar(vm)?;
    administrator(vm)?;
    settings(vm)?;

    goes_to(vm, "~/documents")?;
    for (tag, set) in [
        ("light", "\"theme\":\"light\""),
        ("contrast", "\"theme\":\"high-contrast\""),
        ("largest", "\"size\":\"largest\""),
        ("dark", "\"theme\":\"dark\""),
    ] {
        look(vm, set)?;
        goes_to(vm, "~/documents")?;
        vm.type_text("budget")?;
        shot(vm, &format!("28-{tag}-documents"))?;
        opened(vm, &format!("28-{tag}-menu"), &["shift-f10"], 1)?;
        opened(vm, &format!("28-{tag}-properties"), &["alt-ret"], 1)?;
        goes_to(vm, "computer")?;
        shot(vm, &format!("28-{tag}-computer"))?;
    }
    icons(vm, desktopd)?;
    powers_off(vm)
}
