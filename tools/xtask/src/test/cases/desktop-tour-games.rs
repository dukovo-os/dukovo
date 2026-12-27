// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A tour of the five games on the whole desktop, which keeps a picture of
//! each surface to be laid beside its drawing. It checks nothing, and is not
//! a part of the tests: `./ob test boot desktop-tour-games` writes its
//! pictures to out/tour-games, as NAME.ppm.

use super::super::*;
use super::dukui_window::{LABEL, VOLUME, make_disk_with};
use super::games_play::{GAMES, VERSION, installs};
use super::session_prompts::rest_of_line;
use super::session_sign_in::powers_off;

/// The script the desktop runs. `shot` asks the host for a picture and gives
/// it the time to take it. What is not found is said, and the tour goes on.
const SCRIPT: &str = r##"D=/volumes/vdb
L=/devices/kmsg
F=$HOME/driver.said
says() { echo "tour-games: $*" >$L; }
shot() { sleep 1.2; says "shot $1"; sleep 2.2; }
at_once() { says "shot $1"; sleep 2; }
retried() { n=0; until $D/dukui-driver "$@" >$F 2>&1; do n=$((n + 1)); [ $n -gt 10 ] && { says "missed $*"; cat $F >$L; return 1; }; sleep 0.5; done; }
keys() { $D/dukui-driver keys "$@" >$F 2>&1 || cat $F >$L; sleep 0.4; }
at() { $D/dukui-driver pointer $1 $2 >$F 2>&1; sleep 0.3; }
opens() { $1 >$L 2>&1 & retried wait org.dukovo.$1 60; sleep 2.5; }
closes() { keys alt+f4; n=0; while pgrep -x $1 >/dev/null; do n=$((n + 1)); [ $n -gt 20 ] && { pkill -x $1; break; }; sleep 0.5; done; sleep 1; }
menu() { retried click popup-button Game; }
item() { menu && sleep 0.6 && retried click menu-item "$1"; }
cd $HOME
at 1270 5
sleep 4

opens meander
keys right; keys space; shot meander-paused
keys enter; keys up; at_once meander-play
keys esc
retried click radio Mazes; shot meander-home-mazes
retried click radio 'Two players'; shot meander-home-two
keys ctrl+n; shot meander-two; keys esc
closes meander

opens mosaic
keys space
keys p; shot mosaic-paused; keys p
item 'Statistics…'; shot mosaic-statistics; keys alt+f4; sleep 1
keys esc; keys enter; sleep 1
n=0; while [ $n -lt 12 ]; do n=$((n + 1)); keys n; keys space; done
shot mosaic-lost
closes mosaic

opens suits
for game in Spider FreeCell TriPeaks Pyramid; do
  retried click radio $game; sleep 0.5; shot suits-home-$game
  retried click button 'New deal'; sleep 5; shot suits-$game
  keys esc
done
closes suits

opens rubble
keys space; sleep 0.8
keys p; shot rubble-paused
keys f11; sleep 1; keys enter; at_once rubble-full-screen; keys f11; sleep 1
keys esc; shot rubble-home
retried click radio 'Your walls'; shot rubble-walls
retried click button 'New wall'; shot rubble-builder
keys esc
closes rubble

says 'done'
"##;

/// The notice of the first time is as if it had shown.
const FILES: &str = "cd \"$HOME\"\nmkdir -p .config .local/state/desktopd\n\
    echo '{\"locale\":{\"languages\":[\"en-US\"]},\"region\":{\"formats\":\"en-US\",\"hours\":\"12\"},\
    \"session\":{\"lock_after\":0},\"at_sign_in\":[]}' >.config/windowd.json\n\
    : >.local/state/desktopd/first-time\n";

/// Makes the disk with the driver, the window server that takes its input,
/// and the games' bundles.
pub fn make_disk(ctx: &Ctx, disk: &Disk, path: &Path) -> Result<(), String> {
    let bundles = crate::bundles::dir(ctx);
    let files = ctx.target.join("tour-games.sh");
    std::fs::write(&files, FILES).map_err(|err| format!("writing {}: {err}", files.display()))?;
    let mut extra: Vec<PathBuf> =
        GAMES.iter().map(|(id, _)| bundles.join(format!("{id}-{VERSION}.dkv"))).collect();
    extra.push(files);
    make_disk_with(ctx, disk, path, SCRIPT, &extra)
}

pub const CASE: Case = Case {
    name: "desktop-tour-games",
    about: "a tour that keeps pictures of the five games",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "",
    cpus: 4,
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
    script: tour,
    disks: &[
        Disk {
            label: image::ROOT_LABEL,
            kib: 512 * 1024,
            ..btrfs_disk(Bus::Virtio, 512, ROOT_ROOM, root_checked)
        },
        Disk { fat: GAMES_TOUR_FILES, ..dukui_files_disk(256 * 1024, LABEL) },
    ],
    second: None,
};

fn tour(vm: &mut Vm, case: &Case) -> Result<(), String> {
    owner_signs_in(vm, case)?;
    // An image's root has little room beside five games, and the notice of a
    // full disk would lie over their windows.
    unlock(vm)?;
    answer_prompt(vm, "$", "clear; elevate rdisk --grow /devices/vda")?;
    vm.expect_screen(&["/devices/vda3 grows from 512 MiB to 1 GiB."])?;
    answer_prompt(vm, "$", "clear; elevate device resize max /system/settings")?;
    vm.expect_screen(&["Resized device id 1 of '/system/settings' to "])?;
    installs(vm, GAMES.map(|(id, _)| id))?;
    answer_prompt(vm, "$", &format!("clear; sh {VOLUME}/tour-games.sh; echo \"files $?\""))?;
    vm.expect_screen(&["files 0"])?;
    answer_prompt(
        vm,
        "$",
        &format!(
            "clear; env WINDOWD_TEST_DESKTOPD=1 XDG_SESSION_ID=1 {VOLUME}/windowd \
             sh {VOLUME}/run.sh 2>~/windowd.said; echo \"desktop $?\""
        ),
    )?;
    let folder = std::env::current_dir().map_err(|err| err.to_string())?.join("out/tour-games");
    std::fs::create_dir_all(&folder).map_err(|err| err.to_string())?;
    while vm.expect_first(&["tour-games: shot ", "tour-games: done"])? == 0 {
        let name = rest_of_line(vm)?;
        println!("    {name}");
        vm.keep_screen(&folder.join(format!("{name}.ppm")))?;
    }
    powers_off(vm)
}
