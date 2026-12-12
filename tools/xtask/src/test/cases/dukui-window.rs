// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A DukUI window driven from outside its process (ADR 1039). alice signs
//! in and starts a window server built for test images, with the
//! feature `test-input`, from a disk: it is the desktop's keeper and its
//! server both, and runs a script as the desktop's command. The script
//! starts the test window, `dukui-test window --name one`, a DukUI
//! window that says what it hears, and drives it with `dukui-driver`;
//! everything they say goes to the kernel's log, where the host reads
//! it:
//!
//! - the window is listed with its app ID and title, and has the keyboard;
//! - a key the driver presses reaches the window as a key of its own;
//! - a line the driver writes to the window's socket changes its color,
//!   and the window says that the new frame was presented;
//! - another line closes the window, and the script, the desktop and
//!   the command at the console end with it.
//!
//! The image holds neither the driver nor the test window nor a window
//! server with test input: the disk does.

use super::super::*;
use super::desktop_windows::CARD_AND_TABLET;

/// The disk's label, and where Spark mounts it: the second virtio disk.
pub(super) const LABEL: &str = "DUKUITEST";
pub(super) const VOLUME: &str = "/volumes/vdb";

/// Where the disk's programs are built: not where the image's are, as the
/// window server there has no test input.
const TARGET: &str = "programs-test-input";

/// The packages the disk holds, with the feature the window server is
/// built with.
const PACKAGES: [&str; 3] = ["windowd", "dukui-driver", "dukui-test"];
const FEATURE: &str = "windowd/test-input";

/// The script the desktop runs. Each tool's output goes to the kernel's
/// log, after a line that says which step it is. The first window of a
/// boot is given a minute, as the first program of its kind starts
/// slowly on an emulated processor; the script waits for the window to
/// end before it does, so that the desktop outlives it.
///
/// What the window says goes to a file too, and the script waits for
/// the window to say it heard a step before it takes the next: a frame
/// shows at the screen's next refresh, and a `quit` told at once would
/// close the window before its new color was presented. A line that
/// does not come in a minute is said to be missing, and the script goes
/// on.
const SCRIPT: &str = "\
D=/volumes/vdb
L=/devices/kmsg
O=${XDG_RUNTIME_DIR:-/tmp}/dukui-window.said
heard() { n=0; until grep -qs \"$1\" $O; do n=$((n + 1)); if [ $n -gt 300 ]; then echo \"dukui-window: no $1\" >$L; return 1; fi; sleep 0.2; done; }
$D/dukui-test window --name one 2>&1 | tee $O >$L &
echo 'dukui-window: waiting' >$L
$D/dukui-driver wait org.dukovo.DukuiTest 60 >$L 2>&1
echo 'dukui-window: windows' >$L
$D/dukui-driver windows >$L 2>&1
echo 'dukui-window: keys' >$L
$D/dukui-driver keys a >$L 2>&1
heard 'key one a'
echo 'dukui-window: color' >$L
$D/dukui-driver tell one color 2266aa >$L 2>&1
heard 'color one 2266aa'
echo 'dukui-window: quit' >$L
$D/dukui-driver tell one quit >$L 2>&1
wait
echo 'dukui-window: done' >$L
";

const DISKS: &[Disk] = &[
    Disk { label: image::ROOT_LABEL, ..btrfs_disk(Bus::Virtio, 512, ROOT, root_checked) },
    Disk { fat: DUKUI_FILES, ..dukui_files_disk(64 * 1024, LABEL) },
];

/// The test.
pub const CASE: Case = Case {
    name: "dukui-window",
    about: "a DukUI window driven from outside its process (ADR 1039): a window server built with the feature test-input, from a disk, runs a script as the desktop's command; dukui-test opens a window that says what it hears, and dukui-driver lists it with its app ID and title and the keyboard, presses a key the window hears, has it draw another color and closes it, and the desktop ends with its command",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "lockdep",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: CARD_AND_TABLET,
    script: dukui_window,
    disks: DISKS,
    second: None,
};

/// Makes the disk of test programs: FAT32 holding the window server with
/// test input, the driver, the test window and the script.
pub fn make_disk(ctx: &Ctx, disk: &Disk, path: &Path) -> Result<(), String> {
    make_disk_with(ctx, disk, path, SCRIPT)
}

/// Makes the disk as [`make_disk`] does, with `script` as the script the
/// desktop runs: the other tests of DukUI's windows carry the same
/// programs.
pub(super) fn make_disk_with(
    ctx: &Ctx,
    disk: &Disk,
    path: &Path,
    script: &str,
) -> Result<(), String> {
    let toolchain = crate::ports::find_toolchain(ctx).map_err(|err| err.to_string())?;
    let target = ctx.target.join(TARGET);
    userspace::forget_stale_std_in(ctx, &toolchain, &target).map_err(|err| err.to_string())?;
    let mut cmd = userspace::std_cargo(ctx, "build", &toolchain).map_err(|err| err.to_string())?;
    cmd.env("CARGO_TARGET_DIR", &target).args(["--release", "--features", FEATURE]);
    for package in PACKAGES {
        cmd.args(["-p", package]);
    }
    process::run(ctx, &mut cmd).map_err(|err| err.to_string())?;
    let built = target.join(userspace::STD_TARGET_NAME).join("release");
    let run = target.join("run.sh");
    std::fs::write(&run, script).map_err(|err| format!("writing {}: {err}", run.display()))?;

    let mut mkfs = std::process::Command::new(fat_tool("mkfs.fat"));
    mkfs.args(["-F", "32", "-n", disk.label, "-i", "4f525448", "-C"])
        .arg(path)
        .arg(disk.kib.to_string());
    host_tool(&mut mkfs)?;
    let mut copy = std::process::Command::new("mcopy");
    copy.arg("-i").arg(path);
    for package in PACKAGES {
        copy.arg(built.join(package));
    }
    copy.arg(&run).arg("::/");
    host_tool(&mut copy).map(drop)
}

fn dukui_window(vm: &mut Vm, case: &Case) -> Result<(), String> {
    owner_signs_in(vm, case)?;
    vm.expect_anywhere(&format!("spark: mounted the FAT filesystem of vdb at {VOLUME}"))?;
    answer_prompt(
        vm,
        "$",
        &format!("clear; {VOLUME}/windowd sh {VOLUME}/run.sh; echo \"desktop $?\""),
    )?;

    // The window shows with its app ID and title, and has the keyboard.
    vm.expect_anywhere("dukui-window: windows")?;
    vm.expect_anywhere("* 1 org.dukovo.DukuiTest DukUI test one")?;
    vm.expect_anywhere("shown one 320x200")?;

    // A key the driver presses is a key of the window's own.
    vm.expect_anywhere("dukui-window: keys")?;
    vm.expect_anywhere("key one a")?;

    // A line to the window's socket has it draw another color.
    vm.expect_anywhere("dukui-window: color")?;
    vm.expect_anywhere("color one 2266aa")?;

    // The window is closed, and the desktop ends with the script.
    vm.expect_anywhere("dukui-window: quit")?;
    vm.expect_anywhere("closed one")?;
    vm.expect_anywhere("dukui-window: done")?;
    vm.expect_screen(&["desktop 0"])
}
