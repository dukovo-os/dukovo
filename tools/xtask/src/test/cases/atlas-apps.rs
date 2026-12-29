// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Files in the hands of an app, from Atlas and back (ADRs 1221 and 1225 to
//! 1228). The app is `dukui-test slips`, which shows one text at a time and
//! says what it gets. Its bundle asks for no folder, so it has the files that
//! alice gives it and no others. The first boot sets the machine up as
//! desktop-start's does and gives alice the bundle's file.
//!
//! In the second boot she opens that file in Atlas and installs the app from
//! the sheet, by a key that is not Enter, since nobody knows the app's maker.
//! From then on Enter on a Markdown document opens it in the app, which finds
//! it alone in its folder, though others lie beside it, and can say where it
//! really is. What the app saves is in the file. The app asks for another
//! one: the chooser comes up soon after the key ([`SHOWS_WITHIN`]), Escape
//! gives the app nothing, and what alice chooses it has. It saves that text
//! under another name, in a folder that it never saw.
//!
//! With the two windows side by side she drags a file from Atlas onto the
//! app, which has it then to be read, and the app's file into another folder
//! in Atlas, where a copy of it is. She has Markdown documents open in the
//! text editor from then on, which open(1) says too.
//!
//! What the app saved was a script. The app has the network, so docd marked
//! the file, and Atlas asks twice before it runs: Enter at the second
//! question runs nothing, and only the button does.
//!
//! Not checked here: what the sheets and the chooser look like, which the
//! pictures of Atlas's own tests have.

use super::super::*;
use super::atlas_files::{
    comes_up, goes_to, held_to, keys, on_the_disk_beside_work, opens_atlas, to_the_terminal,
};
use super::desktop_glance::changed;
use super::desktop_start::{alice_has_a_desktop, prepare_untouched};
use super::desktop_windows::{CARD_AND_TABLET, hold, point};
use super::dukui_actions::disk_with;
use super::dukui_window::{LABEL, VOLUME};
use super::help_session::as_root;
use super::session_prompts::next_terminal;
use super::session_sign_in::powers_off;
use crate::app::OfTheTree;

/// The file the disk has the app's bundle in.
const BUNDLE_FILE: &str = "org.example.slips-0.1.0.dkv";

/// The app's command. What the program says goes to the file `said` of the
/// app's data, which `window-test relays` passes on to the log.
const ENTRY: &str =
    "#!/bin/sh\nexec \"$(dirname \"$0\")/dukui-test\" slips \"$@\" >>\"$HOME/said\" 2>&1\n";

/// The app's `bundle.toml`.
const SAYS: &str = r#"
id = "org.example.slips"
name = "Slips"
icon = "notes"

[permissions]
network.outbound = "Looks words up."

[[opens]]
types = ["text/markdown"]
role = "edit"
"#;

const DISKS: &[Disk] = &[
    Disk { label: image::ROOT_LABEL, ..btrfs_disk(Bus::Virtio, 512, ROOT, root_checked) },
    Disk { fat: ATLAS_APPS_FILES, ..dukui_files_disk(96 * 1024, LABEL) },
];

/// The test.
pub const CASE: Case = Case {
    name: "atlas-apps",
    about: "files in the hands of an app, from Atlas and back (ADRs 1221, 1225 to 1228): the app is installed from its file by the sheet, and not by Enter alone; a document opens in it, which finds that file alone and saves it; the chooser comes up within 200 ms of the key, gives nothing at Escape and else what was chosen; a text is saved under another name; a file is dragged from Atlas onto the app and the app's file into a folder in Atlas; another app is chosen for the kind of file; a script that the app with the network saved is asked about twice before it runs",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    // Without lockdep, which slows what is held to the clock.
    cmdline: "",
    cpus: 2,
    memory: "1G",
    reboot: true,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: CARD_AND_TABLET,
    script: set_up,
    disks: DISKS,
    second: Some(SecondBoot { cmdline: "", before: nothing_between, script: works }),
};

