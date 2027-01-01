// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An encrypted disk that a security key opens (ADR 0990). The install
//! stick installs Dukovo encrypted. Its first start asks for the
//! passphrase, and the system then adds the security key with encrypt
//! security-key add. The next start, with the key in, asks for its PIN on
//! the serial console and the screen and wants a touch. A start with the
//! key out asks for the passphrase, and one where the key is put in while
//! the passphrase is asked turns to the key's PIN.

use super::super::*;
use super::encrypted_root::{
    PASSPHRASE, PROMPT, install_with, open_at_start, power_off, restart, sign_in, target,
};
use super::install_uefi::PASSWORD;
use super::security_keys::{run_answering, words};
use crate::security_key::SecurityKey;
use virtual_key::Options;

/// The key's PIN, which it has before it is first plugged in.
const PIN: &str = "2468";

pub const CASE: Case = Case {
    name: "encrypted-key",
    about: "an encrypted disk that a security key opens (ADR 0990): the system adds the key, the next start asks for its PIN and a touch on the serial console and the screen, a start with the key out asks for the passphrase, and the key put in meanwhile is offered",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    // The live menu entry has its own flags before these.
    cmdline: "",
    cpus: 2,
    memory: "1G",
    reboot: true,
    image: TestImage::Live,
    cpu_model: None,
    // The key's own controller, as the start from the disk has no stick's.
    // The stick's boot has it too, with nothing plugged into it.
    qemu: &[
        KEEPS_DISK,
        "-chardev",
        SECURITY_KEY_LINE,
        "-device",
        "qemu-xhci,id=keys",
        "-device",
        "usb-redir,chardev=securitykey,bus=keys.0,port=2",
    ],
    script: install,
    disks: &[target("")],
    second: Some(SecondBoot { cmdline: "", before: super::install_uefi::nothing, script: opened }),
};

/// The first boot, from the stick.
fn install(vm: &mut Vm, _case: &Case) -> Result<(), String> {
    install_with(vm, "encrypted-rescue.json", "vda", &["vda4 is encrypted"])
}

/// The running system adds the key to the disk, with the passphrase that
/// opens it.
fn add_the_key(vm: &mut Vm, key: &SecurityKey) -> Result<(), String> {
    key.touch_when_it_blinks(true);
    let answers = [("pin", PIN), ("passphrase", PASSPHRASE), ("assword", PASSWORD)];
    run_answering(vm, "elevate -v && elevate encrypt security-key add", &answers)?;
    key.touch_when_it_blinks(false);
    answer_prompt(vm, "$", "clear; elevate encrypt status")?;
    vm.expect_screen(&["Security key: number 1, added "])
}

/// Waits for the start's question for the key's PIN, keeps the screen's
/// picture of it as `picture`, and opens the disk with the PIN and a touch.
fn open_with_the_key(vm: &mut Vm, key: &SecurityKey, picture: &str) -> Result<(), String> {
    vm.expect(words::KEY_PIN)?;
    // The screen draws the question after the serial console has it.
    std::thread::sleep(Duration::from_secs(3));
    vm.keep_picture(picture)?;
    vm.send(&format!("{PIN}\r"))?;
    key.wait_for_touch(Duration::from_secs(60))?;
    key.touch();
    vm.expect("Unlocked ")?;
    vm.expect("spark: /system is Dukovo's root on ")?;
    sign_in(vm)
}

/// The second boot, from the installed disk, and the starts after it.
fn opened(vm: &mut Vm, case: &Case) -> Result<(), String> {
    let options = Options { pin: Some(PIN), ..Options::default() };
    let key = SecurityKey::plug_in(&security_key_line(vm.dir(), case.name), options)
        .map_err(|err| format!("the virtual security key: {err}"))?;
    open_at_start(vm)?;
    sign_in(vm)?;
    add_the_key(vm, &key)?;

    // With the key in.
    restart(vm)?;
    open_with_the_key(vm, &key, "asks")?;

    // Without it: the passphrase.
    restart(vm)?;
    key.unplug();
    open_at_start(vm)?;
    sign_in(vm)?;

    // Put in while the passphrase is asked.
    restart(vm)?;
    vm.expect(PROMPT)?;
    key.plug_in_again();
    open_with_the_key(vm, &key, "plugged-in")?;
    power_off(vm)
}
