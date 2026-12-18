// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! DukUI's render thread under a window server (design row 45.7, PR 2f).
//! alice signs in and starts a window server built for test images, as
//! the `dukui-window` test does, from the same disk of programs, and
//! runs a script as the desktop's command. The script starts ten test
//! windows, `dukui-test frames --name f0` to `f9`, each drawn by the
//! render thread and moving all the time, and drives them with the
//! driver, `dukui-driver`; everything they say goes to the kernel's log,
//! where the host reads it:
//!
//! - each window says its first frame was presented before the next
//!   starts;
//! - the keyboard minimizes the last window (Super+Down), and the window
//!   server says it is suspended, so that it draws nothing;
//! - after it has been hidden for more than 30 seconds, which leaves it
//!   one buffer, a quick switch with the keyboard (Alt+Tab) hints the
//!   hidden window at the Tab press, the window makes a spare buffer,
//!   and the window shows again when Alt is let go: its first frame is
//!   drawn into the spare and makes no buffer;
//! - each window says its timeline holds enough frames;
//! - each window is closed with a line to its socket;
//! - the stand-in for Mail's window, `dukui-test resize --name r --screen
//!   640x480`, is resized through its fixed sequence of sizes, which the
//!   window server must answer with a configure each, and says it has
//!   (`resized r steps`); the script, the desktop and the command at the
//!   console end after it.

use super::super::*;
use super::desktop_windows::CARD_AND_TABLET;
use super::dukui_window::{LABEL, VOLUME, make_disk_with};

/// How many windows the script starts.
const WINDOWS: usize = 10;

/// The script the desktop runs, which waits as `dukui-window`'s does for
/// each line a window says before it takes the next step. The window
/// names are `f0` to `f9`.
///
/// A window that is hidden draws nothing and keeps a spare buffer only
/// once it has been hidden for 30 seconds, so the script waits 32 before
/// it switches to the minimized window: before that the window still
/// holds a free buffer and has nothing to make a spare of. The timeline
/// of a window is asked again until it holds 30 frames, as a window that
/// started late has drawn fewer by then.
const SCRIPT: &str = "\
D=/volumes/vdb
L=/devices/kmsg
O=${XDG_RUNTIME_DIR:-/tmp}/dukui-frames.said
: >$O
heard() { n=0; until grep -qs \"$1\" $O; do n=$((n + 1)); if [ $n -gt ${2:-300} ]; then echo \"dukui-frames: no $1\" >$L; return 1; fi; sleep 0.2; done; }
kept() { n=0; until grep -qs \"timeline $1 kept\" $O; do n=$((n + 1)); if [ $n -gt 100 ]; then echo \"dukui-frames: no timeline $1 kept\" >$L; return 1; fi; $D/dukui-driver tell $1 timeline >$L 2>&1; sleep 0.5; done; }
echo 'dukui-frames: start' >$L
for i in 0 1 2 3 4 5 6 7 8 9; do
  $D/dukui-test frames --name f$i 2>&1 | tee -a $O >$L &
  heard \"shown f$i \" 600
done
echo 'dukui-frames: minimize' >$L
$D/dukui-driver keys super+down >$L 2>&1
heard 'hidden f9'
sleep 32
echo 'dukui-frames: switch' >$L
$D/dukui-driver keys alt+tab >$L 2>&1
heard 'hinted f9'
heard 'spare f9 made'
heard 'visible f9'
heard 'reshown f9 made 0'
echo 'dukui-frames: timeline' >$L
for i in 0 1 2 3 4 5 6 7 8 9; do kept f$i; done
echo 'dukui-frames: quit' >$L
for i in 0 1 2 3 4 5 6 7 8 9; do
  $D/dukui-driver tell f$i quit >$L 2>&1
  heard \"closed f$i\"
done
wait
echo 'dukui-frames: resize' >$L
$D/dukui-test resize --name r --screen 640x480 >$L 2>&1
echo 'dukui-frames: done' >$L
";

const DISKS: &[Disk] = &[
    Disk { label: image::ROOT_LABEL, ..btrfs_disk(Bus::Virtio, 512, ROOT, root_checked) },
    Disk { fat: DUKUI_FRAMES_FILES, ..dukui_files_disk(64 * 1024, LABEL) },
];

/// The test.
pub const CASE: Case = Case {
    name: "dukui-frames",
    about: "DukUI's render thread under a window server: ten dukui-test frames windows are drawn by the render thread and move all the time; the keyboard minimizes one, which the window server says is suspended, a quick switch hints it and its program makes a spare buffer, and its first frame after it shows again makes no buffer; each window's frame timeline holds enough frames, and a line to each socket closes it; the resizable stand-in of Mail's window goes through its sequence of sizes, each answered by a configure",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "lockdep",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: CARD_AND_TABLET,
    script: dukui_frames,
    disks: DISKS,
    second: None,
};

/// Makes the disk of test programs, which holds the script of this test.
pub fn make_disk(ctx: &Ctx, disk: &Disk, path: &Path) -> Result<(), String> {
    make_disk_with(ctx, disk, path, SCRIPT, &[])
}

fn dukui_frames(vm: &mut Vm, case: &Case) -> Result<(), String> {
    owner_signs_in(vm, case)?;
    vm.expect_anywhere(&format!("spark: mounted the FAT filesystem of vdb at {VOLUME}"))?;
    answer_prompt(
        vm,
        "$",
        &format!("clear; {VOLUME}/windowd sh {VOLUME}/run.sh; echo \"desktop $?\""),
    )?;

    // Each window shows before the next starts.
    vm.expect_anywhere("dukui-frames: start")?;
    for number in 0..WINDOWS {
        vm.expect_anywhere(&format!("shown f{number} 160x100"))?;
    }

    // The keyboard minimizes the last window, which is suspended then.
    vm.expect_anywhere("dukui-frames: minimize")?;
    vm.expect_anywhere("hidden f9")?;

    // The quick switch hints it, it makes a spare, and its first frame
    // after it shows again makes no buffer.
    vm.expect_anywhere("dukui-frames: switch")?;
    vm.expect_anywhere("hinted f9")?;
    vm.expect_anywhere("spare f9 made")?;
    vm.expect_anywhere("visible f9")?;
    vm.expect_anywhere("reshown f9 made 0")?;

    // Each window's timeline holds enough frames.
    vm.expect_anywhere("dukui-frames: timeline")?;
    for number in 0..WINDOWS {
        vm.expect_anywhere(&format!("timeline f{number} kept"))?;
    }

    // The windows are closed, and the desktop ends with the script.
    vm.expect_anywhere("dukui-frames: quit")?;
    for number in 0..WINDOWS {
        vm.expect_anywhere(&format!("closed f{number}"))?;
    }

    // The resizable stand-in goes through its sequence of sizes.
    vm.expect_anywhere("dukui-frames: resize")?;
    vm.expect_anywhere("resized r steps")?;
    vm.expect_anywhere("dukui-frames: done")?;
    vm.expect_screen(&["desktop 0"])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_script_is_shell_and_resizes_the_stand_in_after_the_windows_close() {
        let checked = std::process::Command::new("sh")
            .args(["-n", "-c", SCRIPT])
            .output()
            .expect("sh runs");
        assert!(checked.status.success(), "{}", String::from_utf8_lossy(&checked.stderr));
        let quit = SCRIPT.find("echo 'dukui-frames: quit'").unwrap();
        let resize = SCRIPT.find("dukui-test resize --name r --screen 640x480 >$L").unwrap();
        let done = SCRIPT.find("echo 'dukui-frames: done'").unwrap();
        assert!(quit < resize && resize < done);
    }
}