/// How long after the key that asks for it the chooser may take to show, and
/// how many times it is opened: the first time its program is read from the
/// disk, and the machine of the test does other work too, so the fastest
/// counts.
const SHOWS_WITHIN: Duration = Duration::from_millis(200);
const OPENED: usize = 4;

/// How much of the screen's middle is another picture at the least once the
/// chooser is there, in percent: its words, lines and pictures, as its ground
/// has the color of the app's.
const CHOOSER: usize = 10;

/// How long a window may take to show or to go, the app to have a file, and
/// how long a window takes no key after it came up over another program's.
const SHOWS: Duration = Duration::from_secs(3);

/// How long the pointer rests on its way in a drag, so that both windows say
/// what a drop would do.
const RESTS: Duration = Duration::from_millis(400);

/// The keys of Atlas's button in the taskbar.
const ATLAS: &str = "meta_l-1";

/// What the script does that the app saves.
const RAN: &str = "w/ran";

/// Makes the disk of the app's bundle.
pub fn make_disk(ctx: &Ctx, disk: &Disk, path: &Path) -> Result<(), String> {
    // The app has no commands folder: what it does is for its window alone.
    let folder = ctx.root.join("userspace/programs/dukui/dukui-test/src");
    disk_with(ctx, disk, path, OfTheTree { folder: &folder, says: SAYS }, ENTRY)
}

fn set_up(vm: &mut Vm, case: &Case) -> Result<(), String> {
    prepare_untouched(vm, case)?;
    vm.expect_anywhere(&format!("spark: mounted the FAT filesystem of vdb at {VOLUME}"))?;
    answer_prompt(
        vm,
        "$",
        &format!(
            "clear; mkdir -p w/to; echo one >w/one.md; echo three >w/three.md; \
             printf '#!/bin/sh\\necho >>~/{RAN}\\n' >w/two.md; cp {VOLUME}/{BUNDLE_FILE} w/; \
             echo \"made $?\""
        ),
    )?;
    vm.expect_screen(&["made 0"])?;
    powers_off(vm)
}

fn works(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    let (alice, _) = alice_has_a_desktop(vm)?;
    next_terminal(vm, alice)?;
    let relays = as_root(
        "/system/tests/posix/window-test relays slips /users/.app-data/1000/slips/said",
    );
    vm.type_text(&format!("{relays} >/dev/null 2>&1 &\n"))?;
    opens_atlas(vm, alice)?;
    goes_to(vm, "~/w")?;

    installs(vm)?;
    opens_and_saves(vm)?;
    chooses(vm)?;
    saves_as_another(vm)?;
    drags(vm)?;
    opens_with_another(vm)?;
    asks_twice(vm)?;
    powers_off(vm)
}

/// Waits for the line of the app.
fn slips(vm: &mut Vm, line: &str) -> Result<(), String> {
    vm.expect(&format!("slips: {line}"))
}

/// Waits until the app has the file `name` of alice's folder with `text`,
/// may do with it what `may` says and finds nothing beside it.
fn has(vm: &mut Vm, name: &str, may: &str, text: &str) -> Result<(), String> {
    slips(vm, &format!("has /users/alice/w/{name}, may {may} it: {text}"))?;
    slips(vm, "sees 0 beside it")
}

