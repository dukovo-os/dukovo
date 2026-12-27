// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a person makes their own of the desktop: a command of theirs in the
//! Super menu, the taskbar's place, the clipboard's history, what starts at
//! a sign-in, the screen's mode and the screen reader (ADRs 1200 to 1206).
//!
//! The first boot is alice's, at a console, with the window server built for
//! test images, as in `desktop-restart`: `dukui-driver` presses the keys and
//! reads the windows' trees, and the script beside it reads the files that
//! the desktop and the Settings program write. The script says each part on
//! the kernel's log.
//!
//! - Her startup app runs once.
//! - Super+R and `./wonderland.sh` run her script. The box's button adds it
//!   to the Super menu: its launcher's file is there and it is pinned, and
//!   the menu's search finds and starts it.
//! - Super+I opens Settings, and the arrows choose the screen's left edge
//!   for the taskbar, which desktop.json then has. The host presses the
//!   right button at that edge and chooses the last line but one of the
//!   menu, which opens the Taskbar page: the taskbar is there, and its menu
//!   leads to its page. "Put this page back" takes the choice back, and the
//!   same is done at the lower edge.
//! - The clipboard's history is turned on in Settings. Of two copies made in
//!   a terminal, Super+V pastes the one that is chosen, by its words and by
//!   an arrow. A copy that is marked as a secret is not found.
//! - Another window server takes the place of the first within the session:
//!   the terminal's window comes back to it, and the startup app does not run
//!   again.
//!
//! In the second boot alice signs in at the screen, where sessiond, authd
//! and consoled have their parts. No program of a test reaches that desktop,
//! so the host presses the keys, looks at the screen for what opens, and
//! reads the log: her startup app tells there what desktopd notes of the
//! open apps, and the screen reader what it says.
//!
//! - The startup app runs once more.
//! - The screen reader, turned on in Settings, runs readerd, and off ends
//!   it.
//! - Her windowd.json gives the screen another mode: the reader says the
//!   card that asks whether to keep it, and with no answer the mode is back
//!   after 15 seconds, on the screen and in the file.
//! - A copy is pasted from the history, and she signs out with Settings open.
//!   After the next sign-in Settings has its window again, the startup app
//!   ran once more and the history has nothing.
//!
//! Not checked here: that an app with `files.home` can add no startup
//! program and no launcher, which `desktop-files` has the means for; what
//! the panels look like, which their own tests compare with pictures; and
//! that the windows which come back to another window server are of their
//! launchers, and that only the apps which do not come back are asked about.
//! sessiond tells the launchers, and it has no part in a desktop at a
//! console: its tests, windowd's and desktopd's have both.

use super::super::*;
use super::desktop_games::{MACHINE, said, shown};
use super::desktop_start::{alice_has_a_desktop, has_a_desktop};
use super::desktop_windows::{point, press_right};
use super::dukui_window::{LABEL, VOLUME, make_disk_with};
use super::session_prompts::{alice_signs_in, rest_of_line, terminal};
use super::session_sign_in::{BOB_PASSWORD, GRAPHICAL_LINES, powers_off};
use crate::screen::Image;

