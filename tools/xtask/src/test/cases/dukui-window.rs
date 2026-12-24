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
//! - another line closes the window;
//! - the counter of the design's first chapter, written by `dukui new
//!   counter`, built with `ob app` and put on the disk as a bundle, is
//!   installed and run: the driver finds its heading, `Count: 0`, and its
//!   Increment button; Ctrl+Up makes the heading read `Count: 1`, a click
//!   on the button `Count: 2`, and Alt+F4 closes the app, so that the
//!   script, the desktop and the command at the console end.
//!
//! The image holds neither the driver nor the test window nor a window
//! server with test input: the disk does. The counter is built on the
//! host before the machine starts. `dukui run --no-open` is `ob app` run
//! as a command of its own, which cannot run inside `ob test`, so the
//! test calls what `ob app` does ([`crate::app::bundle`]) on the folder
//! the real `dukui new` wrote.

use super::super::*;
use super::desktop_windows::CARD_AND_TABLET;

/// The disk's label, and where Spark mounts it: the second virtio disk.
pub(super) const LABEL: &str = "DUKUITEST";
pub(super) const VOLUME: &str = "/volumes/vdb";

/// The counter's bundle's file name: `dukui new counter` makes the ID
/// `org.example.counter` at version 0.1.0.
const COUNTER_FILE: &str = "org.example.counter-0.1.0.dkv";

