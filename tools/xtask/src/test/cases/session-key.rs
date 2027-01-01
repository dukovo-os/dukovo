// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A security key on the screens (ADR 0990): the lock screen, a prompt and
//! the sign-in each take it in the password's place, by the link under the
//! field. The key is the harness's ([`crate::security_key`]), plugged in by
//! usbredir. The first boot sets the machine up as session-prompts' does.
//!
//! Alice signs in with her password, gives the key a PIN at console 1 and
//! adds it to her account. Then her session's lock, the prompt of an
//! `elevate` in it, and, once root ended the session, her sign-in each open
//! with the key's PIN and a touch. At the prompt a wrong PIN comes first: the
//! field stays, and the right one is taken.
//!
//! Each screen is kept as a picture beside the test's own, for a person to
//! look at.

use virtual_key::Options;

use super::super::*;
use super::desktop_windows::CARD_AND_TABLET;
use super::security_keys::{PIN, WRONG_PIN, registered, touch};
use super::session_prompts::{alice_in_front, set_up_first};
use super::session_sign_in::{DISKS, opened, powers_off};
use super::session_switching::alice_at_console;
use crate::security_key::SecurityKey;

/// The test.
pub const CASE: Case = Case {
    name: "session-key",
    about: "a security key in the password's place on the screens (ADR 0990): by the link under the field, its PIN and a touch unlock alice's session, answer the prompt of an elevate in it after a wrong PIN was refused, and sign her in",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "lockdep",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: &[
        CARD_AND_TABLET[0],
        CARD_AND_TABLET[1],
        CARD_AND_TABLET[2],
        CARD_AND_TABLET[3],
        CARD_AND_TABLET[4],
        CARD_AND_TABLET[5],
        "-chardev",
        SECURITY_KEY_LINE,
        "-device",
        "usb-redir,chardev=securitykey,bus=xhci.0,port=2",
    ],
    script: set_up_first,
    disks: DISKS,
    second: Some(SecondBoot { cmdline: "lockdep", before: nothing_between, script: by_key }),
};

/// How long a page may take to be on the screen once sessiond says that it
/// shows it, or a key was pressed on it.
const SHOWS: Duration = Duration::from_secs(2);

/// Goes from the field of the password, past the arrow beside it, to the link
/// under it, and types `pin` in the field that the key's PIN then has. The
/// pictures' names start with `page`.
fn gives_the_pin(vm: &mut Vm, page: &str, pin: &str) -> Result<(), String> {
    std::thread::sleep(SHOWS);
    vm.keep_picture(&format!("{page}-password"))?;
    vm.press(&["tab", "tab", "ret"])?;
    std::thread::sleep(SHOWS);
    vm.keep_picture(&format!("{page}-pin"))?;
    vm.type_text(&format!("{pin}\n"))
}

/// Alice's session is in front at the graphical console again.
fn back_on_the_screens(vm: &mut Vm) -> Result<(), String> {
    vm.press(&["alt-f7"])?;
    std::thread::sleep(SHOWS);
    Ok(())
}

fn by_key(vm: &mut Vm, case: &Case) -> Result<(), String> {
    let key = SecurityKey::plug_in(&security_key_line(vm.dir(), case.name), Options::default())
        .map_err(|err| format!("the virtual security key: {err}"))?;
    let alice = alice_in_front(vm)?;
    vm.press(&["ctrl-alt-f1"])?;
    alice_at_console(vm)?;
    registered(vm, &key)?;

    unlocks(vm, &key, alice)?;
    answers_a_prompt(vm, &key, alice)?;
    signs_in(vm, &key, alice)?;
    powers_off(vm)
}

/// The key unlocks alice's session.
fn unlocks(vm: &mut Vm, key: &SecurityKey, alice: u64) -> Result<(), String> {
    back_on_the_screens(vm)?;
    vm.press(&["meta_l-l"])?;
    vm.expect(&format!("sessiond: the screens show the lock of session {alice}"))?;
    gives_the_pin(vm, "lock", PIN)?;
    touch(key)?;
    vm.expect(&format!("sessiond: session {alice} is unlocked"))
}

/// The key answers the prompt of an `elevate` of alice's session, whose first
/// program runs one once the file is there. A wrong PIN is one of the key's
/// eight tries, and is asked again.
fn answers_a_prompt(vm: &mut Vm, key: &SecurityKey, alice: u64) -> Result<(), String> {
    vm.press(&["ctrl-alt-f1"])?;
    alice_at_console(vm)?;
    answer_prompt(vm, "$", "clear; touch ~/ask-elevate; echo \"asked $?\"")?;
    vm.expect_screen(&["asked 0"])?;
    vm.press(&["alt-f7"])?;
    vm.expect(&format!("sessiond: the screens show the prompt of session {alice}"))?;
    gives_the_pin(vm, "prompt", WRONG_PIN)?;
    std::thread::sleep(WRONG_PIN_SHOWS);
    vm.keep_picture("prompt-wrong")?;
    vm.type_text(&format!("{PIN}\n"))?;
    touch(key)?;
    vm.expect(&format!(" of session {alice} answered"))?;
    vm.expect(&format!("sessiond: session {alice} is in front"))?;
    vm.press(&["ctrl-alt-f1"])?;
    alice_at_console(vm)?;
    answer_prompt(vm, "$", "clear; echo \"ran $(grep -c ran ~/elevated)\"")?;
    vm.expect_screen(&["ran 1"])
}

/// How long the key and authd may take to refuse a PIN.
const WRONG_PIN_SHOWS: Duration = Duration::from_secs(8);

/// Once root ended alice's session, the key signs her in again.
fn signs_in(vm: &mut Vm, key: &SecurityKey, alice: u64) -> Result<(), String> {
    unlock(vm)?;
    answer_prompt(vm, "$", &format!("clear; elevate session end {alice}; echo \"end $?\""))?;
    vm.expect_screen(&["end 0"])?;
    vm.expect(&format!("sessiond: session {alice} ended: forced"))?;
    back_on_the_screens(vm)?;
    vm.press(&["ret"])?;
    vm.expect("sessiond: the screens show the panel of alice")?;
    gives_the_pin(vm, "sign-in", PIN)?;
    // The key blinks: the panel says to touch it.
    key.wait_for_touch(Duration::from_secs(30))?;
    std::thread::sleep(SHOWS);
    vm.keep_picture("sign-in-touch")?;
    key.touch();
    let again = opened(vm, "alice")?;
    vm.expect(&format!("sessiond: session {again} is in front"))
}
