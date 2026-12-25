// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The files of alice's Desktop folder on the desktop itself. The first boot
//! sets the machine up as desktop-start's does.
//!
//! In the second boot she clears the desk with Super+D, which gives the
//! desktop the keyboard, and works on the icons by keys alone: a file that
//! she finds by its first letters gets another name, is copied, thrown away
//! and brought back, and a folder is made. After each step the shell beside
//! it says what is on the disk.
//!
//! Then 5,000 files come into the folder at once. The desktop still finds
//! the folder's icon by its letters and gives it another name within
//! [`NAMED`] of the key. Last she drags a file from Atlas's window onto the
//! desktop, where it is then, and no longer where it was.
//!
//! Not checked here: what the icons look like, which the pictures of
//! desktopd's own tests have.

use super::super::*;
use super::atlas_apps::{carries, row_of};
use super::atlas_files::{
    SHOWS, goes_to, held_to, keys, on_the_disk_beside_work, opens_atlas, to_the_terminal,
};
use super::desktop_start::{alice_has_a_desktop, prepare_untouched};
use super::desktop_windows::CARD_AND_TABLET;
use super::session_prompts::next_terminal;
use super::session_sign_in::powers_off;

const DISKS: &[Disk] =
    &[Disk { label: image::ROOT_LABEL, ..btrfs_disk(Bus::Virtio, 512, ROOT, root_checked) }];

/// The test.
pub const CASE: Case = Case {
    name: "atlas-desktop",
    about: "the files of the Desktop folder on the desktop: by keys alone one gets another name, is copied, thrown away and brought back, and a folder is made there, as the shell beside it says; with 5,000 files more in the folder an icon is still found and named within two seconds; a file dragged from Atlas onto the desktop is there and no longer where it was",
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

/// The key that clears the desk of its windows.
const DESK: &str = "meta_l-d";

/// How many files come at once, and how long after the key an icon beside
/// them may take to have its new name on the disk.
const FLOOD: usize = 5000;
const NAMED: Duration = Duration::from_secs(2);

fn set_up(vm: &mut Vm, case: &Case) -> Result<(), String> {
    prepare_untouched(vm, case)?;
    powers_off(vm)
}

fn works(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    let (alice, _) = alice_has_a_desktop(vm)?;
    next_terminal(vm, alice)?;
    vm.type_text(
        "echo one >desktop/plan.txt; mkdir w; echo two >w/two.txt; echo three >w/three.txt; \
         logger made $?\n",
    )?;
    vm.expect("alice: made 0")?;
    keys(vm, &[DESK])?;

    acts(vm)?;
    stands_a_flood(vm)?;
    takes_a_file(vm, alice)?;
    powers_off(vm)
}

/// Waits in the terminal until `test` is true, has what `answer` prints be
/// `says`, and clears the desk again.
fn on_the_disk(
    vm: &mut Vm,
    mark: &str,
    test: &str,
    (answer, says): (&str, &str),
) -> Result<(), String> {
    on_the_disk_beside_work(vm, mark, test, answer)?;
    vm.expect(says)?;
    keys(vm, &[DESK])
}

/// Chooses the icon whose name begins with `letters`.
fn finds(vm: &mut Vm, letters: &str) -> Result<(), String> {
    vm.type_text(letters)?;
    std::thread::sleep(SHOWS);
    Ok(())
}

/// Gives the icon that is chosen the name `name`, before its ending.
fn names(vm: &mut Vm, name: &str) -> Result<(), String> {
    keys(vm, &["f2"])?;
    vm.type_text(&format!("{name}\n"))
}

fn acts(vm: &mut Vm) -> Result<(), String> {
    let count = "ls desktop | wc -l";
    finds(vm, "plan")?;
    names(vm, "paper")?;
    on_the_disk(vm, "named", "[ -e desktop/paper.txt ]", (count, "1"))?;

    finds(vm, "paper")?;
    keys(vm, &["ctrl-c", "ctrl-v"])?;
    let two = "[ $(ls desktop | wc -l) = 2 ]";
    on_the_disk(vm, "copied", two, ("cat desktop/* | uniq -c", "2 one"))?;
    keys(vm, &["ctrl-z"])?;
    let one = "[ $(ls desktop | wc -l) = 1 ]";
    on_the_disk(vm, "undone", one, ("ls desktop", "paper.txt"))?;

    keys(vm, &["ctrl-shift-n"])?;
    vm.type_text("box\n")?;
    on_the_disk(vm, "a folder", "[ -d desktop/box ]", (count, "2"))?;

    finds(vm, "paper")?;
    keys(vm, &["delete"])?;
    let thrown = "trash --list | grep -c /desktop/paper.txt";
    on_the_disk(vm, "thrown away", "[ ! -e desktop/paper.txt ]", (thrown, "1"))?;
    keys(vm, &["ctrl-z"])?;
    on_the_disk(vm, "brought back", "[ -e desktop/paper.txt ]", ("cat desktop/paper.txt", "one"))
}

/// Has many files come at once, and gives an icon a name beside them.
fn stands_a_flood(vm: &mut Vm) -> Result<(), String> {
    to_the_terminal(vm)?;
    vm.type_text(&format!(
        "(cd desktop; seq -f note-%05g {FLOOD} | xargs touch); \
         (until [ -d desktop/crate ]; do sleep 0.1; done; logger the box is a crate) & \
         logger the flood is there\n"
    ))?;
    vm.expect("alice: the flood is there")?;
    keys(vm, &[DESK])?;
    finds(vm, "box")?;
    names(vm, "crate")?;
    let from = Instant::now();
    vm.expect("alice: the box is a crate")?;
    held_to(from.elapsed(), NAMED, "a name beside a flood of files")?;

    to_the_terminal(vm)?;
    vm.type_text("rm desktop/note-*; logger dry $?\n")?;
    vm.expect("alice: dry 0")?;
    keys(vm, &[DESK])
}

/// Drags a file from Atlas, in the right half of the screen, onto the empty
/// desktop beside it.
fn takes_a_file(vm: &mut Vm, alice: u64) -> Result<(), String> {
    opens_atlas(vm, alice)?;
    // Escape leaves the rest of the screen as it is, which the desktop
    // offers the other windows for.
    keys(vm, &["meta_l-right", "esc"])?;
    goes_to(vm, "~/w")?;
    let row = row_of(vm, "two", "three")?;
    let screen = vm.screenshot()?;
    // Beside the first column of icons, which holds them all.
    carries(vm, row, (screen.width as i32 / 3, screen.height as i32 * 3 / 4))?;
    on_the_disk_beside_work(vm, "carried", "[ -e desktop/two.txt ]", "ls w")?;
    vm.expect("three.txt")
}
