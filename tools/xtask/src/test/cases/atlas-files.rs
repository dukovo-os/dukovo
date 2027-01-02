// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Work on files in Atlas, mostly by the keyboard, with the file service behind it
//! (ADRs 1220, 1222 and 1224). The first boot sets the machine up as
//! desktop-start's does, and alice writes a large file that the second boot
//! has not read yet.
//!
//! In the second boot she opens Atlas with Super+E beside a terminal. In
//! Atlas she makes a folder, gives two files other names, drops one on the
//! folder with the pointer and undoes that, copies a folder's files into
//! another one, undoes that and does it again, and throws them away and
//! undoes that. After each the shell in the terminal says what is
//! on the disk. What trash(1) throws away there she undoes in Atlas too. A
//! copy to a folder of root's opens the trusted prompt, and what comes after
//! her password is root's.
//!
//! Then the same for 2,000 files in 100 folders, against the clock: a copy,
//! a way into the Trash and a delete for good may take [`SLOWER`] times as
//! long as `cp -r` and `rm -r` in the terminal, and [`START`] more. What
//! goes into the Trash is gone from its folder at once.
//!
//! Last, the power goes in the middle of a copy to a USB stick, whose source
//! is on a disk that is made slow for it. On the stick is no file with the
//! name of the copy. When she signs in again the desktop says that it was
//! cut off, and in the window with the work, which the launcher's task
//! opens, Space has it go on to its end.

use super::super::*;
use super::desktop_glance::changed;
use super::desktop_start::{alice_has_a_desktop, prepare_untouched};
use super::desktop_windows::{CARD_AND_TABLET, click, hold, point};
use super::help_session::as_root;
use super::session_prompts::{CARD_SHOWS, next_terminal};
use super::session_sign_in::{ALICE_PASSWORD, powers_off};

/// Dukovo's root, as session-sign-in has it, and the stick.
pub(super) const DISKS: &[Disk] = &[
    Disk { label: image::ROOT_LABEL, ..btrfs_disk(Bus::Virtio, 512, ROOT, root_checked) },
    fat_disk(256 * 1024, 32, STICK, Table::None, Bus::Usb("2")),
];

pub(super) const STICK: &str = "HOLIDAY";

/// The test.
pub const CASE: Case = Case {
    name: "atlas-files",
    about: "work on files in Atlas (ADRs 1220, 1222, 1224): Super+E opens it; a new folder, other names by F2 and by the menu after a click on a column's header, a file dropped on a folder with the pointer, copies, their undo and redo, and the Trash and its undo are on the disk as the shell beside it says, and trash(1) shares both; a copy to root's folder asks at the trusted prompt and comes as root's; 2,000 files are copied, thrown away and deleted for good hardly slower than by cp and rm; a copy to a USB stick that a power cut ended leaves no file of its name, and goes on after the next sign-in",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "lockdep",
    cpus: 2,
    memory: "1G",
    reboot: true,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: CARD_AND_TABLET,
    script: set_up,
    disks: DISKS,
    second: Some(SecondBoot { cmdline: "lockdep", before: nothing_between, script: works }),
};

/// How many MiB alice's large file has, and how many bytes a second the
/// stick takes of the copy that is cut off: 30 seconds of work.
const LARGE: u32 = 60;
const SLOW: u32 = 2 * 1024 * 1024;

/// How long that copy runs. After 5 seconds docd has a record of it.
const BEFORE_THE_CUT: Duration = Duration::from_secs(12);

/// Folders and files in each, for the clock.
const MANY: (usize, usize) = (100, 20);

/// How much longer than `cp` and `rm` the work may take: Atlas shows how far
/// it is, and can undo it.
const SLOWER: u32 = 2;
const START: Duration = Duration::from_secs(3);

/// A folder of root's that everyone may look into.
const ROOTS: &str = "/shared/roots";

/// How long what is thrown away may still show in its folder.
const TRASHED: Duration = Duration::from_secs(2);

/// How long a view, a menu or a sheet may take to have the keyboard after the
/// key that opens it.
pub(super) const SHOWS: Duration = Duration::from_secs(3);

