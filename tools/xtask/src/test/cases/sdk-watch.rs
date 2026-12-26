// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A Dukovo's half of `dukovo run --watch` and `dukovo replay` (ADR 1247),
//! which the developer's `dukovo` asks of it through `bundle develop`. alice
//! signs in and starts a window server built for test images, which runs a
//! script as the desktop's command.
//!
//! The app is the counter that `dukui new` writes, built twice with the
//! checks of a developer's build: the second version's Increment adds ten.
//! Alice unpacks and signs the first, runs it from its folder with a
//! recording kept, and presses Increment twice. Then
//!
//! - its words change in the folder, and SIGUSR1 has the app that runs show
//!   them, with its count as it was;
//! - the second version's program takes the place of the first and is run:
//!   the first ends by itself, and the second plays the two presses, so that
//!   it opens at 20 and not at 2 or 0;
//! - ended too, it leaves its recording, which the app is started with up to
//!   the first step: it opens at 10, and goes on from there.
//!
//! What `dukovo` does on the developer's computer, following the files and
//! building and sending the app, is not checked here: its own tests do.

use super::super::*;
use super::desktop_windows::CARD_AND_TABLET;
use super::dukui_window::{LABEL, VOLUME, make_disk_of, new_app};

/// The programs on the test's disk.
const PACKAGES: [&str; 2] = ["windowd", "dukui-driver"];

/// Where the counter is written and built, below the tree's `target` folder
/// as that of `dukui-window`.
const FOLDER: &str = "target/sdk-watch-boot";

/// What Increment does in the counter that `dukui new` writes.
pub(super) const INCREMENT: &str = "Increment => self.count += 1,";

/// What it does in the first version, and in the second.
const ADDS: [&str; 2] = [INCREMENT, "Increment => self.count += 10,"];

/// The two versions' files on the disk.
const VERSIONS: [&str; 2] = ["first.dkv", "second.dkv"];

/// The script the desktop runs. `retried` runs the driver until it finds
/// what it looks for, and `heard` waits for a line of what the app wrote to
/// `$O`; each a minute at the most. Only what each step ends with goes on.
/// An administrator reads what the app left, `$LEFT`: no other program of
/// alice's reaches an app's data (ADR 1099).
const SCRIPT: &str = r#"D=/volumes/vdb
L=/devices/kmsg
O=$HOME/app.said
F=$HOME/driver.said
LEFT=/users/.app-data/1000/counter-dev/.dukui/recording.jsonl
fails() { echo "sdk-watch: $*" >$L; cat $O $F >$L; exit 1; }
heard() { n=0; until grep -qs "$1" $O; do n=$((n + 1)); [ $n -gt 300 ] && fails "no $1"; sleep 0.2; done; echo "sdk-watch: heard $1" >$L; }
retried() { n=0; until $D/dukui-driver "$@" >$F 2>&1; do n=$((n + 1)); [ $n -gt 120 ] && fails "no $*"; sleep 0.5; done; cat $F >$L; }
runs() { env DUKUI_TELL=1 "$@" bundle develop $HOME/counter >$O 2>&1 & app=$!; }
cd $HOME
bundle unpack $D/first.dkv counter >$L 2>&1 || fails 'first.dkv is not unpacked'
bundle unpack $D/second.dkv second >$L 2>&1 || fails 'second.dkv is not unpacked'
bundle sign counter >$L 2>&1 || fails 'the folder is not signed'
echo 'sdk-watch: first' >$L
runs DUKUI_RECORD=1
heard 'dukovo-hears: SIGUSR1'
heard 'dukovo-shown: '
retried find heading Count: 0
retried click button Increment
retried find heading Count: 1
retried click button Increment
retried find heading Count: 2
echo 'sdk-watch: words' >$L
sed -i 's/Count:/Number:/' counter/i18n/en-US/main.ftl
bundle sign counter >$L 2>&1 || fails 'the new words are not signed'
kill -USR1 $app
retried find heading Number: 2
echo 'sdk-watch: second' >$L
mv second/bin/counter counter/bin/counter
bundle sign counter >$L 2>&1 || fails 'the second version is not signed'
before=$app
runs DUKUI_RECORD=next
wait $before
echo "sdk-watch: the first ended" >$L
heard '^dukovo-played: .*"of":2'
retried find heading Number: 20
echo 'sdk-watch: replay' >$L
heard 'dukovo-hears: SIGUSR1'
kill $app
wait $app
echo 'queen of hearts' | elevate -S cat $LEFT >counter/recording.jsonl 2>$F || fails 'no recording is left'
bundle sign counter >$L 2>&1 || fails 'the recording is not signed'
runs DUKUI_REPLAY=recording.jsonl DUKUI_REPLAY_TO=1
retried find heading Number: 10
retried click button Increment
retried find heading Number: 20
echo 'sdk-watch: close' >$L
$D/dukui-driver keys alt+f4 >$L 2>&1
wait $app
echo "sdk-watch: closed $?" >$L
"#;

