// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The graphical sign-in (ADRs 1120 to 1125): sessiond(8) draws the
//! sign-in, lock and secure screens on the graphical console 7 that
//! consoled(8) lends it, and authd(8) opens a screen session for each
//! person who signs in there.
//!
//! The first boot is a Desktop edition's setup: alice, the owner, makes
//! bob's account, copies the release's service files for sessiond and
//! consoled to the machine's settings with sessiond turned on and
//! consoled started with `--graphical 7` (what the installer does), and
//! sets each person's windowd.json with a short `session.lock_after`
//! and a first program for the screen session that asks sessiond for
//! what a file in their home says (`lock`, `switch` or `sign-out`), as
//! no program types in a screen session. The machine's session.toml
//! sets the idle times. Both settings take effect at the next boot,
//! which is the second, on the same Btrfs root disk.
//!
//! The screens are pixels, so the test follows what sessiond and authd
//! write to the system log, and what a text console shows. The second
//! boot starts at the sign-in screen, which turns its screens off when
//! no key is pressed, and a key turns them on. Alice picks her tile and
//! types a wrong password, which authd says, and waits out; the right
//! one opens her session and puts it in front. Super+L locks it and her
//! password unlocks it. With no key pressed her screens turn off, and
//! the session locks after her `lock_after`; a key turns the screens on
//! to the lock screen, which her password unlocks. At console 1, which
//! Ctrl+Alt+F1 shows, bob signs in, and typing there more slowly than
//! her `lock_after` does not keep her desktop unlocked: it locks
//! meanwhile, and Alt+F7 shows the lock screen again. Bob's `session
//! lock` is refused, as he is in no screen session.
//!
//! Not checked here: what the sign-in screens draw, which only their
//! pixels say, and the window-test program as a person's first
//! program: it takes its steps from the host's pixel comparison, which
//! sessiond's screens do not give it.

use super::super::*;
use super::desktop_windows::CARD_AND_TABLET;
use super::session_prompts::people_in_front;

/// Dukovo's root on a copy of the test image, which keeps the accounts
/// and the settings the first boot made for the second.
pub(super) const DISKS: &[Disk] =
    &[Disk { label: image::ROOT_LABEL, ..btrfs_disk(Bus::Virtio, 512, ROOT, root_checked) }];

/// Alice's password, as `owner_signs_in` sets it, and bob's.
pub(super) const ALICE_PASSWORD: &str = "queen of hearts";
pub(super) const BOB_PASSWORD: &str = "white rabbit";

/// How long a person may leave the screen with no key before the session
/// locks, in seconds. It is more than the screens' own time, so that they
/// turn off first, and more than the 15 seconds sessiond waits for a
/// window server, so that a slow start does not lock the session before
/// the test's first key.
const LOCK_AFTER: u32 = 45;

/// The machine's session.toml(5) for this test: the screens turn off
/// after 30 seconds with a session in front, and after 25 at the
/// sign-in and lock screens.
const IDLE: &[&str] = &["screen-off = 30", "sign-in-screen-off = 25"];

/// The test.
pub const CASE: Case = Case {
    name: "session-sign-in",
    about: "the graphical sign-in (ADRs 1120 to 1125): a Desktop edition's sessiond and consoled --graphical 7 are set up, and the next boot starts at the sign-in screen, which turns its screens off after sign-in-screen-off and on at a key; a wrong password is said by authd and waited out, and the right one opens alice's screen session and puts it in front; Super+L locks it and her password unlocks it; with no key her screens turn off after screen-off and the session locks after lock_after, and a key shows the lock screen; at console 1 typing slower than lock_after does not keep the desktop unlocked, and Alt+F7 shows the lock screen; another person's session lock is refused",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "lockdep",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: CARD_AND_TABLET,
    script: set_up_first,
    disks: DISKS,
    second: Some(SecondBoot { cmdline: "lockdep", before: nothing_between, script: signs_in }),
};

/// The lines of the file a person's screen session runs first: it looks
/// for `ask-lock`, `ask-switch` or `ask-sign-out` in the person's home
/// once a second, removes it and asks sessiond what its name says; for
/// `ask-elevate` it runs `elevate`, whose password is asked on the
/// screens, to add a line to `elevated` in the home (session-prompts).
const ASK_LINES: &[&str] = &[
    "while sleep 1; do",
    "for verb in lock switch sign-out; do",
    "if [ -e $HOME/ask-$verb ]; then rm $HOME/ask-$verb; session $verb; fi",
    "done",
    "if [ -e $HOME/ask-elevate ]; then rm $HOME/ask-elevate; \
     elevate sh -c \"echo ran >> $HOME/elevated\"; fi",
    "done",
];

