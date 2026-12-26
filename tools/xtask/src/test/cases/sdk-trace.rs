// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A Dukovo's half of `dukovo trace` (ADR 1249), which the command on the
//! developer's computer asks of it through `bundle develop`. alice signs in
//! and starts a window server built for test images, which runs a script as
//! the desktop's command.
//!
//! The app is the counter that `dukui new` writes, built as `dukovo run`
//! builds it, with an Increment that holds up its window: it sleeps for
//! longer than three pictures of the screen and reads a file. Alice unpacks
//! and signs it, runs it traced from its folder, presses Increment and
//! closes its window. `trace-told` reads what `bundle develop` wrote:
//!
//! - a frame was late, and it was for the counter's command, as DukUI's
//!   marks say;
//! - the kernel saw the read, with its file and how many bytes it gave;
//! - the bytes themselves are in the trace that `--data` asks for, and in
//!   no other;
//! - the trace has the app's end.
//!
//! Which line of the app's code a call came from is found on the
//! developer's computer, whose own tests check it.

use super::super::*;
use super::desktop_windows::CARD_AND_TABLET;
use super::dukui_window::{LABEL, VOLUME, make_disk_of, new_app};
use super::sdk_watch::with_increment;

/// The programs on the test's disk.
const PACKAGES: [&str; 3] = ["windowd", "dukui-driver", "trace-told"];

/// Where the counter is written and built, below the tree's `target` folder
/// as that of `dukui-window`.
const FOLDER: &str = "target/sdk-trace-boot";

/// The app's bundle on the disk.
const BUNDLE: &str = "slow.dkv";

/// What Increment does.
const SLOWLY: &str = r#"Increment => {
                std::thread::sleep(std::time::Duration::from_millis(60));
                let home = std::env::home_dir().unwrap();
                self.count += i64::from(std::fs::read(home.join("words.txt")).is_ok());
            }"#;

/// The script the desktop runs. `retried` runs the driver until it finds
/// what it looks for, a minute at the most. Only what each step ends with
/// goes on. An administrator writes the file that the app reads, in its
/// folder: no other program of alice's reaches an app's data (ADR 1099).
const SCRIPT: &str = r#"D=/volumes/vdb
L=/devices/kmsg
O=$HOME/app.said
F=$HOME/driver.said
WRITES="cd /users/.app-data/1000/counter-dev && echo 'hello from a file' >words.txt && chmod 644 words.txt"
fails() { echo "sdk-trace: $*" >$L; cat $F >$L; exit 1; }
retried() { n=0; until $D/dukui-driver "$@" >$F 2>&1; do n=$((n + 1)); [ $n -gt 120 ] && fails "no $*"; sleep 0.5; done; cat $F >$L; }
traced() {
  bundle develop $1 $HOME/slow >$O 2>$L & app=$!
  retried find heading Count: 0
  echo 'queen of hearts' | elevate -S sh -c "$WRITES" >$F 2>&1 || fails 'the app has no folder'
  retried click button Increment
  retried find heading Count: 1
  $D/dukui-driver keys alt+f4 >$L 2>&1
  wait $app
  $D/trace-told $O /words.txt >$F 2>&1 || fails 'no trace'
  cat $F >$L
}
cd $HOME
bundle unpack $D/slow.dkv slow >$L 2>&1 || fails 'slow.dkv is not unpacked'
bundle sign slow >$L 2>&1 || fails 'the folder is not signed'
echo 'sdk-trace: calls' >$L
traced --trace
echo 'sdk-trace: calls and data' >$L
traced '--trace --data'
"#;

/// What the host reads, in this order: the script's own markers, and what
/// `dukui-driver find` and `trace-told` say.
const SAYS: [&str; 10] = [
    "sdk-trace: calls",
    "heading Count: 1 ",
    "late after Counter: Increment",
    "file.read /words.txt: 18 bytes, no data",
    "ended 0, lost ",
    "sdk-trace: calls and data",
    "heading Count: 1 ",
    "late after Counter: Increment",
    r#"file.read /words.txt: 18 bytes, data "hello from a file\n""#,
    "ended 0, lost ",
];

const DISKS: &[Disk] = &[
    Disk { label: image::ROOT_LABEL, ..btrfs_disk(Bus::Virtio, 512, ROOT, root_checked) },
    Disk { fat: SDK_TRACE_FILES, ..dukui_files_disk(128 * 1024, LABEL) },
];

/// The test.
pub const CASE: Case = Case {
    name: "sdk-trace",
    about: "what dukovo trace gets of an app from the Dukovo it runs on (ADR 1249): the counter, whose Increment sleeps for 60 ms and reads a file, runs from its folder traced; its trace has a late frame that was for Increment and the read with its file and size, the bytes of the read only when they were asked for, and the app's end",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "lockdep",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: CARD_AND_TABLET,
    script: sdk_trace,
    disks: DISKS,
    second: None,
};

/// Makes the disk: the window server with test input, the driver, the
/// reader of traces, the slow counter and the script.
pub fn make_disk(ctx: &Ctx, disk: &Disk, path: &Path) -> Result<(), String> {
    let folder = ctx.root.join(FOLDER);
    let app = new_app(ctx, &folder, "counter")?;
    with_increment(&app.join("src/main.rs"), SLOWLY)?;
    let built = crate::app::bundle_as_run(ctx, &app).map_err(|err| err.to_string())?;
    let bundle = folder.join(BUNDLE);
    std::fs::copy(&built, &bundle).map_err(|err| format!("copying {}: {err}", built.display()))?;
    make_disk_of(ctx, disk, path, &PACKAGES, SCRIPT, &[bundle])
}

fn sdk_trace(vm: &mut Vm, case: &Case) -> Result<(), String> {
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
    use super::super::sdk_watch::INCREMENT;
    use super::*;

    #[test]
    fn the_script_is_shell_and_does_what_the_host_waits_for() {
        let checked = std::process::Command::new("sh").args(["-n", "-c", SCRIPT]).output().unwrap();
        assert!(checked.status.success(), "{}", String::from_utf8_lossy(&checked.stderr));
        for said in SAYS.iter().filter(|said| said.starts_with("sdk-trace: ")) {
            assert!(SCRIPT.contains(&format!("echo '{said}' >$L\ntraced ")), "{said}");
        }
        assert!(SCRIPT.contains(&format!("bundle unpack $D/{BUNDLE}")));
        assert!(SCRIPT.contains("echo 'hello from a file' >"));
        assert_eq!("hello from a file\n".len(), 18);
    }

    #[test]
    fn increment_is_slow_in_place_of_what_it_was() {
        assert!(SLOWLY.starts_with(INCREMENT.split_once(" => ").unwrap().0));
        assert!(SLOWLY.contains("words.txt") && SCRIPT.contains("/words.txt "));
    }
}