/// The script the first boot's desktop runs. Its parts go to the kernel's
/// log, where the host reads them; what the window server says is in the
/// file that its standard error is sent to.
///
/// `waits` runs its words twice a second until they succeed, and gives up
/// after a minute and a half by the clock, long before the host does, which
/// hears by `FAILED` what did not come. That is said last, since the machine
/// ends with it, after what the windows, the keyboard and the window server
/// were at. The functions before it are what is waited for: `keyboard 1` is
/// true while a window has the keyboard and `keyboard 0` while a panel of the
/// desktop has it, whose tree the driver does not read.
/// `goes` has Settings search for words, whose first row gets the keyboard.
///
/// `enters` and `closes` press their key again each time they are asked: the
/// desktop reads a copy in its own time, and a panel closes in its own. A key
/// that comes too often is the window's behind the panel. The terminal's
/// program takes no notice of an empty line, and the Enter after `closes`
/// ends the line that an Escape may have begun there.
const SCRIPT: &str = r#"D=/volumes/vdb
L=/devices/kmsg
W=$HOME/windowd.said
O=${XDG_RUNTIME_DIR:-/tmp}/desktop-yours.said
C=$HOME/.config/desktop.json
HISTORY='Keep what you copy, to paste it again with Super+V'
: >$O
: >$O.why
says() { echo "desktop-yours: $*" >$L; }
failed() { $D/dukui-driver windows >$L 2>&1; $D/dukui-driver focus >$L 2>&1; cat $O.why >$L; tail -n 5 $W >$L; says "FAILED: $*"; exit 1; }
keys() { $D/dukui-driver keys "$@" >$L 2>&1; }
types() { $D/dukui-driver type "$@" >$L 2>&1; }
clicks() { $D/dukui-driver click "$@" >$L 2>&1; }
found() { $D/dukui-driver find "$@" >/dev/null 2>$O.why; }
focus() { [ "$($D/dukui-driver focus 2>/dev/null)" = "focus $*" ]; }
front() { $D/dukui-driver windows 2>/dev/null | grep -q "^\* [0-9]* $1 "; }
keyboard() { [ "$($D/dukui-driver windows 2>/dev/null | grep -c '^\*')" = "$1" ]; }
drew() { [ "$(grep -c 'desktopd drew the desktop' $W)" -ge "$1" ]; }
has() { grep -qs "$2" "$1"; }
lacks() { ! has "$@"; }
lines() { [ "$(grep -c . "$1" 2>/dev/null)" = "$2" ]; }
kept() { [ "$(grep -cx "$1" $HOME/kept)" = "$2" ]; }
enters() { keys enter; sleep 0.5; kept "$@"; }
closes() { keys esc; keyboard 1; }
secret() { keys s; has $O 'secret yours'; }
waits() { t=$(($(date +%s) + 90)); until "$@"; do [ $(date +%s) -lt $t ] || failed "no $*"; sleep 0.5; done; }
opens() { keys "$1"; waits keyboard 0; }
goes() { keys ctrl+f; types "$1"; keys enter; }
pastes() { opens super+v; types "$1"; waits enters "$1-copy" "$2"; waits keyboard 1; }

$D/dukui-test window --name yours 2>&1 | tee -a $O >$L &
waits drew 1
waits keyboard 1
waits lines $HOME/started 1

opens super+r
types ./wonderland.sh
keys enter
waits lines $HOME/ran 1
waits keyboard 1
opens super+r
types ./wonderland.sh
keys tab enter
waits has $C own/wonderland
waits has $HOME/.local/share/launchers/wonderland.json wonderland.sh
waits closes
opens super
types wonderland
keys enter
waits lines $HOME/ran 2
waits keyboard 1
says 'a command of hers'

keys super+i
waits front org.dukovo.settings
waits found heading Taskbar
goes 'screen edge'
waits focus radio Bottom
keys right
waits has $C '"edge": *"left"'
goes 'keep what you copy'
waits focus switch "$HISTORY"
says 'the taskbar is at the left'
waits found heading Taskbar
waits clicks link Put this page back as it was built
waits clicks button Put back
waits found link Undo
waits lacks $C '"edge"'
goes 'keep what you copy'
waits focus switch "$HISTORY"
says 'the taskbar is back'
waits found heading Taskbar
goes 'keep what you copy'
waits focus switch "$HISTORY"
keys space
waits has $C '"history": *true'
goes 'read the screen aloud'
waits found heading Accessibility
keys alt+f4
waits front org.dukovo.DukuiTest
says 'settings of hers'

