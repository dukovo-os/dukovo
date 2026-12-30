// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An app whose windows are documents, on Dukovo with its file service
//! (ADR 1250). alice signs in and starts a window server built for test
//! images, which runs the desktop and a script beside it. Without a desktop
//! an app would ask in a window of its own where a file goes, and there it
//! sees nothing of hers.
//!
//! The app is the SDK's sample `markdown`, in its sandbox, so all that it
//! has of alice's files it has from docd:
//!
//! - a file opened with open(1) shows, and what is typed is in it a little
//!   later without a word about saving;
//! - the version from before is there under Revert to, comes back, and Undo
//!   takes that back;
//! - another program changes the file while something is typed: Keep both
//!   leaves the file as the other program wrote it, asks where to save the
//!   document, which it offers to do beside that, and goes on in there with
//!   what is typed next;
//! - the file is thrown away with trash(1): the window says so, and Put it
//!   back brings it back;
//! - Keep mine and Use the other leave one of the two out, which is an
//!   earlier version from then on;
//! - Print makes a PDF;
//! - a file of more than 1 MiB, which the app reads past docd, is saved by
//!   itself as often as something is typed;
//! - a document that no file has comes back after the app was killed.
//!
//! What the windows look like and all that can go wrong is tested without a
//! machine (`dukui`'s own tests); here it is whether the app, docd and the
//! disk agree on whose a file is, where it went and what it held.

use super::super::*;
use super::desktop_windows::CARD_AND_TABLET;
use super::dukui_window::{LABEL, VOLUME, make_disk_of};

/// The programs on the test's disk.
const PACKAGES: [&str; 2] = ["windowd", "dukui-driver"];

/// The sample, and where a copy of it is built, below the tree's `target`
/// folder as the counter of `dukui-window`.
const SAMPLE: &str = "userspace/programs/sdk/samples/markdown";
const FOLDER: &str = "target/dukui-documents-boot";

/// The app's bundle on the disk.
const BUNDLE: &str = "markdown.dkv";

/// Has the desktop's welcome be as if it had shown.
const NOT_THE_FIRST_TIME: &str =
    "mkdir -p ~/.local/state/desktopd && : >~/.local/state/desktopd/first-time";

/// The script the desktop runs. `retried` runs the driver until it finds
/// what it looks for, and `until_true` a test of the disk, a minute at the
/// most. `saves_until` presses Save in the file window until such a test is
/// true, as a press does nothing there in the first half second (ADR 1226).
/// `chosen` chooses an item of a menu until a button that it leads to is
/// there: a press that comes before the menu is drawn goes to the window under
/// it and closes the menu.
/// Only what each step ends with goes on.
const SCRIPT: &str = r##"D=/volumes/vdb
L=/devices/kmsg
A=org.example.markdown
F=$HOME/driver.said
says() { echo "dukui-documents: $*" >$L; }
fails() { says "no $*"; cat $F >$L; ls -lA $HOME >$L; $D/dukui-driver windows >$L 2>&1; exit 1; }
retried() { n=0; until $D/dukui-driver "$@" >$F 2>&1; do n=$((n + 1)); [ $n -gt 120 ] && fails "$*"; sleep 0.5; done; }
until_true() { n=0; until eval "$1"; do n=$((n + 1)); [ $n -gt 120 ] && fails "$1"; sleep 0.5; done; }
saves_until() { until_true '$D/dukui-driver click button Save >$F 2>&1; sleep 1; '"$1"; }
chosen() { n=0; until $D/dukui-driver find button "$3" >$F 2>&1; do n=$((n + 1)); [ $n -gt 40 ] && fails "$3"; $D/dukui-driver click menu-item "$1" >$F 2>&1; sleep 1; $D/dukui-driver click menu-item "$2" >$F 2>&1; sleep 2; done; }
typed() { retried click field Text; retried keys ctrl+end; retried type "$1"; }
cd $HOME
says 'install'
bundle install --yes $D/markdown.dkv >$L 2>&1 || fails 'app'

says 'a file is saved by itself'
echo '# Lake' >lake.md
open lake.md >$L 2>&1 &
retried wait $A 120
retried find heading Lake
typed 'the tent'
until_true 'grep -q "^the tent$" lake.md'

