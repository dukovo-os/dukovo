// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A drive that BitLocker locked, opened by the person at the screen (ADRs
//! 1222 and 1223). The first boot sets the machine up as session-sign-in's
//! does, with idle locking and the screens' timeouts off; the second boot
//! is the test.
//!
//! Alice signs in at the screen and opens a terminal there. The stick of the
//! *bitlocker* test, an NTFS that BitLocker To Go encrypted, is plugged in:
//! volumed leaves it locked. Her *unlock*, without elevate, asks nothing in
//! the terminal: authd has a child of its own look at the stick, and the
//! trusted prompt opens over her session. She closes it, and the stick is
//! left as it was. The second time she types a wrong password first, is asked
//! again, and types the right one; the stick is mounted as hers, and its file
//! reads back. *label*, without elevate too, calls it something else, which
//! another child of authd's does, and it comes back at the place of its new
//! name. *eject* unmounts it in the same way.
//!
//! Her keyring kept the password. The stick is pulled out and plugged in
//! again, and *unlock* opens it with no prompt. Last, at console 1, the same
//! command is refused: that session is not the one at the screen.
//!
//! Not checked here, as the screens are pixels: what the prompt draws, which
//! the tests of session-screens do, and the recovery key, whose typing
//! sessiond's tests have.

use super::super::*;
use super::bitlocker::{BITLOCKER_DISKS, HELLO, PASSWORD, make};
use super::desktop_windows::CARD_AND_TABLET;
use super::session_prompts::{alice_in_front, terminal};
use super::session_sign_in::{DISKS, set_up};
use super::session_switching::alice_at_console;

/// The test.
pub const CASE: Case = Case {
    name: "atlas-unlock",
    about: "a BitLocker stick opened by the person at the screen (ADRs 1222, 1223): alice's unlock in a terminal of her screen session, without elevate, opens the trusted prompt over it; closed, it leaves the stick locked; a wrong password asks again, and the right one opens the stick, mounted as hers; label calls it something else and eject unmounts it, both without elevate; plugged in again, it opens with the key her keyring kept and no prompt; at a console the same command is refused",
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
    second: Some(SecondBoot { cmdline: "lockdep", before: nothing_between, script: unlocks }),
};

/// What the stick is called as Windows wrote it, and by alice.
const NAMES: (&str, &str) = ("SECRET", "OPENED");

fn set_up_first(vm: &mut Vm, case: &Case) -> Result<(), String> {
    // Zero is never, for lock_after and for both screens' times.
    set_up(vm, case, 0, &["screen-off = 0", "sign-in-screen-off = 0"])
}

fn unlocks(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    let stick = vm.dir().join("atlas-unlock-stick.img");
    make(&BITLOCKER_DISKS[0], &stick)?;
    vm.expect_anywhere("volumed: watching for volumes; ")?;
    let alice = alice_in_front(vm)?;
    terminal(vm, alice)?;
    vm.add_disk_file("stick-disk", &stick)?;
    plug(vm)?;

    // She closes the prompt.
    vm.type_text(&unlock_typed(1))?;
    vm.expect(&format!("sessiond: the screens show the prompt of session {alice}"))?;
    vm.press(&["esc"])?;
    vm.expect_ahead("alice: unlock 1 ended 1")?;
    vm.expect(&format!("sessiond: session {alice} is in front"))?;

    // The second time she mistypes, and then does not.
    vm.type_text(&unlock_typed(2))?;
    vm.expect(&format!("sessiond: the screens show the prompt of session {alice}"))?;
    vm.type_text("not the password\n")?;
    vm.expect(&format!(" of session {alice} answered"))?;
    // Her session was in front while authd tried the password, and has what
    // is typed before the prompt is drawn again.
    vm.expect(&format!("sessiond: the screens show the prompt of session {alice}"))?;
    vm.type_text(&format!("{PASSWORD}\n"))?;
    opened(vm, "with a key typed")?;
    vm.expect_ahead("alice: unlock 2 ended 0")?;
    vm.expect(&format!("sessiond: session {alice} is in front"))?;
    let (name, new) = NAMES;
    vm.type_text(&format!("logger \"it says $(cat /volumes/{name}/hello.txt)\"\n"))?;
    vm.expect(&format!("alice: it says {}", HELLO.trim_end()))?;

    // Its other name.
    vm.type_text(&format!(
        "label {name} {new}; logger \"label ended $?, $(cat /volumes/{new}/hello.txt)\"\n"
    ))?;
    vm.expect(&format!("alice: label ended 0, {}", HELLO.trim_end()))?;
    vm.type_text("logger \"kept $(keyring list | grep -c '^bitlocker ')\"\n")?;
    vm.expect("alice: kept 1")?;

    // Ejected and plugged in again, it needs no prompt.
    vm.type_text(&format!("eject {new}; logger \"eject ended $?\"\n"))?;
    vm.expect("alice: eject ended 0")?;
    vm.monitor("device_del stick")?;
    vm.expect("Disk: sdb is gone with its USB device")?;
    plug(vm)?;
    let before = vm.log().matches("show the prompt of session").count();
    vm.type_text(&unlock_typed(3))?;
    opened(vm, "with the key in their keyring")?;
    vm.expect_ahead("alice: unlock 3 ended 0")?;
    if vm.log().matches("show the prompt of session").count() != before {
        return Err("a prompt opened for a key that the keyring has".into());
    }

    // Not from a console, where another session is.
    vm.press(&["ctrl-alt-f1"])?;
    alice_at_console(vm)?;
    answer_prompt(vm, "$", &format!("clear; unlock {new}; echo \"ended $?\""))?;
    vm.expect_screen(&["only the person at the screen", "ended 1"])?;

    vm.press_power_button()?;
    vm.expect("spark: every service has stopped")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}

/// Plugs the stick in. It is locked.
fn plug(vm: &mut Vm) -> Result<(), String> {
    vm.plug_in("usb-storage,drive=stick-disk,bus=xhci.0,port=3,id=stick")?;
    vm.expect("volumed: sdb is a locked BitLocker volume; ")
}

/// What alice types to unlock it for the `n`th time. Its end is in the log.
fn unlock_typed(n: u32) -> String {
    format!("unlock {}; logger \"unlock {n} ended $?\"\n", NAMES.0)
}

/// authd has opened the stick, `how` it says, and volumed mounted it as
/// alice's.
fn opened(vm: &mut Vm, how: &str) -> Result<(), String> {
    vm.expect_ahead("Disk: sdb-unlocked: the BitLocker volume on sdb unlocked, AES 128, ")?;
    vm.expect_ahead(&format!("authd: alice unlocked the drive “{}” ({how})", NAMES.0))?;
    vm.expect_ahead("volumed: mounted the NTFS filesystem of sdb-unlocked at /volumes/")
}