terminal sh $HOME/copies.sh >$L 2>&1 &
waits front org.dukovo.terminal
types copy one
keys enter
pastes first 1
types copy two
keys enter
pastes second 1
opens super+v
keys down
waits enters first-copy 2
waits keyboard 1
opens super+v
waits enters second-copy 2
waits keyboard 1
says 'both copies'
keys alt+tab
waits front org.dukovo.DukuiTest
$D/dukui-driver tell yours secret >$L 2>&1
waits secret
keys alt+tab
waits front org.dukovo.terminal
types copy three
keys enter
pastes third 1
opens super+v
types secret
keys enter
waits closes
keys enter
pastes third 2
kept dukui-test-secret 0 || failed 'the history has the secret'
says 'no secret'

kill -USR2 $PPID
waits drew 2
waits front org.dukovo.terminal
opens super
types wonderland
keys enter
waits lines $HOME/ran 3
lines $HOME/started 1 || failed 'the startup app ran again with another window server'
waits keyboard 1
says 'no second start'
types quit
keys enter
wait
says 'done'
"#;

/// What the script says as it goes, in this order.
const COMMAND_OF_HERS: &str = "a command of hers";
const AT_THE_LEFT: &str = "the taskbar is at the left";
const BACK: &str = "the taskbar is back";
const SETTINGS_OF_HERS: &str = "settings of hers";
const BOTH_COPIES: &str = "both copies";
const NO_SECRET: &str = "no secret";
const NO_SECOND_START: &str = "no second start";
const DONE: &str = "done";

/// What it says when it gives up, with why.
const FAILED: &str = "desktop-yours: FAILED: ";

/// The command alice types into the Run box: it leaves a line each time it
/// runs.
const WONDERLAND: &str = "#!/bin/sh\necho ran >>\"$HOME/ran\"\n";

/// Alice's startup app. It leaves a line each time it runs, says how many
/// there are, and then says each change of what desktopd notes of the open
/// apps, until the session ends it. The file is replaced whole, so no half of
/// it is read.
const AT_START: &str = r#"#!/bin/sh
echo started >>"$HOME/started"
logger "desktop-yours: starts $(grep -c . "$HOME/started")"
said=
while sleep 1; do
    now=$(cat "$HOME/.local/state/desktopd/session.json" 2>/dev/null)
    if [ "$now" != "$said" ]; then
        said=$now
        logger "desktop-yours: noted $now"
    fi
done
"#;

/// What runs in the terminal that is copied from and pasted to. A line that
/// asks for a copy has one made, as OSC 52 carries it, right after the Enter
/// that ended the line: the window server takes a copy only then. The copies
/// end in a line end, so a paste is a line here without another key.
const COPIES: &str = r#"copies() { printf '\033]52;c;%s\033\\' "$1"; }
logger 'desktop-yours: copies are made'
while read -r line; do
    case $line in
    'copy one') copies Zmlyc3QtY29weQo= ;;
    'copy two') copies c2Vjb25kLWNvcHkK ;;
    'copy three') copies dGhpcmQtY29weQo= ;;
    quit) exit 0 ;;
    esac
    echo "$line" >>"$HOME/kept"
    logger "desktop-yours: kept $line"
done
"#;

/// Gives the screen another mode, as a person's editor saves the file: in
/// one step.
const SMALLER: &str = r#"file=$HOME/.config/windowd.json
echo '{"screens":{"virtio0/0":{"mode":"800x600"}},"session":{"lock_after":0},"at_sign_in":[]}' \
  >$file.next
mv $file.next $file
"#;

/// Puts alice's files in their places: the scripts, the launcher of her
/// startup app, and settings with which it starts and the session does not
/// lock and has no terminal of its own at the start. The notice of the first
/// time is as if it had shown.
const FILES: &str = r#"set -e
cd "$HOME"
mkdir -p .config .local/share/launchers .local/state/desktopd
for file in wonderland.sh at-start.sh copies.sh smaller.sh; do cp /volumes/vdb/$file .; done
chmod 755 wonderland.sh at-start.sh
echo '{"name":"At start","command":["./at-start.sh"]}' >.local/share/launchers/at-start.json
echo '{"session":{"startup":["own/at-start"]}}' >.config/desktop.json
echo '{"session":{"lock_after":0},"at_sign_in":[]}' >.config/windowd.json
: >.local/state/desktopd/first-time
: >kept
"#;