/// From the middle of a list's header to the top of its first row, in
/// pixels.
const TO_THE_HEADER: usize = 16;

/// How long the pointer rests where a drag begins, on its way and at its end:
/// long enough for the window to say that it takes the files, and too short
/// for a folder to open under them.
const RESTS: Duration = Duration::from_millis(300);

/// How often the shell looks for what Atlas is to have done, a second apart.
const TRIES: u32 = 180;

/// How long a window may take to come up, how much of the screen's middle it
/// covers at the least, in percent, and how long that is the same once it is
/// there.
const COMES_UP: Duration = Duration::from_secs(30);
const WINDOW: usize = 20;
/// The same of a chooser over the plain window of a test's app, which has the
/// same ground: its lines, symbols and letters are all that changes.
const CHOOSER: usize = 5;
const AT_REST: Duration = Duration::from_millis(700);

fn set_up(vm: &mut Vm, case: &Case) -> Result<(), String> {
    prepare_untouched(vm, case)?;
    writes_large(vm, "large")?;
    powers_off(vm)
}

/// Has alice, at her console, write the large file `name`.bin, and the sum
/// of it as `name`.sum.
pub(super) fn writes_large(vm: &mut Vm, name: &str) -> Result<(), String> {
    answer_prompt(
        vm,
        "$",
        &format!(
            "clear; head -c {} /devices/urandom >{name}.bin; cksum <{name}.bin >{name}.sum; \
             echo \"{name} written $?\"",
            LARGE * 1024 * 1024
        ),
    )?;
    vm.expect_screen(&[&format!("{name} written 0")])
}

fn works(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    let (alice, _) = alice_has_a_desktop(vm)?;
    next_terminal(vm, alice)?;
    vm.type_text(&format!(
        "mkdir -p w/from w/to; for i in 1 2 3; do echo $i >w/from/$i.txt; done; {}; \
         logger made $?\n",
        as_root(&format!("mkdir -p {ROOTS}"))
    ))?;
    vm.expect("alice: made 0")?;
    opens_atlas(vm, alice)?;

    small_work(vm)?;
    as_administrator(vm, alice)?;
    against_the_clock(vm)?;
    cut_off(vm)?;
    powers_off(vm)
}

/// Opens Atlas with Super+E.
pub(super) fn opens_atlas(vm: &mut Vm, alice: u64) -> Result<(), String> {
    comes_up(vm, |vm| {
        vm.press(&["meta_l-e"])?;
        vm.expect(&format!("sessiond: session {alice} has a new app: process "))
    })
}

/// Waits until the screen shows the window that `opens` opens, and is at
/// rest.
pub(super) fn comes_up(
    vm: &mut Vm,
    opens: impl FnOnce(&mut Vm) -> Result<(), String>,
) -> Result<(), String> {
    comes_up_over(vm, WINDOW, opens)
}

/// Has the test's app in front open a chooser with Ctrl+O, and waits until it
/// has the keyboard.
pub(super) fn opens_a_chooser(vm: &mut Vm) -> Result<(), String> {
    comes_up_over(vm, CHOOSER, |vm| vm.press(&["ctrl-o"]))?;
    std::thread::sleep(SHOWS);
    Ok(())
}

/// As [`comes_up`], where the window changes `covers` percent of the screen's
/// middle at the least.
fn comes_up_over(
    vm: &mut Vm,
    covers: usize,
    opens: impl FnOnce(&mut Vm) -> Result<(), String>,
) -> Result<(), String> {
    let before = vm.screenshot()?;
    opens(vm)?;
    let until = Instant::now() + COMES_UP;
    let mut last = vm.screenshot()?;
    loop {
        std::thread::sleep(AT_REST);
        let now = vm.screenshot()?;
        // A caret may blink meanwhile.
        if changed(&before, &now) > covers && changed(&last, &now) < 1 {
            return Ok(());
        }
        if Instant::now() >= until {
            return Err("no window came up, or the screen does not come to rest".into());
        }
        last = now;
    }
}