/// Where the counter is written and built, below the tree's `target`
/// folder: `dukui new` finds the tree from where it is run, and the
/// tree's workspace excludes that folder, so Cargo does not take the app
/// for one of its members.
const COUNTER_FOLDER: &str = "target/dukui-boot";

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
///
/// The driver's `find` reads the app's tree, which shows a key's or a
/// click's effect once the app has run it and described itself again,
/// and `click` finds what it clicks the same way: `retried` runs either
/// again until it succeeds, for a minute, and logs what the run that
/// succeeded said, or the last run's failure.
const SCRIPT: &str = "\
D=/volumes/vdb
L=/devices/kmsg
O=${XDG_RUNTIME_DIR:-/tmp}/dukui-window.said
F=${XDG_RUNTIME_DIR:-/tmp}/dukui-window.found
heard() { n=0; until grep -qs \"$1\" $O; do n=$((n + 1)); if [ $n -gt 300 ]; then echo \"dukui-window: no $1\" >$L; return 1; fi; sleep 0.2; done; }
retried() { n=0; until $D/dukui-driver \"$@\" >$F 2>&1; do n=$((n + 1)); if [ $n -gt 120 ]; then echo \"dukui-window: no $*\" >$L; cat $F >$L; return 1; fi; sleep 0.5; done; cat $F >$L; }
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
echo 'dukui-window: install' >$L
bundle install --yes $D/org.example.counter-0.1.0.dkv >$L 2>&1
echo 'dukui-window: counter' >$L
bundle run org.example.counter >$L 2>&1 &
app=$!
$D/dukui-driver wait org.example.counter 120 >$L 2>&1
retried find heading Count: 0
retried find button Increment
echo 'dukui-window: ctrl-up' >$L
$D/dukui-driver keys ctrl+up >$L 2>&1
retried find heading Count: 1
echo 'dukui-window: click' >$L
retried click button Increment
retried find heading Count: 2
echo 'dukui-window: close' >$L
$D/dukui-driver keys alt+f4 >$L 2>&1
wait $app
echo 'dukui-window: done' >$L
";

/// What the host reads of the counter, in the order the script says it:
/// the script's own markers, and the lines `dukui-driver find` says of
/// what it found, each of which ends before the node's place.
const COUNTER_SAYS: [&str; 9] = [
    "dukui-window: counter",
    "heading Count: 0 ",
    "button Increment ",
    "dukui-window: ctrl-up",
    "heading Count: 1 ",
    "dukui-window: click",
    "heading Count: 2 ",
    "dukui-window: close",
    "dukui-window: done",
];

const DISKS: &[Disk] = &[
    Disk { label: image::ROOT_LABEL, ..btrfs_disk(Bus::Virtio, 512, ROOT, root_checked) },
    Disk { fat: DUKUI_FILES, ..dukui_files_disk(192 * 1024, LABEL) },
];

/// The test.
pub const CASE: Case = Case {
    name: "dukui-window",
    about: "a DukUI window driven from outside its process (ADR 1039): a window server built with the feature test-input, from a disk, runs a script as the desktop's command; dukui-test opens a window that says what it hears, and dukui-driver lists it with its app ID and title and the keyboard, presses a key the window hears, has it draw another color and closes it, and the counter app `dukui new` writes, built with ob app and installed from the disk as a bundle, is run: its heading and button are found, Ctrl+Up and a click on Increment count, Alt+F4 closes it, and the desktop ends with its command",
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
    let counter = counter_bundle(ctx)?;
    make_disk_with(ctx, disk, path, SCRIPT, &[counter])
}

/// Writes the counter with the real `dukui new`, in a folder below the
/// tree, and builds and packs it for Dukovo, as `ob app` does, which must
/// leave the counter's lock as its own tests take it. Gives the bundle's
/// file.
fn counter_bundle(ctx: &Ctx) -> Result<PathBuf, String> {
    let scratch = ctx.root.join(COUNTER_FOLDER);
    if scratch.exists() {
        std::fs::remove_dir_all(&scratch)
            .map_err(|err| format!("removing {}: {err}", scratch.display()))?;
    }
    std::fs::create_dir_all(&scratch)
        .map_err(|err| format!("making {}: {err}", scratch.display()))?;
    let mut build =
        userspace::host_cargo_of(ctx, "build", &["dukui-tool"]).map_err(|err| err.to_string())?;
    build.args(["--bin", "dukui"]);
    process::run(ctx, &mut build).map_err(|err| err.to_string())?;
    let mut new = std::process::Command::new(ctx.target.join("programs-host/debug/dukui"));
    new.args(["new", "counter"]).current_dir(&scratch);
    host_tool(&mut new)?;
    let app = scratch.join("counter");
    let bundle = crate::app::bundle(ctx, &app).map_err(|err| err.to_string())?;
    // `cargo test` in the app's folder builds from the lock `ob app` left
    // it, and moves no crate of it.
    let mut locked = process::cargo(ctx);
    locked.args(["metadata", "--locked", "--format-version", "1", "--manifest-path"]);
    process::output(ctx, locked.arg(app.join("Cargo.toml"))).map_err(|err| err.to_string())?;
    if bundle.file_name().and_then(|name| name.to_str()) != Some(COUNTER_FILE) {
        return Err(format!("`dukui new counter` made {}, not {COUNTER_FILE}", bundle.display()));
    }
    Ok(bundle)
}

/// Makes the disk as [`make_disk`] does, with `script` as the script the
/// desktop runs, and the files `extra` beside the programs: the other
/// tests of DukUI's windows carry the same programs.
pub(super) fn make_disk_with(
    ctx: &Ctx,
    disk: &Disk,
    path: &Path,
    script: &str,
    extra: &[PathBuf],
) -> Result<(), String> {
    make_disk_of(ctx, disk, path, &PACKAGES, script, extra)
}

/// Makes such a disk with the programs of `packages`, `windowd` among
/// them for the feature they are built with.
pub(super) fn make_disk_of(
    ctx: &Ctx,
    disk: &Disk,
    path: &Path,
    packages: &[&str],
    script: &str,
    extra: &[PathBuf],
) -> Result<(), String> {
    let toolchain = crate::ports::find_toolchain(ctx).map_err(|err| err.to_string())?;
    let target = ctx.target.join(TARGET);
    userspace::forget_stale_programs_in(ctx, &toolchain, &target).map_err(|err| err.to_string())?;
    let mut cmd = userspace::std_cargo(ctx, "build", &toolchain).map_err(|err| err.to_string())?;
    cmd.env("CARGO_TARGET_DIR", &target).args(["--release", "--features", FEATURE]);
    for package in packages {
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
    for package in packages {
        copy.arg(built.join(package));
    }
    copy.args(extra).arg(&run).arg("::/");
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

    // The counter is installed and run, and counts.
    vm.expect_anywhere("dukui-window: install")?;
    for said in COUNTER_SAYS {
        vm.expect_anywhere(said)?;
    }
    vm.expect_screen(&["desktop 0"])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn the_syntax_of(script: &str) {
        let checked = std::process::Command::new("sh")
            .args(["-n", "-c", script])
            .output()
            .expect("sh runs");
        assert!(checked.status.success(), "{}", String::from_utf8_lossy(&checked.stderr));
    }

    #[test]
    fn the_script_is_shell_the_counter_steps_included() {
        the_syntax_of(SCRIPT);
    }

    #[test]
    fn the_script_says_each_marker_and_finds_each_line_the_host_waits_for() {
        for said in COUNTER_SAYS {
            if said.starts_with("dukui-window: ") {
                assert!(SCRIPT.contains(&format!("echo '{said}' >$L")), "{said}");
            } else {
                let command = format!("retried find {}\n", said.trim_end());
                assert!(SCRIPT.contains(&command), "{said}");
            }
        }
    }

    #[test]
    fn a_retried_step_is_run_again_after_each_failure_and_logs_what_its_success_said_once() {
        use std::os::unix::fs::PermissionsExt;

        let dir = std::env::temp_dir().join(format!("dukui-window-retried-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // A driver that finds nothing twice, then finds the heading.
        let driver = dir.join("dukui-driver");
        let runs = dir.join("runs");
        let stand_in = format!(
            "#!/bin/sh\necho \"$*\" >>{runs}\nif [ $(wc -l <{runs}) -lt 3 ]; then echo \"no $*\"; \
             exit 1; fi\necho \"$2 $3 $4 10 20 60 24\"\n",
            runs = runs.display()
        );
        std::fs::write(&driver, stand_in).unwrap();
        std::fs::set_permissions(&driver, std::fs::Permissions::from_mode(0o755)).unwrap();
        let retried = SCRIPT.lines().find(|line| line.starts_with("retried()")).unwrap();
        let script = format!(
            "D={dir}\nL={dir}/log\nF={dir}/found\n{retried}\nretried find heading Count: 0\n",
            dir = dir.display()
        );
        let ran = std::process::Command::new("sh").args(["-c", &script]).output().unwrap();
        let log = std::fs::read_to_string(dir.join("log")).unwrap_or_default();
        let tries = std::fs::read_to_string(&runs).unwrap_or_default();
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(ran.status.success(), "{}", String::from_utf8_lossy(&ran.stderr));
        assert_eq!(log, "heading Count: 0 10 20 60 24\n");
        assert_eq!(tries.lines().collect::<Vec<_>>(), ["find heading Count: 0"; 3]);
    }

    #[test]
    fn the_counter_is_installed_before_it_runs_and_each_step_waits_for_what_it_needs() {
        let at = |needle: &str| SCRIPT.find(needle).unwrap_or_else(|| panic!("no {needle}"));
        let steps = [
            "dukui-driver tell one quit",
            "bundle install --yes $D/org.example.counter-0.1.0.dkv",
            "bundle run org.example.counter",
            "dukui-driver wait org.example.counter",
            "retried find heading Count: 0",
            "dukui-driver keys ctrl+up",
            "retried find heading Count: 1",
            "retried click button Increment",
            "retried find heading Count: 2",
            "dukui-driver keys alt+f4",
            "wait $app",
            "echo 'dukui-window: done'",
        ];
        let places: Vec<usize> = steps.iter().map(|step| at(step)).collect();
        assert!(places.windows(2).all(|pair| pair[0] < pair[1]), "{places:?}");
        assert!(SCRIPT.contains(COUNTER_FILE));
    }

    #[test]
    fn the_counters_folder_is_one_the_trees_workspace_leaves_out() {
        let manifest = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.toml");
        let text = std::fs::read_to_string(&manifest).expect("the tree's Cargo.toml");
        let table: toml::Table = text.parse().expect("a manifest");
        let excluded: Vec<&str> = table["workspace"]["exclude"]
            .as_array()
            .expect("exclude")
            .iter()
            .filter_map(toml::Value::as_str)
            .collect();
        let top = COUNTER_FOLDER.split('/').next().unwrap();
        assert!(excluded.contains(&top), "{top} is not in {excluded:?}");
    }
}