/// What the host reads, in the order the script says it: its own markers,
/// and the lines `dukui-driver find` says of what it found, each of which
/// ends before the node's place.
const SAYS: [&str; 15] = [
    "sdk-watch: first",
    "heading Count: 0 ",
    "heading Count: 1 ",
    "heading Count: 2 ",
    "sdk-watch: words",
    "heading Number: 2 ",
    "sdk-watch: second",
    "sdk-watch: the first ended",
    "sdk-watch: heard ^dukovo-played: ",
    "heading Number: 20 ",
    "sdk-watch: replay",
    "heading Number: 10 ",
    "heading Number: 20 ",
    "sdk-watch: close",
    "sdk-watch: closed 0",
];

const DISKS: &[Disk] = &[
    Disk { label: image::ROOT_LABEL, ..btrfs_disk(Bus::Virtio, 512, ROOT, root_checked) },
    Disk { fat: SDK_WATCH_FILES, ..dukui_files_disk(128 * 1024, LABEL) },
];

/// The test.
pub const CASE: Case = Case {
    name: "sdk-watch",
    about: "an app that dukovo run --watch follows, on the Dukovo it runs on (ADR 1247): run from its folder with a recording kept, the counter shows changed words where it stands; its next version, whose Increment adds ten, ends the first and plays its two presses, so that it opens at 20; started with the recording it left up to the first step, it opens at 10 and goes on",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "lockdep",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: CARD_AND_TABLET,
    script: sdk_watch,
    disks: DISKS,
    second: None,
};

/// Makes the disk: the window server with test input, the driver, both
/// versions of the counter and the script.
pub fn make_disk(ctx: &Ctx, disk: &Disk, path: &Path) -> Result<(), String> {
    let folder = ctx.root.join(FOLDER);
    let app = new_app(ctx, &folder, "counter")?;
    let mut versions = Vec::new();
    for (name, adds) in VERSIONS.iter().zip(ADDS) {
        with_increment(&app.join("src/main.rs"), adds)?;
        let bundle = crate::app::bundle_as_run(ctx, &app).map_err(|err| err.to_string())?;
        let version = folder.join(name);
        std::fs::copy(&bundle, &version)
            .map_err(|err| format!("copying {}: {err}", bundle.display()))?;
        versions.push(version);
    }
    make_disk_of(ctx, disk, path, &PACKAGES, SCRIPT, &versions)
}

/// Has the counter's code `main`, as it was written, increment as `adds`
/// says.
pub(super) fn with_increment(main: &Path, adds: &str) -> Result<(), String> {
    let failed = |err| format!("{}: {err}", main.display());
    let code = std::fs::read_to_string(main).map_err(failed)?;
    std::fs::write(main, code.replace(INCREMENT, adds)).map_err(failed)
}

fn sdk_watch(vm: &mut Vm, case: &Case) -> Result<(), String> {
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
    fn the_script_is_shell_and_says_what_the_host_waits_for_in_that_order() {
        let checked = std::process::Command::new("sh").args(["-n", "-c", SCRIPT]).output().unwrap();
        assert!(checked.status.success(), "{}", String::from_utf8_lossy(&checked.stderr));
        let mut rest = SCRIPT;
        for said in SAYS {
            let line = match said.split_once("heard ") {
                Some((_, pattern)) => format!("heard '{pattern}"),
                None if said.starts_with("heading ") => format!("retried find {}\n", said.trim()),
                None => said.replace("closed 0", "closed $?"),
            };
            let at = rest.find(&line).unwrap_or_else(|| panic!("{line} is not said in its place"));
            rest = &rest[at + line.len()..];
        }
        assert!(VERSIONS.iter().all(|file| SCRIPT.contains(&format!("bundle unpack $D/{file}"))));
    }

    #[test]
    fn the_counter_that_dukui_new_writes_says_what_the_versions_change() {
        let code =
            include_str!("../../../../../userspace/programs/sdk/dukovo/templates/app/src/main.rs");
        assert_eq!(code.matches(INCREMENT).count(), 1);
        let words =
            include_str!("../../../../../userspace/programs/sdk/dukovo/templates/app/i18n/en-US/main.ftl");
        assert_eq!(words.matches("Count:").count(), 1);
    }

    #[test]
    fn a_version_adds_what_it_is_told_and_nothing_else_changes() {
        let main = std::env::temp_dir().join(format!("sdk-watch-{}.rs", std::process::id()));
        let code = |adds: &str| format!("match command {{\n    {adds}\n}}\n");
        std::fs::write(&main, code(ADDS[0])).unwrap();
        for adds in ADDS {
            with_increment(&main, adds).unwrap();
            assert_eq!(std::fs::read_to_string(&main).unwrap(), code(adds));
        }
        std::fs::remove_file(&main).unwrap();
    }
}