/// Presses `keys` one after another in Atlas, each when what the one before
/// opened may have the keyboard.
pub(super) fn keys(vm: &mut Vm, keys: &[&str]) -> Result<(), String> {
    for key in keys {
        vm.press(&[key])?;
        std::thread::sleep(SHOWS);
    }
    Ok(())
}

/// Shows the folder `path` in Atlas.
pub(super) fn goes_to(vm: &mut Vm, path: &str) -> Result<(), String> {
    keys(vm, &["ctrl-l"])?;
    vm.type_text(&format!("{path}\n"))?;
    std::thread::sleep(SHOWS);
    Ok(())
}

/// Has the shell in the terminal wait until `test` is true and say `mark`,
/// with what `answer` prints. The terminal is the window that was used
/// before Atlas, and Atlas is in front again afterwards. When it does not
/// become true, the case ends before the session locks, with Atlas on the
/// screen for its last picture.
pub(super) fn on_the_disk(vm: &mut Vm, mark: &str, test: &str, answer: &str) -> Result<(), String> {
    keys(vm, &["alt-tab"])?;
    the_shell_waits(vm, mark, test, answer)
}

/// The same while work goes on, whose window comes up between the two: the
/// keyboard goes to the terminal by its button in the taskbar. The window
/// that was used last before is in front afterwards.
pub(super) fn on_the_disk_beside_work(
    vm: &mut Vm,
    mark: &str,
    test: &str,
    answer: &str,
) -> Result<(), String> {
    to_the_terminal(vm)?;
    the_shell_waits(vm, mark, test, answer)
}

/// Puts the one terminal in front, whichever window is there: its button is
/// the second of the taskbar.
pub(super) fn to_the_terminal(vm: &mut Vm) -> Result<(), String> {
    keys(vm, &["meta_l-2"])
}

fn the_shell_waits(vm: &mut Vm, mark: &str, test: &str, answer: &str) -> Result<(), String> {
    vm.type_text(&format!(
        "n=0; until {test} || [ $n -ge {TRIES} ]; do n=$((n+1)); sleep 1; done; \
         if [ $n -lt {TRIES} ]; then logger \"{mark}: $({answer})\"; \
         else logger \"never {mark}\"; fi\n"
    ))?;
    let came = vm.expect_first(&[&format!("alice: {mark}: "), &format!("alice: never {mark}")])?;
    vm.press(&["alt-tab"])?;
    std::thread::sleep(SHOWS);
    if came == 0 { Ok(()) } else { Err(format!("never {mark}: {test}")) }
}

fn small_work(vm: &mut Vm) -> Result<(), String> {
    goes_to(vm, "~/w/from")?;
    keys(vm, &["ctrl-shift-n"])?;
    vm.type_text("New one\n")?;
    on_the_disk(vm, "new", "[ -d 'w/from/New one' ]", "true")?;

    let rows = rows_of(vm, "n", "1")?;
    renames(vm, &rows)?;
    drops_on_the_folder_above(vm, &rows)?;
    on_the_disk(vm, "dropped", "[ -f 'w/from/New one/1.txt' ]", "ls w/from | wc -l")?;
    vm.expect("3")?;
    keys(vm, &["ctrl-z"])?;
    on_the_disk(vm, "out again", "[ -f w/from/1.txt ]", "ls 'w/from/New one' | wc -l")?;
    vm.expect("0")?;

    keys(vm, &["ctrl-a", "ctrl-c"])?;
    goes_to(vm, "~/w/to")?;
    keys(vm, &["ctrl-v"])?;
    let copied = "diff -r w/from w/to";
    on_the_disk(vm, "copied", copied, "ls w/to | wc -l")?;
    vm.expect("4")?;
    keys(vm, &["ctrl-z"])?;
    let empty = "[ -z \"$(ls -A w/to)\" ]";
    on_the_disk(vm, "undone", empty, "true")?;
    keys(vm, &["ctrl-y"])?;
    on_the_disk(vm, "redone", copied, "true")?;

    keys(vm, &["ctrl-a", "delete"])?;
    on_the_disk(vm, "thrown away", empty, "ls .local/share/Trash/files | wc -l")?;
    keys(vm, &["ctrl-z"])?;
    on_the_disk(vm, "back", copied, "true")?;

    // The shell's trash(1) has the same Trash, and what it did Atlas undoes.
    let throws = "trash w/to/two.txt";
    let listed = "trash --list | grep -q /w/to/two.txt && echo listed";
    on_the_disk(vm, "by command", throws, listed)?;
    vm.expect("listed")?;
    keys(vm, &["ctrl-z"])?;
    on_the_disk(vm, "back again", copied, "true")?;
    let puts_back = format!("{throws} && trash --put-back two.txt && {copied}");
    on_the_disk(vm, "put back", &puts_back, "true")?;
    on_the_disk(vm, "emptied", "trash --empty --yes", "trash --list")?;
    vm.expect("The Trash is empty.")
}

