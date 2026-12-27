// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Windows of one app as tabs of one frame (ADR 1357). alice signs in and
//! starts a window server built for test images, as the `dukui-gallery`
//! test does, and runs a script as the desktop's command. The script starts
//! the gallery, whose windows open as tabs, and drives it with the driver
//! (`dukui-driver`):
//!
//! - Ctrl+T opens a second window, which has the keyboard;
//! - Ctrl+Tab shows the first in its place, and Ctrl+Tab again the second,
//!   as it does only for windows that share a frame;
//! - Move Tab to New Window, from the command palette, gives the second a
//!   frame of its own: Alt+Tab, which goes from frame to frame, reaches the
//!   first;
//! - Merge All Windows brings the two together, and Ctrl+Tab goes from tab
//!   to tab again;
//! - Alt+F4 closes the frame with both windows, and the gallery ends well.
//!
//! What the bar looks like and how tabs are dragged are windowd's own
//! tests (`tests/tabs.rs` and `tests/tab_bar.rs`); no picture is taken.

use super::super::*;
use super::desktop_windows::CARD_AND_TABLET;
use super::dukui_window::{LABEL, VOLUME, make_disk_of};

/// The programs on the test's disk.
const PACKAGES: [&str; 3] = ["windowd", "dukui-driver", "dukui-gallery"];

/// The script the desktop runs. `front` says the number of the gallery's
/// window that has the keyboard. `choose` runs a command by its name from
/// the palette, whose row it waits for. `by_key` presses a key and waits ten
/// seconds for a window to have the keyboard, up to twelve times: the key
/// does nothing where the windows are not as it needs them, which is so
/// until windowd has done what a command asked.
const SCRIPT: &str = r#"D=/volumes/vdb
L=/devices/kmsg
F=${XDG_RUNTIME_DIR:-/tmp}/window-tabs.found
fail() { echo "window-tabs: $*" >$L; $D/dukui-driver windows >$L 2>&1; exit 1; }
retried() { n=0; until $D/dukui-driver "$@" >$F 2>&1; do n=$((n + 1)); if [ $n -gt 120 ]; then cat $F >$L; fail "no $*"; fi; sleep 0.5; done; }
front() { $D/dukui-driver windows 2>/dev/null | sed -n 's/^\* \([0-9]*\) org.dukovo.DukuiGallery .*/\1/p'; }
by_key() { t=0; while [ $t -lt 12 ]; do t=$((t + 1)); $D/dukui-driver keys $1 >$L 2>&1; n=0; while [ $n -lt 20 ]; do n=$((n + 1)); [ "$(front)" = "$2" ] && return; sleep 0.5; done; done; fail "$1 did not give window $2 the keyboard"; }
choose() { $D/dukui-driver keys ctrl+shift+p >$L 2>&1; retried find dialog Command Palette; $D/dukui-driver type $* >$L 2>&1; retried find item $*; $D/dukui-driver keys enter >$L 2>&1; }
echo 'window-tabs: start' >$L
$D/dukui-gallery >$L 2>&1 &
P=$!
$D/dukui-driver wait org.dukovo.DukuiGallery 60 >$L 2>&1
retried find heading Welcome
n=0
until A=$(front); [ -n "$A" ]; do n=$((n + 1)); [ $n -gt 120 ] && fail 'the gallery has no keyboard'; sleep 0.5; done
$D/dukui-driver keys ctrl+t >$L 2>&1
n=0
until B=$(front); [ -n "$B" ] && [ "$B" != "$A" ]; do n=$((n + 1)); [ $n -gt 120 ] && fail 'no second window'; sleep 0.5; done
echo 'window-tabs: opened' >$L
by_key ctrl+tab $A
by_key ctrl+tab $B
echo 'window-tabs: turned' >$L
choose Move Tab to New Window
by_key alt+tab $A
echo 'window-tabs: moved out' >$L
choose Merge All Windows
by_key ctrl+tab $B
echo 'window-tabs: merged' >$L
$D/dukui-driver keys alt+f4 >$L 2>&1
wait $P
echo "window-tabs: closed $?" >$L
"#;

/// What the script says in turn, each after the step it names was seen.
const SAYS: [&str; 5] = [
    "window-tabs: opened",
    "window-tabs: turned",
    "window-tabs: moved out",
    "window-tabs: merged",
    "window-tabs: closed 0",
];

const DISKS: &[Disk] = &[
    Disk { label: image::ROOT_LABEL, ..btrfs_disk(Bus::Virtio, 512, ROOT, root_checked) },
    Disk { fat: WINDOW_TABS_FILES, ..dukui_files_disk(64 * 1024, LABEL) },
];

/// The test.
pub const CASE: Case = Case {
    name: "window-tabs",
    about: "windows of one app as tabs of one frame (ADR 1357): under a window server built with the feature test-input, Ctrl+T opens the DukUI gallery's second window as a tab, Ctrl+Tab goes from tab to tab, Move Tab to New Window gives one a frame of its own that Alt+Tab goes to, Merge All Windows brings both together, and Alt+F4 closes the frame with both",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "lockdep",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: CARD_AND_TABLET,
    script: window_tabs,
    disks: DISKS,
    second: None,
};

/// Makes the disk of test programs, which holds the script of this test.
pub fn make_disk(ctx: &Ctx, disk: &Disk, path: &Path) -> Result<(), String> {
    make_disk_of(ctx, disk, path, &PACKAGES, SCRIPT, &[])
}

fn window_tabs(vm: &mut Vm, case: &Case) -> Result<(), String> {
    owner_signs_in(vm, case)?;
    vm.expect_anywhere(&format!("spark: mounted the FAT filesystem of vdb at {VOLUME}"))?;
    answer_prompt(
        vm,
        "$",
        &format!("clear; {VOLUME}/windowd sh {VOLUME}/run.sh; echo \"desktop $?\""),
    )?;
    for said in SAYS {
        vm.expect_anywhere(said)?;
    }
    vm.expect_screen(&["desktop 0"])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_script_is_shell_and_says_each_line_the_host_waits_for() {
        let checked =
            std::process::Command::new("sh").args(["-n", "-c", SCRIPT]).output().expect("sh runs");
        assert!(checked.status.success(), "{}", String::from_utf8_lossy(&checked.stderr));
        for said in SAYS {
            let said = said.trim_end_matches('0');
            assert!(SCRIPT.contains(said), "{said}");
        }
    }

    /// The driver looks for a command that is not there until its time is
    /// up.
    #[test]
    fn the_script_chooses_commands_by_the_names_they_have() {
        const WORDS: &str =
            include_str!("../../../../../userspace/programs/dukui/dukui/i18n/en-US/dukui.ftl");
        let chosen: Vec<&str> =
            SCRIPT.lines().filter_map(|line| line.strip_prefix("choose ")).collect();
        assert_eq!(chosen.len(), 2);
        for name in chosen.into_iter().chain(["Command Palette"]) {
            assert!(WORDS.contains(&format!("= {name}\n")), "{name}");
        }
    }
}