says 'an earlier version'
chosen File 'Revert to…' Older
retried click button Older
retried click button Restore this one
until_true '! grep -q tent lake.md && grep -q Lake lake.md'
retried click field Text
retried keys ctrl+z
until_true 'grep -q tent lake.md'

says 'another program'
typed ', mine'
echo '# River' >lake.md
retried click button Keep both
saves_until 'grep -q mine "lake (2).md"'
typed ', more'
until_true 'grep -q "mine, more" "lake (2).md"'
until_true '[ "$(cat lake.md)" = "# River" ]'

says 'the Trash'
trash 'lake (2).md' >$L 2>&1 || fails 'trash'
retried click button Put it back
until_true 'grep -q mine "lake (2).md"'
typed ', still'
until_true 'grep -q still "lake (2).md"'

says 'mine, and the other'
typed ', kept'
echo '# Sea' >'lake (2).md'
retried click button Keep mine
until_true 'grep -q "still, kept" "lake (2).md"'
chosen File 'Revert to…' Older
retried click button Older
retried click button Restore this one
until_true 'grep -q Sea "lake (2).md"'
typed ', gone'
echo '# Bay' >'lake (2).md'
retried click button Use the other
retried find heading Bay
chosen File 'Revert to…' Older
retried click button Restore this one
until_true 'grep -q "^, gone" "lake (2).md"'

says 'a PDF'
retried keys ctrl+p
retried click button Save…
saves_until 'find $HOME -name "*.pdf" | grep -q .'
head -c 5 "$(find $HOME -name '*.pdf' | head -n 1)" >$F
grep -q %PDF $F || fails 'PDF'

says 'a large file'
retried keys alt+f4
until_true '! pgrep -x markdown >/dev/null'
{ echo '# Sea'; yes '* The ferry leaves the harbor at ten to seven.' | head -n 30000; } >sea.md
open sea.md >$L 2>&1 &
retried wait $A 60
retried find heading Sea
typed 'The end'
until_true 'tail -n 1 sea.md | grep -q "The end"'
typed ', nearly'
until_true 'tail -n 1 sea.md | grep -q "The end, nearly"'
[ "$(wc -l <sea.md)" -ge 30001 ] || fails 'whole sea.md'

says 'a crash'
retried keys alt+f4
until_true '! pgrep -x markdown >/dev/null'
bundle run $A >$L 2>&1 &
retried wait $A 60
typed '# Never saved'
retried find heading Never saved
sleep 5
pkill -KILL -x markdown
until_true '! pgrep -x markdown >/dev/null'
bundle run $A >$L 2>&1 &
retried wait $A 60
retried find heading Never saved
pkill -x markdown
says 'done'
"##;

/// What the script says of its steps, in this order.
const STEPS: [&str; 10] = [
    "install",
    "a file is saved by itself",
    "an earlier version",
    "another program",
    "the Trash",
    "mine, and the other",
    "a PDF",
    "a large file",
    "a crash",
    "done",
];

const DISKS: &[Disk] = &[
    Disk { label: image::ROOT_LABEL, ..btrfs_disk(Bus::Virtio, 512, ROOT, root_checked) },
    Disk { fat: DUKUI_DOCUMENTS_FILES, ..dukui_files_disk(128 * 1024, LABEL) },
];

/// The test.
pub const CASE: Case = Case {
    name: "dukui-documents",
    about: "an app whose windows are documents, in its sandbox with docd behind it (ADR 1250): the SDK's sample markdown saves a file by itself, brings the version from before back and undoes that, keeps both when another program changed the file and goes on in the second, takes the file out of the Trash, keeps the version of whichever program a person decides against, prints to a PDF, saves a file of more than 1 MiB by itself twice, and has what no file has after it was killed",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "lockdep",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: CARD_AND_TABLET,
    script: dukui_documents,
    disks: DISKS,
    second: None,
};