/// Two rows of a list, the first of which is a folder: where their names
/// begin and end from the left of the screen, where the first is from its
/// top, and how tall both are, in pixels.
struct Rows {
    left: usize,
    right: usize,
    top: usize,
    tall: usize,
}

impl Rows {
    /// The place `y` from the top of the screen in the column of the names,
    /// past the icon.
    fn at(&self, y: usize) -> (i32, i32) {
        ((self.left + 40) as i32, y as i32)
    }
}

/// The rows of the folder whose name begins with `folder` and of the file
/// below it, whose name begins with `file`: where the screen changes when the
/// one is chosen after the other.
fn rows_of(vm: &mut Vm, folder: &str, file: &str) -> Result<Rows, String> {
    let mut chosen = |name: &str| {
        vm.type_text(name)?;
        std::thread::sleep(SHOWS);
        vm.screenshot()
    };
    let (before, after) = (chosen(folder)?, chosen(file)?);
    let differs = |x: usize, y: usize| before.pixel(x, y) != after.pixel(x, y);
    // Between the names and the dates, below the header and above the
    // details pane, nothing else does.
    let right = after.width * 9 / 16;
    let mut lines = (after.height / 4..after.height * 3 / 4).filter(|&y| differs(right, y));
    let top = lines.next().ok_or("no row was chosen by its first letter")?;
    let tall = lines.next_back().unwrap_or(top) - top;
    let left = (0..right).find(|&x| differs(x, top + tall * 3 / 4)).unwrap_or_default();
    Ok(Rows { left, right, top, tall })
}

/// Gives two files other names: one with F2, and one with the menu of its
/// row. Before each, a click on the header "Name" puts the files in another
/// order and leaves the keyboard on the row that was chosen.
fn renames(vm: &mut Vm, rows: &Rows) -> Result<(), String> {
    // A name's end stays: only what is before it is chosen for typing.
    vm.type_text("2")?;
    turns_round(vm, rows)?;
    keys(vm, &["f2"])?;
    vm.type_text("two\n")?;
    std::thread::sleep(SHOWS);
    vm.type_text("3")?;
    turns_round(vm, rows)?;
    keys(vm, &["shift-f10"])?;
    vm.type_text("r")?;
    keys(vm, &["ret"])?;
    vm.type_text("three\n")?;
    let named = "grep -q 2 w/from/two.txt && grep -q 3 w/from/three.txt";
    on_the_disk(vm, "renamed", named, "true")
}

/// Clicks on the header "Name" above `rows`, and waits until the files below
/// the folder, which stays first, are in another order.
fn turns_round(vm: &mut Vm, rows: &Rows) -> Result<(), String> {
    let before = vm.screenshot()?;
    click(vm, rows.at(rows.top - TO_THE_HEADER))?;
    let until = Instant::now() + SHOWS;
    let files = rows.top + rows.tall / 2..before.height * 3 / 4;
    loop {
        std::thread::sleep(RESTS);
        let now = vm.screenshot()?;
        let differs = |x: usize, y: usize| before.pixel(x, y) != now.pixel(x, y);
        if files.clone().any(|y| (rows.left..rows.right).any(|x| differs(x, y))) {
            return Ok(());
        }
        if Instant::now() >= until {
            return Err("a click above the rows did not put the files in another order".into());
        }
    }
}