/// What desktopd notes of the open apps while Settings alone has a window,
/// in a session that goes on.
const SETTINGS_OPEN: &str = r#"desktop-yours: noted {"signed_out":false,"open":["settings"]}"#;

/// Where the taskbar has neither a button nor an icon, at the left edge of
/// the screen and at the lower one.
const EMPTY_AT_THE_LEFT: (i32, i32) = (10, 480);
const EMPTY_BELOW: (i32, i32) = (800, 760);

/// How long the screen may take to show what opens, on a machine without
/// KVM.
const PATIENCE: Duration = Duration::from_secs(60);

/// How far apart two looks at a screen are that is to be at rest.
const BETWEEN_LOOKS: Duration = Duration::from_millis(700);

/// How many pixels a panel or a menu that opened changes at the least: about
/// a third of the taskbar's menu. A pointer and a button that lights change
/// fewer.
const OPENED: usize = 8_000;

/// How many pixels may differ on a screen at rest: a text cursor and the
/// clock.
const STIRS: usize = 1_500;

/// How long the other mode stays at the least, of the 15 seconds that the
/// card counts: what is left out is the time the host takes to see it.
const TRIED: Duration = Duration::from_secs(10);

const DISKS: &[Disk] = &[
    Disk { label: image::ROOT_LABEL, ..btrfs_disk(Bus::Virtio, 512, ROOT, root_checked) },
    Disk { fat: DESKTOP_YOURS_FILES, ..dukui_files_disk(64 * 1024, LABEL) },
];

/// The test.
pub const CASE: Case = Case {
    name: "desktop-yours",
    about: "what a person makes their own of the desktop (ADRs 1200 to 1206): at a console, with a window server built with the feature test-input, Super+R runs a script of alice's, the box adds it to the Super menu and the menu's search starts it; Settings, by Super+I, moves the taskbar to the left edge and puts it back, and the taskbar's menu at each edge opens its page; with the clipboard's history on Super+V pastes either of two copies and does not find one marked as a secret; another window server in the session does not start the startup app again; then alice signs in at the screen: the startup app runs once, the screen reader turned on in Settings runs readerd and off ends it, another mode in windowd.json is asked about and back after 15 seconds, on the screen and in the file, and after a sign-out and the next sign-in Settings, which was open, has its window again and the clipboard's history is empty",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "lockdep",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: MACHINE,
    script: at_a_console,
    disks: DISKS,
    second: Some(SecondBoot {
        cmdline: "lockdep reader-log",
        before: nothing_between,
        script: at_the_screen,
    }),
};