/// Where Spark reads the release's service files, and the machine's own
/// copies, which it keeps over the release's.
pub(super) const GRAPHICAL_LINES: &[&str] = &[
    "d=/system/resources/default-settings/spark/services",
    "s=/system/settings/spark/services",
    "mkdir -p $s",
    // consoled's file with the line the installer adds after `program`.
    "while read -r line; do printf \"%s\\n\" \"$line\"; case \"$line\" in \"program = \"*) \
     printf \"%s\\n\" \"arguments = [\\\"--graphical\\\", \\\"7\\\"]\";; esac; done \
     < $d/consoled.toml > $s/consoled.toml",
    // sessiond's file turned on: `service sessiond enable` would start it
    // now, with no graphical console to borrow yet.
    "while read -r line; do case \"$line\" in \"enabled = false\") line=\"enabled = true\";; esac; \
     printf \"%s\\n\" \"$line\"; done < $d/sessiond.toml > $s/sessiond.toml",
];

/// Types a script of `lines` into `file`, as the shell's `printf`, one
/// line at a time so that no typed command is long, and waits until the
/// file has them all. Each line is typed inside single quotes, so none
/// may hold one.
pub(super) fn write_script(vm: &mut Vm, file: &str, lines: &[&str]) -> Result<(), String> {
    if let Some(line) = lines.iter().find(|line| line.contains('\'')) {
        return Err(format!("{file}'s line has a single quote, which cannot be typed: {line}"));
    }
    answer_prompt(vm, "$", &format!("clear; rm -f {file}"))?;
    for line in lines {
        answer_prompt(vm, "$", &format!("printf '%s\\n' '{line}' >> {file}"))?;
    }
    answer_prompt(vm, "$", &format!("clear; echo \"lines $(wc -l < {file})\""))?;
    vm.expect_screen(&[&format!("lines {}", lines.len())])
}

/// Writes the files a person's screen session needs, at the person's
/// shell: the program it runs first, and the windowd.json(5) that names
/// it, sets `session.lock_after` and has the session go without the desktop,
/// whose tests are desktop-start and desktop-restart: the others look at the
/// screen and at what has the keyboard.
fn person_files(vm: &mut Vm, name: &str, lock_after: u32) -> Result<(), String> {
    answer_prompt(vm, "$", "clear; mkdir -p ~/.config")?;
    write_script(vm, "~/ask.sh", ASK_LINES)?;
    let settings = format!(
        r#"{{"at_sign_in": ["sh", "/users/{name}/ask.sh"], "session": {{"lock_after": {lock_after}, "shell": false}}}}"#
    );
    answer_prompt(vm, "$", &format!("clear; echo '{settings}' > ~/.config/windowd.json"))?;
    answer_prompt(vm, "$", "clear; echo \"settings $(wc -c < ~/.config/windowd.json)\"")?;
    vm.expect_screen(&[&format!("settings {}", settings.len() + 1)])
}

/// The first boot of the sign-in tests: alice, the owner, makes bob's
/// account and sets up sessiond, consoled and the two people's files
/// for the next boot, with the machine's `session_toml` lines and each
/// person's `lock_after`, and the machine powers off.
pub(super) fn set_up(
    vm: &mut Vm,
    case: &Case,
    lock_after: u32,
    session_toml: &[&str],
) -> Result<(), String> {
    prepare(vm, case, lock_after, session_toml)?;
    powers_off(vm)
}

/// The machine's power button turns it off, with every service stopped.
pub(super) fn powers_off(vm: &mut Vm) -> Result<(), String> {
    vm.press_power_button()?;
    vm.expect("spark: every service has stopped")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}

/// [`set_up`] up to the power button: it ends at alice's prompt at
/// console 1.
pub(super) fn prepare(
    vm: &mut Vm,
    case: &Case,
    lock_after: u32,
    session_toml: &[&str],
) -> Result<(), String> {
    owner_signs_in(vm, case)?;
    person_files(vm, "alice", lock_after)?;
    unlock(vm)?;
    answer_prompt(
        vm,
        "$",
        &format!("clear; elevate sh -c 'echo {BOB_PASSWORD} | user add bob'; echo \"added $?\""),
    )?;
    vm.expect_screen(&["Made bob", "added 0"])?;

    let mut lines: Vec<String> = GRAPHICAL_LINES.iter().map(|line| (*line).to_string()).collect();
    lines.push(": > /system/settings/session.toml".to_string());
    // The shell reads each line in double quotes; TOML's own are to be kept.
    lines.extend(session_toml.iter().map(|line| {
        format!("echo \"{}\" >> /system/settings/session.toml", line.replace('"', "\\\""))
    }));
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    write_script(vm, "~/graphical.sh", &lines)?;
    answer_prompt(
        vm,
        "$",
        "clear; elevate sh /users/alice/graphical.sh; echo \"graphical $?\"; \
         elevate service check sessiond consoled; echo \"check $?\"",
    )?;
    vm.expect_screen(&["graphical 0", "check 0"])?;

    // Bob's files, from his own shell on console 2.
    vm.press(&["alt-f2"])?;
    answer_prompt(vm, "Name:", "bob")?;
    answer_prompt(vm, "Password:", BOB_PASSWORD)?;
    person_files(vm, "bob", lock_after)?;
    vm.press(&["alt-f1"])?;
    Ok(())
}

fn set_up_first(vm: &mut Vm, case: &Case) -> Result<(), String> {
    set_up(vm, case, LOCK_AFTER, IDLE)
}