/// Drags the file in the second of `rows` by its name onto the folder in the
/// first.
fn drops_on_the_folder_above(vm: &mut Vm, rows: &Rows) -> Result<(), String> {
    let (from, to) = (rows.at(rows.top + rows.tall * 3 / 4), rows.at(rows.top + rows.tall / 4));
    point(vm, from)?;
    hold(vm, true)?;
    for way in [(from.0 + 12, from.1), to] {
        std::thread::sleep(RESTS);
        point(vm, way)?;
    }
    std::thread::sleep(RESTS);
    hold(vm, false)
}

/// A copy to a folder where only an administrator may write.
fn as_administrator(vm: &mut Vm, alice: u64) -> Result<(), String> {
    keys(vm, &["ctrl-a", "ctrl-c"])?;
    goes_to(vm, ROOTS)?;
    vm.press(&["ctrl-v"])?;
    // Atlas asks first, and Enter is Continue.
    std::thread::sleep(SHOWS);
    vm.press(&["ret"])?;
    vm.expect(&format!("sessiond: the screens show the prompt of session {alice}"))?;
    std::thread::sleep(CARD_SHOWS);
    vm.type_text(&format!("{ALICE_PASSWORD}\n"))?;
    vm.expect(&format!("sessiond: session {alice} is in front"))?;
    on_the_disk(
        vm,
        "root's",
        &format!("diff -r w/to {ROOTS}"),
        &format!("stat -c %U {ROOTS}/two.txt"),
    )?;
    vm.expect("root")
}

/// The same work by `cp` and `rm` in the terminal and by Atlas, against the
/// clock.
fn against_the_clock(vm: &mut Vm) -> Result<(), String> {
    let (folders, files) = MANY;
    vm.press(&["alt-tab"])?;
    std::thread::sleep(SHOWS);
    vm.type_text(&format!(
        "mkdir -p w/many/1 w/there; for i in $(seq {files}); do cp w/from/two.txt w/many/1/$i; \
         done; for i in $(seq 2 {folders}); do cp -r w/many/1 w/many/$i; done; logger many $?\n"
    ))?;
    vm.expect("alice: many 0")?;
    vm.type_text("logger begins; cp -r w/many w/plain; logger copied $?\n")?;
    let copy = between(vm, "alice: begins", "alice: copied 0")?;
    vm.type_text("logger begins; rm -r w/plain; logger removed $?\n")?;
    let delete = between(vm, "alice: begins", "alice: removed 0")?;
    vm.press(&["alt-tab"])?;
    std::thread::sleep(SHOWS);

    goes_to(vm, "~/w")?;
    vm.type_text("many")?;
    keys(vm, &["ctrl-c"])?;
    goes_to(vm, "~/w/there")?;
    let count = folders * files;
    let copied = format!("[ \"$(find w/there -type f 2>/dev/null | wc -l)\" = {count} ]");
    let took = timed(vm, "copied by Atlas", &copied, &["ctrl-v"])?;
    held_to(took, copy * SLOWER + START, "a copy of many files")?;

    let gone = "[ ! -e w/there/many ]";
    let took = timed(vm, "thrown away", gone, &["ctrl-a", "delete"])?;
    held_to(took, TRASHED, "the way of many files into the Trash")?;
    keys(vm, &["ctrl-z"])?;
    on_the_disk(vm, "all back", &copied, "true")?;

    // Shift+Delete asks with the safe answer first, so that Enter alone
    // deletes nothing.
    keys(vm, &["ctrl-a", "shift-delete", "tab"])?;
    let took = timed(vm, "deleted", gone, &["ret"])?;
    held_to(took, delete * SLOWER + START, "a delete of many files for good")
}

/// How long it is from the line `first` to the line `then`.
pub(super) fn between(vm: &mut Vm, first: &str, then: &str) -> Result<Duration, String> {
    vm.expect(first)?;
    let from = Instant::now();
    vm.expect(then)?;
    Ok(from.elapsed())
}

