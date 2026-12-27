// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A DukUI game under a window server. alice signs in and starts a window
//! server built for test images, as the `dukui-input` test does, from the
//! same disk of programs, and runs a script as the desktop's command. The
//! script starts one whole DukUI app, `dukui-test game`, whose window is a
//! game's and whose loop says what reaches it, and drives it with the
//! driver (`dukui-driver`); everything they say goes to the kernel's log,
//! where the host reads it:
//!
//! - the window opens full screen, and has nobody's pointer before a key is
//!   pressed in it;
//! - after a key the pointer is held, and a mouse that reports 8,000 times
//!   in a second is heard report by report: the loop's sums of the counts
//!   are what the mouse moved;
//! - Super opens the desktop's list of windows, and with it the person has
//!   their pointer back and the game rests; Escape closes the list, and
//!   Space plays on with the pointer held again;
//! - F11 has the game in a window, which is smaller than the screen;
//! - Alt+F4 closes the window, whose loop says its last step, and a second
//!   start goes on from that step.
//!
//! How many frames the loop drew under the mouse, and how many of them came
//! late, is in the log and not judged here, as an emulated machine is late
//! by itself.

use super::super::*;
use super::desktop_windows::CARD_AND_TABLET;
use super::dukui_window::{LABEL, VOLUME, make_disk_with};

/// The script the desktop runs, which waits as `dukui-widgets`' does for
/// each line the app says before it takes the next step, and forgets what
/// was said with `: >$O`. The machine's tablet puts the pointer at places,
/// which holds none, so a mouse moves first. The first S has the loop hold
/// the pointer, and the second begins its count.
const SCRIPT: &str = r#"D=/volumes/vdb
L=/devices/kmsg
O=${XDG_RUNTIME_DIR:-/tmp}/dukui-game-canvas.said
: >$O
heard() { n=0; until grep -qs "$1" $O; do n=$((n + 1)); if [ $n -gt 300 ]; then echo "dukui-game-canvas: no $1" >$L; exit 1; fi; sleep 0.2; done; }
focused() { n=0; until $D/dukui-driver windows 2>&1 | grep -q "^\* [0-9]* $1 "; do n=$((n + 1)); if [ $n -gt 120 ]; then echo "dukui-game-canvas: $1 has no keyboard" >$L; $D/dukui-driver windows >$L 2>&1; exit 1; fi; sleep 0.5; done; }
driven() { $D/dukui-driver "$@" >$L 2>&1; }
echo 'dukui-game-canvas: start' >$L
$D/dukui-test game 2>&1 | tee -a $O >$L &
driven wait org.dukovo.DukuiGame 60
focused org.dukovo.DukuiGame
heard '^game shown 1024x768$'
heard '^game free$'
echo 'dukui-game-canvas: hold' >$L
driven mouse 1 0
driven keys s
heard '^game held$'
echo 'dukui-game-canvas: mouse' >$L
: >$O
driven keys s
heard '^game frames '
driven mouse 3 -2 8000
driven keys s
heard '^game mouse 8000 24000 -16000$'
echo 'dukui-game-canvas: back' >$L
: >$O
driven keys super
heard '^game free$'
heard '^game rests$'
driven keys esc
focused org.dukovo.DukuiGame
: >$O
driven keys space
heard '^game plays$'
heard '^game held$'
echo 'dukui-game-canvas: window' >$L
: >$O
driven keys f11
heard '^game shown '
echo 'dukui-game-canvas: close' >$L
driven keys alt+f4
wait
heard '^game left [1-9]'
left=$(sed -n 's/^game left //p' $O)
echo 'dukui-game-canvas: again' >$L
$D/dukui-test game 2>&1 | tee -a $O >$L &
heard "^game began $left\$"
focused org.dukovo.DukuiGame
driven keys alt+f4
wait
echo 'dukui-game-canvas: done' >$L
"#;

const DISKS: &[Disk] = &[
    Disk { label: image::ROOT_LABEL, ..btrfs_disk(Bus::Virtio, 512, ROOT, root_checked) },
    Disk { fat: DUKUI_GAME_FILES, ..dukui_files_disk(64 * 1024, LABEL) },
];

/// The test.
pub const CASE: Case = Case {
    name: "dukui-game-canvas",
    about: "a DukUI game under a window server: dukui-test game opens full screen and holds the pointer once a key was pressed; its loop hears each of 8,000 reports that a mouse makes in a second, and their sums are what the mouse moved; Super gives the person their pointer back and the game rests, and Space plays on; F11 has the game in a window; Alt+F4 closes it, and a second start goes on from the step at which the first one's loop left",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "lockdep",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: CARD_AND_TABLET,
    script: dukui_game_canvas,
    disks: DISKS,
    second: None,
};

/// Makes the disk of test programs, which holds the script of this test.
pub fn make_disk(ctx: &Ctx, disk: &Disk, path: &Path) -> Result<(), String> {
    make_disk_with(ctx, disk, path, SCRIPT, &[])
}

/// Each step the script says it takes, and what the app or the driver says
/// in it, in order.
const STEPS: [(&str, &[&str]); 8] = [
    ("start", &["game began 0", "game shown 1024x768", "game free"]),
    ("hold", &["game held"]),
    ("mouse", &["mouse 3 -2 8000 in ", "game mouse 8000 24000 -16000", "game frames "]),
    ("back", &["game free", "game rests", "game plays", "game held"]),
    ("window", &["game shown "]),
    ("close", &["game left "]),
    ("again", &["game began "]),
    ("done", &[]),
];

fn dukui_game_canvas(vm: &mut Vm, case: &Case) -> Result<(), String> {
    owner_signs_in(vm, case)?;
    vm.expect_anywhere(&format!("spark: mounted the FAT filesystem of vdb at {VOLUME}"))?;
    answer_prompt(
        vm,
        "$",
        &format!("clear; {VOLUME}/windowd sh {VOLUME}/run.sh; echo \"desktop $?\""),
    )?;
    for (step, lines) in STEPS {
        vm.expect_anywhere(&format!("dukui-game-canvas: {step}"))?;
        for line in lines {
            vm.expect_anywhere(line)?;
        }
    }
    vm.expect_screen(&["desktop 0"])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_script_is_shell_and_says_each_step() {
        let checked =
            std::process::Command::new("sh").args(["-n", "-c", SCRIPT]).output().expect("sh runs");
        assert!(checked.status.success(), "{}", String::from_utf8_lossy(&checked.stderr));
        let mut rest = SCRIPT;
        for (step, _) in STEPS {
            let said = format!("echo 'dukui-game-canvas: {step}' >$L");
            let (_, after) = rest.split_once(&said).expect(step);
            rest = after;
        }
    }

    #[test]
    fn the_script_waits_for_lines_the_app_says() {
        const APP: &str =
            include_str!("../../../../../userspace/programs/dukui/dukui-test/src/game.rs");
        assert!(APP.contains("\"org.dukovo.DukuiGame\""));
        for line in ["began", "shown", "plays", "rests", "mouse", "frames", "left"] {
            assert!(APP.contains(&format!("\"game {line}")), "{line}");
        }
    }
}