/// Waits for sessiond to say that `name`'s session opened, and gives its
/// number, the process number of the session's keeper. The line carries
/// the number before the name, so it is read from the log before the
/// place that the wait reached.
pub(super) fn opened(vm: &mut Vm, name: &str) -> Result<u64, String> {
    vm.expect(&format!(" of {name} opened"))?;
    let log = vm.log();
    let before = log.get(..vm.cursor).unwrap_or_default();
    let (_, number) = before
        .rsplit_once("sessiond: session ")
        .ok_or("sessiond's line about the session that opened has no number")?;
    number
        .split_whitespace()
        .next()
        .and_then(|word| word.parse().ok())
        .ok_or_else(|| format!("sessiond's line `session {number}` has no session number"))
}

fn signs_in(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    // The machine starts at the sign-in screen, with alice's and bob's
    // tiles, and turns its screens off when no key comes within
    // sign-in-screen-off; the key that turns them on does nothing else.
    people_in_front(vm)?;
    vm.expect("sessiond: idle turns the screens off")?;
    vm.press(&["esc"])?;
    vm.expect("sessiond: input turns the screens on")?;

    // Alice's tile is the first, as no one has signed in at the screen
    // yet and the tiles go by name. Her panel has the focus in its
    // password field.
    vm.press(&["ret"])?;
    vm.expect("sessiond: the screens show the panel of alice")?;
    vm.type_text("queen of spades\n")?;
    vm.expect("authd: a wrong password for ")?;
    vm.expect("); 1 in a row")?;
    // authd answers a wrong password 2 seconds after it checked it, and
    // the next try waits 2 seconds more: a key typed before that goes
    // nowhere.
    std::thread::sleep(Duration::from_secs(6));
    vm.type_text(&format!("{ALICE_PASSWORD}\n"))?;
    let alice = opened(vm, "alice")?;
    vm.expect(&format!("sessiond: session {alice} is in front"))?;
    vm.expect_anywhere(&format!("authd: alice signed in at the screen: session {alice},"))?;

    // Super+L: the window server asks sessiond to lock, and the lock
    // screen is up before the front comes back. Her password unlocks.
    vm.press(&["meta_l-l"])?;
    vm.expect(&format!("sessiond: session {alice} is locked"))?;
    vm.expect(&format!("sessiond: the screens show the lock of session {alice}"))?;
    vm.type_text(&format!("{ALICE_PASSWORD}\n"))?;
    vm.expect(&format!("sessiond: session {alice} is unlocked"))?;
    vm.expect(&format!("sessiond: session {alice} is in front"))?;

    // With no key, the screens turn off after screen-off, and the
    // session locks after lock_after, with the screens still off. A key
    // turns them on to the lock screen, which draws only then.
    vm.expect("sessiond: idle turns the screens off")?;
    vm.expect(&format!("sessiond: idle locks session {alice}"))?;
    vm.expect(&format!("sessiond: session {alice} is locked"))?;
    vm.press(&["esc"])?;
    vm.expect("sessiond: input turns the screens on")?;
    vm.expect(&format!("sessiond: the screens show the lock of session {alice}"))?;
    vm.type_text(&format!("{ALICE_PASSWORD}\n"))?;
    vm.expect(&format!("sessiond: session {alice} is unlocked"))?;

    typing_at_a_console(vm, alice)?;

    // Back from the console, the graphical console shows the lock screen
    // that the session locked behind, and her password unlocks it.
    vm.press(&["alt-f7"])?;
    vm.expect_screen_without("Name:")?;
    vm.type_text(&format!("{ALICE_PASSWORD}\n"))?;
    vm.expect(&format!("sessiond: session {alice} is unlocked"))?;

    powers_off(vm)
}

/// Ctrl+Alt+F1 shows console 1, where bob signs in, typing his name at
/// intervals shorter than lock_after. The session's lock clock runs from
/// when the graphical console left the front, and a key at a console
/// renews nothing: alice's session locks before the last key. Bob's
/// `session lock` is refused, as the program is in no screen session.
fn typing_at_a_console(vm: &mut Vm, alice: u64) -> Result<(), String> {
    vm.press(&["ctrl-alt-f1"])?;
    vm.expect_screen(&["Name:"])?;
    // Keys at 0, 15 and 30 seconds, each closer to the one before than
    // lock_after: were the clock renewed by them, the lock would not
    // come before 75 seconds. It comes at 45.
    for (letter, wait) in [("b", 15), ("o", 15), ("b", 20)] {
        vm.type_text(letter)?;
        std::thread::sleep(Duration::from_secs(wait));
    }
    if !vm.said(&format!("sessiond: idle locks session {alice}")) {
        return Err(format!("keys at console 1 kept alice's session {alice} from locking"));
    }
    vm.type_text("\n")?;
    answer_prompt(vm, "Password:", BOB_PASSWORD)?;
    answer_prompt(vm, "$", "clear; session; session lock")?;
    vm.expect_screen(&[
        "not a screen session",
        "only a program in a screen session may ask that of its session",
    ])?;
    vm.expect("sessiond: refused process ")?;
    answer_prompt(vm, "$", "exit")?;
    vm.expect_screen(&["Name:"])
}