/// Presses `keys` in Atlas, and how long after the last of them `test` is
/// true in the terminal's shell, which says `mark` then. The window that
/// comes up with work that takes longer than a second may still be there
/// from the work before: the terminal is reached by its button, and that
/// window has time to close before the way back to Atlas.
pub(super) fn timed(vm: &mut Vm, mark: &str, test: &str, keys: &[&str]) -> Result<Duration, String> {
    to_the_terminal(vm)?;
    vm.type_text(&format!("(until {test}; do sleep 0.1; done; logger {mark}) &\n"))?;
    std::thread::sleep(SHOWS);
    vm.press(&["alt-tab"])?;
    std::thread::sleep(SHOWS);
    vm.press(keys)?;
    let from = Instant::now();
    vm.expect(&format!("alice: {mark}"))?;
    Ok(from.elapsed())
}

pub(super) fn held_to(took: Duration, limit: Duration, what: &str) -> Result<(), String> {
    println!("    {what} took {took:.1?} of {limit:.1?}");
    if took > limit {
        return Err(format!("{what} took {took:.1?}, more than {limit:.1?}"));
    }
    Ok(())
}

/// The power goes in the middle of a copy to the stick, and the copy goes on
/// after the next sign-in.
fn cut_off(vm: &mut Vm) -> Result<(), String> {
    copies_slowly(vm, "large", "stick1")?;
    std::thread::sleep(BEFORE_THE_CUT);
    at_full_speed(vm, "stick1")?;
    vm.monitor("system_reset")?;

    let (alice, _) = alice_has_a_desktop(vm)?;
    next_terminal(vm, alice)?;
    let place = format!("/volumes/{STICK}/large.bin");
    vm.type_text(&format!("[ ! -e {place} ]; logger \"half a copy has no name: $?\"\n"))?;
    vm.expect("alice: half a copy has no name: 0")?;
    goes_on(vm, "large")
}

/// Copies `name`.bin in Atlas to the stick, which QEMU has as the device
/// `stick` and which is made slow for it.
pub(super) fn copies_slowly(vm: &mut Vm, name: &str, stick: &str) -> Result<(), String> {
    goes_to(vm, "~")?;
    vm.type_text(&format!("{name}.bin"))?;
    keys(vm, &["ctrl-c"])?;
    goes_to(vm, &format!("/volumes/{STICK}"))?;
    takes(vm, stick, SLOW)?;
    vm.press(&["ctrl-v"])
}

pub(super) fn at_full_speed(vm: &mut Vm, stick: &str) -> Result<(), String> {
    takes(vm, stick, 0)
}

/// Has the USB stick `stick` take `speed` bytes a second, or all that it can
/// if 0. What QEMU throttles is the SCSI disk that it makes in the stick.
fn takes(vm: &mut Vm, stick: &str, speed: u32) -> Result<(), String> {
    let disk = format!("/machine/peripheral/{stick}/{stick}.0/legacy[0]");
    vm.monitor(&format!("block_set_io_throttle {disk} {speed} 0 0 0 0 0"))
}

/// Whether the copy of `name`.bin on the stick is whole, for the shell.
pub(super) fn is_whole(name: &str) -> String {
    format!("cksum </volumes/{STICK}/{name}.bin 2>/dev/null | cmp -s - {name}.sum")
}

/// From the terminal, once the desktop has said that the copy of `name`.bin
/// was cut off, the window with the work is opened, and Space has it go on.
pub(super) fn goes_on(vm: &mut Vm, name: &str) -> Result<(), String> {
    vm.type_text(&format!(
        "until notifications | grep -q 'A copy to {STICK} was cut off'; do sleep 1; done; \
         logger offered\n"
    ))?;
    vm.expect("alice: offered")?;
    vm.type_text(&format!(
        "(until {}; do sleep 1; done; logger {name} is whole) &\n",
        is_whole(name)
    ))?;
    comes_up(vm, |vm| vm.type_text("atlas atlas://work\n"))?;
    std::thread::sleep(SHOWS);
    vm.press(&["spc"])?;
    vm.expect(&format!("alice: {name} is whole"))
}