/// Installs the app from its file, on whose sheet Enter alone says no.
fn installs(vm: &mut Vm) -> Result<(), String> {
    vm.type_text("org")?;
    comes_up(vm, |vm| vm.press(&["ret"]))?;
    keys(vm, &["ret"])?;
    on_the_disk_beside_work(vm, "not installed", "true", "bundle list | grep -c slips")?;
    vm.expect("0")?;
    comes_up(vm, |vm| vm.press(&["ret"]))?;
    let folder = std::env::current_dir().map_err(|err| err.to_string())?.join("out/tour-27");
    std::fs::create_dir_all(&folder).map_err(|err| err.to_string())?;
    vm.keep_screen(&folder.join("install-sheet.ppm"))?;
    keys(vm, &["shift-tab"])?;
    vm.keep_screen(&folder.join("install-sheet-tab.ppm"))?;
    keys(vm, &["ret"])?;
    std::thread::sleep(SHOWS);
    vm.keep_screen(&folder.join("install-after.ppm"))?;
    on_the_disk_beside_work(vm, "installed", "bundle list | grep -q slips", "bundle list | wc -l")?;
    // Its file goes to the Trash once the app is there.
    let gone = format!("[ ! -e w/{BUNDLE_FILE} ]");
    on_the_disk_beside_work(vm, "in the Trash", &gone, "bundle list | grep -c slips")?;
    vm.expect("1")
}

/// Opens a document in the app, and saves it there.
fn opens_and_saves(vm: &mut Vm) -> Result<(), String> {
    vm.type_text("one")?;
    comes_up(vm, |vm| vm.press(&["ret"]))?;
    slips(vm, "opens a window")?;
    has(vm, "one.md", "change", "one")?;
    vm.press(&["ctrl-s"])?;
    slips(vm, "saved one.md")?;
    // Nothing is left beside the file of how it was written.
    let saved = "grep -q 'Slips was here' w/one.md";
    on_the_disk_beside_work(vm, "saved", saved, "ls -A w | wc -l")?;
    vm.expect("4")
}

/// Has the app ask for a file, against the clock, and gives it one.
fn chooses(vm: &mut Vm) -> Result<(), String> {
    let mut took = Vec::new();
    for _ in 0..OPENED {
        took.push(chooser_shows(vm)?);
        std::thread::sleep(SHOWS);
        vm.press(&["esc"])?;
        slips(vm, "got nothing")?;
        std::thread::sleep(SHOWS);
    }
    println!("    the chooser showed after {took:.0?}");
    let fastest = took.into_iter().min().unwrap_or_default();
    held_to(fastest, SHOWS_WITHIN, "the window that chooses a file")?;

    keys(vm, &["ctrl-o"])?;
    goes_to(vm, "~/w")?;
    vm.type_text("two\n")?;
    has(vm, "two.md", "change", "#!/bin/sh/echo >>~/w/ran")
}

/// How long after its key the chooser shows.
fn chooser_shows(vm: &mut Vm) -> Result<Duration, String> {
    let before = vm.screenshot()?;
    let from = Instant::now();
    vm.press(&["ctrl-o"])?;
    loop {
        let now = vm.screenshot()?;
        let took = from.elapsed();
        if changed(&before, &now) > CHOOSER {
            return Ok(took);
        }
        if took > SHOWS {
            return Err("the window that chooses a file did not show".into());
        }
    }
}

/// Saves the script that the app has under a name that says what it is. The
/// window for it begins in the folder of the last choice.
fn saves_as_another(vm: &mut Vm) -> Result<(), String> {
    keys(vm, &["ctrl-shift-s", "ctrl-a"])?;
    vm.type_text("run.sh\n")?;
    slips(vm, "saved run.sh")?;
    let same = "cmp w/two.md w/run.sh";
    let says = "open --explain w/run.sh | grep -c 'saved it'; chmod +x w/run.sh";
    on_the_disk_beside_work(vm, "saved as another", same, says)?;
    vm.expect("1")
}

/// Drags a file from Atlas onto the app beside it, and the app's file back
/// into another folder.
fn drags(vm: &mut Vm) -> Result<(), String> {
    // The app is in front already, where its button would minimize it. Escape
    // leaves the rest of the screen as it is, which the desktop offers the
    // other windows for.
    keys(vm, &["meta_l-left", "esc", ATLAS, "meta_l-right", "esc"])?;
    goes_to(vm, "~/w")?;
    let (width, height) = {
        let screen = vm.screenshot()?;
        (screen.width as i32, screen.height as i32)
    };
    let slips_text = (width / 4, height / 2);
    let row = row_of(vm, "three", "one")?;
    carries(vm, row, slips_text)?;
    // What is dropped is there to be read, unless Alt is held.
    has(vm, "three.md", "look at", "three")?;

    keys(vm, &[ATLAS])?;
    goes_to(vm, "~/w/to")?;
    carries(vm, slips_text, (width * 3 / 4, height / 2))?;
    let both = "cmp w/to/three.md w/three.md";
    on_the_disk_beside_work(vm, "carried", both, "ls w/to | wc -l")?;
    vm.expect("1")
}