/// The files on the disk beside the programs and the script: each one's name
/// and what it holds.
fn files() -> [(&'static str, String); 6] {
    // What turns the graphical sign-in on, with no time after which the
    // screens turn off. With bob the sign-in screen has two tiles to choose
    // from, as `alice_in_front` expects; for alice alone it opens her panel.
    let mut graphical = format!("echo {BOB_PASSWORD} | user add bob || exit 1\n");
    graphical.push_str(&GRAPHICAL_LINES.join("\n"));
    graphical.push_str(
        "\nprintf \"screen-off = 0\\nsign-in-screen-off = 0\\n\" \
         >/system/settings/session.toml\n",
    );
    [
        ("files.sh", FILES.to_owned()),
        ("graphical.sh", graphical),
        ("wonderland.sh", WONDERLAND.to_owned()),
        ("at-start.sh", AT_START.to_owned()),
        ("copies.sh", COPIES.to_owned()),
        ("smaller.sh", SMALLER.to_owned()),
    ]
}

/// Makes the disk of test programs, which holds the scripts of this test.
pub fn make_disk(ctx: &Ctx, disk: &Disk, path: &Path) -> Result<(), String> {
    let folder = ctx.target.join("desktop-yours");
    std::fs::create_dir_all(&folder)
        .map_err(|err| format!("making {}: {err}", folder.display()))?;
    let mut extra = Vec::new();
    for (name, text) in files() {
        let file = folder.join(name);
        std::fs::write(&file, text).map_err(|err| format!("writing {}: {err}", file.display()))?;
        extra.push(file);
    }
    make_disk_with(ctx, disk, path, SCRIPT, &extra)
}

/// Waits until the script says that the part `over` is over, and fails at once
/// where it says that it gave up.
fn part(vm: &mut Vm, over: &str) -> Result<(), String> {
    match vm.expect_first(&[&format!("desktop-yours: {over}"), FAILED])? {
        0 => Ok(()),
        _ => Err(format!("the script gave up before it said `{over}`: {}", rest_of_line(vm)?)),
    }
}

/// How many pixels of `now` are not as in `before`: all of them on a screen
/// of another size.
fn changed(before: &Image, now: &Image) -> usize {
    if (before.width, before.height) != (now.width, now.height) {
        return now.width * now.height;
    }
    (0..now.height)
        .flat_map(|y| (0..now.width).map(move |x| (x, y)))
        .filter(|&(x, y)| before.pixel(x, y) != now.pixel(x, y))
        .count()
}

/// Waits until the screen stays as it is, and gives what it shows.
fn rests(vm: &mut Vm) -> Result<Image, String> {
    let until = Instant::now() + PATIENCE;
    let mut last = vm.screenshot()?;
    loop {
        std::thread::sleep(BETWEEN_LOOKS);
        let now = vm.screenshot()?;
        if changed(&last, &now) <= STIRS {
            return Ok(now);
        }
        if Instant::now() >= until {
            return Err("the screen does not come to rest".to_owned());
        }
        last = now;
    }
}

/// Does `ask`, which opens `what` over the screen, and waits until that shows
/// and is at rest: a panel has the keyboard as soon as it shows.
fn opens(
    vm: &mut Vm,
    what: &str,
    ask: impl FnOnce(&mut Vm) -> Result<(), String>,
) -> Result<(), String> {
    let before = rests(vm)?;
    ask(vm)?;
    shown(vm, what, |now| changed(&before, now) >= OPENED)?;
    rests(vm).map(drop)
}

/// Opens the menu of the taskbar where it is empty, at `at`, and chooses
/// "Taskbar settings", the last line but one.
fn taskbar_settings(vm: &mut Vm, at: (i32, i32)) -> Result<(), String> {
    opens(vm, "the taskbar's menu", |vm| {
        point(vm, at)?;
        press_right(vm)
    })?;
    vm.press(&["end", "up", "ret"])
}

fn at_a_console(vm: &mut Vm, case: &Case) -> Result<(), String> {
    owner_signs_in(vm, case)?;
    vm.expect_anywhere(&format!("spark: mounted the FAT filesystem of vdb at {VOLUME}"))?;
    answer_prompt(vm, "$", &format!("clear; sh {VOLUME}/files.sh; echo \"files $?\""))?;
    vm.expect_screen(&["files 0"])?;
    unlock(vm)?;
    answer_prompt(
        vm,
        "$",
        &format!(
            "clear; elevate sh {VOLUME}/graphical.sh; echo \"graphical $?\"; \
             elevate service check sessiond consoled; echo \"check $?\""
        ),
    )?;
    vm.expect_screen(&["graphical 0", "check 0"])?;

    // desktopd tells a window server that started again from a sign-in by
    // the number of the session, which a console's shell has none of.
    answer_prompt(
        vm,
        "$",
        &format!(
            "clear; env WINDOWD_TEST_DESKTOPD=1 XDG_SESSION_ID=1 {VOLUME}/windowd \
             sh {VOLUME}/run.sh 2>~/windowd.said; echo \"desktop $?\""
        ),
    )?;
    part(vm, COMMAND_OF_HERS)?;
    part(vm, AT_THE_LEFT)?;
    taskbar_settings(vm, EMPTY_AT_THE_LEFT)?;
    part(vm, BACK)?;
    taskbar_settings(vm, EMPTY_BELOW)?;
    for said in [SETTINGS_OF_HERS, BOTH_COPIES, NO_SECRET, NO_SECOND_START, DONE] {
        part(vm, said)?;
    }
    vm.expect_screen(&["desktop 0"])?;

    // This desktop ended without a sign-out: without the note the next one
    // has nothing to ask about.
    answer_prompt(vm, "$", "clear; rm ~/.local/state/desktopd/session.json; echo \"gone $?\"")?;
    vm.expect_screen(&["gone 0"])?;
    powers_off(vm)
}

fn at_the_screen(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    let (alice, _) = alice_has_a_desktop(vm)?;
    // Once at the console, and once here.
    vm.expect_anywhere("alice: desktop-yours: starts 2")?;

    reader_on(vm)?;
    terminal(vm, alice)?;
    mode_goes_back(vm)?;
    pastes_a_copy(vm)?;
    vm.type_text("exit\n")?;
    vm.expect(SETTINGS_OPEN)?;
    reader_off(vm)?;

    opens(vm, "the Super menu", |vm| vm.press(&["meta_l"]))?;
    vm.type_text("sign out")?;
    rests(vm)?;
    vm.press(&["ret"])?;
    vm.expect(&format!("sessiond: session {alice} ended: "))?;
    signed_in_again(vm)
}

/// Turns the screen reader on in Settings. The window opens on the page used
/// last, which the first boot left at Accessibility: by the time it is at
/// rest the page has sessiond's answer, without which it has no box for the
/// reader.
fn reader_on(vm: &mut Vm) -> Result<(), String> {
    vm.press(&["meta_l-i"])?;
    vm.expect(SETTINGS_OPEN)?;
    rests(vm)?;
    vm.press(&["ctrl-f"])?;
    vm.type_text("read the screen aloud")?;
    rests(vm)?;
    vm.press(&["ret"])?;
    rests(vm)?;
    vm.press(&["spc"])?;
    // Two programs' lines, in either order.
    vm.expect_ahead("sessiond: the screen reader is turned on")?;
    vm.expect_ahead("readerd: speaking with ")
}

/// Turns it off: the box still has the keyboard in Settings, whose window is
/// the only one.
fn reader_off(vm: &mut Vm) -> Result<(), String> {
    rests(vm)?;
    vm.press(&["spc"])?;
    vm.expect_ahead("sessiond: the screen reader is turned off")?;
    vm.expect_ahead("spark: readerd (process ")
}

/// Another mode of the screen is tried, and goes back where nobody answers.
/// The terminal has the keyboard, and the screen reader is on.
fn mode_goes_back(vm: &mut Vm) -> Result<(), String> {
    let of_size = |size| move |image: &Image| (image.width, image.height) == size;
    vm.type_text("sh ~/smaller.sh\n")?;
    shown(vm, "a screen of 800 by 600", of_size((800, 600)))?;
    let from = Instant::now();
    shown(vm, "the screen of 1024 by 768 again", of_size((1024, 768)))?;
    if from.elapsed() < TRIED {
        return Err(format!("the mode went back after {} s", from.elapsed().as_secs()));
    }
    said(vm, "Keep these screens?")?;
    rests(vm)?;
    vm.type_text("logger the-mode-is-there $(grep -c 800x600 ~/.config/windowd.json)\n")?;
    vm.expect("alice: the-mode-is-there 0")
}

/// Starts the program that copies and is pasted to, in the terminal that has
/// the keyboard.
fn copies(vm: &mut Vm) -> Result<(), String> {
    vm.type_text("sh ~/copies.sh\n")?;
    vm.expect("alice: desktop-yours: copies are made")
}

/// Pastes the copy that is chosen in the clipboard's history, if there is
/// one.
fn pastes(vm: &mut Vm) -> Result<(), String> {
    opens(vm, "the clipboard's history", |vm| vm.press(&["meta_l-v"]))?;
    vm.press(&["ret"])
}

/// A copy is in the history, and Enter pastes it.
fn pastes_a_copy(vm: &mut Vm) -> Result<(), String> {
    copies(vm)?;
    vm.type_text("copy one\n")?;
    vm.expect("alice: desktop-yours: kept copy one")?;
    pastes(vm)?;
    vm.expect("alice: desktop-yours: kept first-copy")?;
    rests(vm)?;
    vm.type_text("quit\n")
}

/// Alice signs in again, once the sign-in screen is at rest: what was open
/// has its window, her startup app ran once more, and nothing is left of
/// what she copied.
fn signed_in_again(vm: &mut Vm) -> Result<(), String> {
    rests(vm)?;
    let from = vm.cursor;
    let (alice, _) = has_a_desktop(vm, alice_signs_in)?;
    let front = std::mem::replace(&mut vm.cursor, from);
    vm.expect(SETTINGS_OPEN)?;
    vm.cursor = vm.cursor.max(front);
    vm.expect_anywhere("alice: desktop-yours: starts 3")?;

    terminal(vm, alice)?;
    copies(vm)?;
    // Enter pastes nothing and Escape closes the panel: the first line that
    // the terminal's program has is the one that is typed.
    pastes(vm)?;
    vm.press(&["esc"])?;
    rests(vm)?;
    vm.type_text("nothing\n")?;
    vm.expect("alice: desktop-yours: kept ")?;
    let first = rest_of_line(vm)?;
    if first != "nothing" {
        return Err(format!("the history had `{first}` after the sign-out"));
    }
    vm.type_text("quit\n")?;
    vm.type_text("logger starts-in-all $(grep -c . ~/started)\n")?;
    vm.expect("alice: starts-in-all 3")?;
    powers_off(vm)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SETTINGS: &str =
        include_str!("../../../../../userspace/programs/settings/i18n/en-US/settings.ftl");
    const DESKTOPD: &str =
        include_str!("../../../../../userspace/programs/desktopd/i18n/en-US/desktopd.ftl");
    const TEST_WINDOW: &str =
        include_str!("../../../../../userspace/programs/dukui/dukui-test/src/window.rs");

    /// What the shell `script` prints, in a home folder of its own that is
    /// called by `name`, and what that home holds in `kept` after it.
    fn ran(name: &str, script: &str) -> (String, String) {
        let home =
            std::env::temp_dir().join(format!("desktop-yours-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        let mut sh = std::process::Command::new("sh");
        let ran = sh.args(["-c", script]).env("HOME", &home).output().expect("sh runs");
        let kept = std::fs::read_to_string(home.join("kept")).unwrap_or_default();
        std::fs::remove_dir_all(&home).unwrap();
        (String::from_utf8_lossy(&ran.stdout).into_owned(), kept)
    }

    #[test]
    fn the_scripts_are_shell() {
        let files = files().into_iter().chain([("run.sh", SCRIPT.to_owned())]);
        for (name, script) in files {
            let mut sh = std::process::Command::new("sh");
            let checked = sh.args(["-n", "-c", &script]).output().expect("sh runs");
            let wrong = String::from_utf8_lossy(&checked.stderr);
            assert!(checked.status.success(), "{name}: {wrong}");
        }
    }

    #[test]
    fn the_script_says_the_parts_in_the_order_the_host_waits_for_them() {
        let parts = [
            COMMAND_OF_HERS,
            AT_THE_LEFT,
            BACK,
            SETTINGS_OF_HERS,
            BOTH_COPIES,
            NO_SECRET,
            NO_SECOND_START,
            DONE,
        ];
        let places: Vec<_> =
            parts.iter().map(|part| SCRIPT.find(&format!("\nsays '{part}'\n")).unwrap()).collect();
        assert!(places.is_sorted(), "{places:?}");
        assert_eq!(SCRIPT.matches("\nsays '").count(), parts.len());
    }

    #[test]
    fn a_wait_ends_with_its_words_and_gives_up_by_the_name_the_host_knows() {
        let functions = SCRIPT.split_once("\n\n").unwrap().0;
        // The first three lines name the places of a machine under test.
        let functions = functions.splitn(4, '\n').nth(3).unwrap().replace(">$L", "");
        let start = "XDG_RUNTIME_DIR=$HOME\nD=$HOME\nW=/dev/null\n";
        // A clock of its own, which is a second later each time it is read.
        let clock = "date() { echo >>$HOME/clock; wc -l <$HOME/clock; }\nsleep() { :; }\n";
        let script = format!("{start}{functions}\n{clock}");
        let (said, _) = ran("waits", &format!("{script}waits true\nsays 'over'\n"));
        assert_eq!(said, "desktop-yours: over\n");
        let (said, _) = ran("gives-up", &format!("{script}waits false\nsays 'over'\n"));
        // Last, since the machine ends with it.
        assert!(said.ends_with(&format!("{FAILED}no false\n")), "{said}");
        assert!(!said.contains("over"), "{said}");
    }

    #[test]
    fn every_file_alice_gets_is_on_the_disk() {
        let there = files().map(|(name, _)| name);
        let named = FILES.split_once("for file in ").unwrap().1.split_once(';').unwrap().0;
        for name in named.split(' ') {
            assert!(there.contains(&name), "{name}");
        }
    }

    #[test]
    fn a_line_that_asks_for_a_copy_has_one_made_and_every_line_is_kept() {
        let asked = "copy one\ncopy two\ncopy three\nfirst-copy\nquit\nlate\n";
        let script = format!("logger() {{ :; }}\nprintf '{asked}' | (\n{COPIES})\n");
        let (copied, kept) = ran("copies", &script);
        assert_eq!(kept, "copy one\ncopy two\ncopy three\nfirst-copy\n");
        let copies = copied.split("\u{1b}\\").filter(|copy| !copy.is_empty());
        let copies: Vec<_> =
            copies.map(|copy| copy.strip_prefix("\u{1b}]52;c;").unwrap()).collect();
        let read: Vec<String> = copies
            .iter()
            .map(|copy| ran("base64", &format!("echo {copy} | base64 -d")).0)
            .collect();
        assert_eq!(read, ["first-copy\n", "second-copy\n", "third-copy\n"]);
    }

    #[test]
    fn the_scripts_and_the_host_name_things_as_the_programs_do() {
        for name in [
            "Taskbar",
            "Bottom",
            "Accessibility",
            "Put this page back as it was built",
            "Put back",
            "Undo",
            "Keep what you copy, to paste it again with Super+V",
        ] {
            let shown = |line: &str| line.split_once(" = ").is_some_and(|(_, words)| words == name);
            assert!(SCRIPT.contains(name) && SETTINGS.lines().any(shown), "{name}");
        }
        // The searches find words however they are capitalized.
        for words in ["screen edge", "keep what you copy", "read the screen aloud"] {
            assert!(SCRIPT.contains(&format!("goes '{words}'")), "{words}");
            assert!(SETTINGS.to_lowercase().contains(words), "{words}");
        }
        assert!(DESKTOPD.contains("add-to-menu = Add to Super menu"));
        assert!(TEST_WINDOW.contains("const SECRET: &str = \"dukui-test-secret\\n\";"));
        assert!(SCRIPT.contains("kept dukui-test-secret 0"));
    }

    #[test]
    fn a_screen_is_changed_by_each_pixel_that_differs_and_whole_by_another_size() {
        let picture = |size: &str, pixels: &[u8]| {
            let bytes = [format!("P6\n{size}\n255\n").as_bytes(), pixels].concat();
            Image::parse_ppm(&bytes).unwrap()
        };
        let before = picture("2 1", &[0, 0, 0, 9, 9, 9]);
        assert_eq!(changed(&before, &picture("2 1", &[0, 0, 0, 9, 9, 9])), 0);
        assert_eq!(changed(&before, &picture("2 1", &[0, 0, 1, 9, 9, 9])), 1);
        assert_eq!(changed(&before, &picture("1 1", &[0, 0, 0])), 1);
    }
}