/// Makes the disk: the window server with test input, the driver, the
/// sample's bundle and the script.
pub fn make_disk(ctx: &Ctx, disk: &Disk, path: &Path) -> Result<(), String> {
    let folder = ctx.root.join(FOLDER);
    if folder.exists() {
        std::fs::remove_dir_all(&folder)
            .map_err(|err| format!("removing {}: {err}", folder.display()))?;
    }
    std::fs::create_dir_all(&folder)
        .map_err(|err| format!("making {}: {err}", folder.display()))?;
    let mut copy = std::process::Command::new("cp");
    host_tool(copy.arg("-r").arg(ctx.root.join(SAMPLE)).arg(&folder))?;
    let app = folder.join("markdown");
    // The sample asks for the DukUI that is published. This is about the tree's.
    let manifest = app.join("Cargo.toml");
    let mut text = std::fs::read_to_string(&manifest)
        .map_err(|err| format!("reading {}: {err}", manifest.display()))?;
    let dukui = ctx.root.join("userspace/programs/dukui/dukui");
    text.push_str(&format!("\n[patch.crates-io]\ndukui = {{ path = {dukui:?} }}\n"));
    std::fs::write(&manifest, text)
        .map_err(|err| format!("writing {}: {err}", manifest.display()))?;
    let built = crate::app::bundle(ctx, &app).map_err(|err| err.to_string())?;
    let bundle = folder.join(BUNDLE);
    std::fs::copy(&built, &bundle).map_err(|err| format!("copying {}: {err}", built.display()))?;
    let mut extra = vec![bundle];
    extra.extend(super::desktop_tour_text::files(ctx, &folder)?);
    make_disk_of(ctx, disk, path, &PACKAGES, SCRIPT, &extra)
}

fn dukui_documents(vm: &mut Vm, case: &Case) -> Result<(), String> {
    owner_signs_in(vm, case)?;
    vm.expect_anywhere(&format!("spark: mounted the FAT filesystem of vdb at {VOLUME}"))?;
    answer_prompt(
        vm,
        "$",
        &format!(
            "clear; {NOT_THE_FIRST_TIME}; env WINDOWD_TEST_DESKTOPD=1 XDG_SESSION_ID=1 \
             {VOLUME}/windowd sh {VOLUME}/run.sh; echo \"desktop $?\""
        ),
    )?;
    vm.expect_anywhere(&format!("dukui-documents: {}", STEPS[0]))?;
    for step in STEPS.windows(2) {
        let next = format!("dukui-documents: {}", step[1]);
        if vm.expect_first(&[&next, "dukui-documents: no "])? == 1 {
            return Err(format!("the step \"{}\" did not come to its end", step[0]));
        }
    }
    vm.expect_screen(&["desktop 0"])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_script_is_shell_and_says_each_step_the_host_waits_for() {
        let checked = std::process::Command::new("sh").args(["-n", "-c", SCRIPT]).output().unwrap();
        assert!(checked.status.success(), "{}", String::from_utf8_lossy(&checked.stderr));
        let said: Vec<&str> = SCRIPT
            .lines()
            .filter_map(|line| line.strip_prefix("says '")?.strip_suffix('\''))
            .collect();
        assert_eq!(said, STEPS);
        assert!(SCRIPT.contains(&format!("$D/{BUNDLE} ")));
    }

    #[test]
    fn what_the_script_presses_is_in_the_windows_words() {
        let words = concat!(
            include_str!("../../../../../userspace/programs/dukui/dukui/i18n/en-US/dukui.ftl"),
            include_str!("../../../../../userspace/programs/atlas/i18n/en-US/atlas.ftl"),
            include_str!(
                "../../../../../userspace/programs/sdk/samples/markdown/i18n/en-US/main.ftl"
            )
        );
        let is_said = |name: &str| words.contains(&format!(" = {name}\n"));
        for line in SCRIPT.lines() {
            // Its words are the menu, the item in quotes and the button.
            if let Some(chosen) = line.strip_prefix("chosen ") {
                let names: Vec<&str> = chosen.split('\'').map(str::trim).collect();
                assert_eq!(names.len(), 3, "{line}");
                assert!(names.iter().all(|name| is_said(name)), "{line}");
                continue;
            }
            let of_saving = line
                .strip_prefix("saves_until() ")
                .and_then(|line| Some(line.split_once("dukui-driver click ")?.1));
            let what = line.strip_prefix("retried click ").or(of_saving);
            let Some(what) = what.and_then(|what| what.split(" >").next()) else { continue };
            let (_, name) = what.split_once(' ').unwrap();
            assert!(is_said(name), "{name}");
        }
    }
}