/// Drags what is at `from` to `to`.
pub(super) fn carries(vm: &mut Vm, from: (i32, i32), to: (i32, i32)) -> Result<(), String> {
    point(vm, from)?;
    hold(vm, true)?;
    let middle = (i32::midpoint(from.0, to.0), i32::midpoint(from.1, to.1));
    for way in [(from.0 + 12, from.1), middle, (to.0 - 8, to.1), to] {
        std::thread::sleep(RESTS);
        point(vm, way)?;
    }
    std::thread::sleep(RESTS);
    hold(vm, false)
}

/// Where the row of the file is whose name begins with `name`, in Atlas in
/// the right half of the screen: where the screen changes when it is chosen
/// after the one that begins with `other`, above it.
pub(super) fn row_of(vm: &mut Vm, name: &str, other: &str) -> Result<(i32, i32), String> {
    let mut chosen = |name: &str| {
        vm.type_text(name)?;
        std::thread::sleep(SHOWS);
        vm.screenshot()
    };
    let (before, after) = (chosen(other)?, chosen(name)?);
    // Past the places at the window's side, and above what it says of the
    // file at its foot.
    let x = after.width * 13 / 16;
    let differs = |&y: &usize| before.pixel(x, y) != after.pixel(x, y);
    let last = (after.height / 4..after.height * 7 / 8).rev().find(differs);
    let last = last.ok_or("no row was chosen by its name")?;
    // A few pixels up, off the row's edge.
    Ok((x as i32, last as i32 - 8))
}

/// Has Markdown documents open in the text editor from then on. The editor's
/// window opens with the document, and is closed.
fn opens_with_another(vm: &mut Vm) -> Result<(), String> {
    goes_to(vm, "~/w")?;
    vm.type_text("one")?;
    keys(vm, &["shift-f10"])?;
    // "Open with" is above "Preview". Its own letters find "Open" first, and
    // a space would choose that.
    vm.type_text("preview")?;
    keys(vm, &["up", "right"])?;
    vm.type_text("c")?;
    keys(vm, &["ret"])?;
    vm.type_text("nano")?;
    // Past the list to the box that has the choice kept, and to the button.
    keys(vm, &["tab", "tab", "spc", "tab"])?;
    vm.press(&["ret"])?;
    vm.expect("bundled: nano is chosen for alice to open text/markdown")?;
    std::thread::sleep(SHOWS);
    keys(vm, &["ctrl-q"])?;
    let chosen = "open --explain w/one.md | grep -q 'Opens in nano: you chose it'";
    on_the_disk_beside_work(vm, "another opens it", chosen, "true")
}

/// Runs the script that the app saved, which came from elsewhere.
fn asks_twice(vm: &mut Vm) -> Result<(), String> {
    vm.type_text("run")?;
    // To the button that runs it, and Enter at the question after it.
    keys(vm, &["ret", "shift-tab", "ret", "ret"])?;
    on_the_disk_beside_work(vm, "not run", "true", &format!("ls {RAN} 2>/dev/null | wc -l"))?;
    vm.expect("0")?;

    // Its terminal is another window, so this one waits by itself.
    to_the_terminal(vm)?;
    vm.type_text(&format!("(until [ -e {RAN} ]; do sleep 1; done; logger the script ran) &\n"))?;
    keys(vm, &["alt-tab", "ret", "shift-tab", "ret", "shift-tab", "ret"])?;
    vm.expect("alice: the script ran")
}
