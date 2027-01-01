// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A security key and smart card in one USB device (ADRs 0988 to 0990),
//! which the test plugs in, pulls out and touches. The kernel finds both,
//! and security-key lists them and sets the key's PIN. Alice registers the
//! key, signs in at the console with its PIN and a touch, and elevates with
//! it; a wrong PIN is refused. With the key out her password still works,
//! and a request for the key waits until Esc. The card, once unlocked,
//! gives its SSH key to the agent, signs her in to the machine itself and
//! passes pkcs11test. Over SSH the key is not asked and the card is not
//! unlocked. At the end the key is removed from her account.

use super::super::*;
use super::install_uefi::{PASSWORD, wait_for_screen};
use crate::security_key::SecurityKey;
use virtual_key::Options;
use std::sync::atomic::{AtomicU32, Ordering};

/// The words the script waits for on the screen, which the commands'
/// sources have: this one place follows them.
pub(super) mod words {
    /// security-key's lines, once the PIN is set.
    pub const PIN_SET: &str = "Security key (fido0): PIN set";
    pub const CARD_LOCKED: &str = "Smart card (card0): locked";
    /// What the sign-in's question for the password says beside it, and
    /// what elevate's says on a console's bottom line.
    pub const ENTER_FOR_KEY: &str = "Enter to use your security key";
    pub const TAB_FOR_KEY: &str = "Tab: use your security key";
    /// The question for a key's PIN, at a console and before the system
    /// runs.
    pub const KEY_PIN: &str = "Security key PIN";
    /// What a request says while no key is in.
    pub const PLUG_IN: &str = "Plug in your security key";
    pub const WRONG_PIN: &str = "That PIN is wrong";
    /// The SSH agent's comment for the card's key.
    pub const CARD_KEY: &str = "PIV slot 9a (card0)";
    /// The PKCS#11 module's test program, which takes the card's PIN.
    pub const PKCS11_TEST: &str = "/system/tests/posix/pkcs11test";
}

/// The security key's PIN, which the test sets, and one it does not have.
pub(super) const PIN: &str = "2468";
pub(super) const WRONG_PIN: &str = "1357";
/// The card's PIN, as the virtual card is made.
const CARD_PIN: &str = "123456";

pub const CASE: Case = Case {
    name: "security-keys",
    about: "a USB security key and smart card (ADRs 0988 to 0990): security-key lists them and sets the PIN, user key add registers the key, which signs in at the console and elevates with PIN and touch, a wrong PIN is refused, the password works with the key out, the card's key signs in over SSH and passes pkcs11test, and over SSH neither is usable",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "lockdep",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: &[
        "-chardev",
        SECURITY_KEY_LINE,
        "-device",
        "usb-redir,chardev=securitykey,bus=xhci.0,port=2",
    ],
    script: security_keys,
    disks: &[],
    second: None,
};

/// Answers the questions of what runs on the screen until it shows `done`:
/// each question, a line with a colon before the cursor, gets the answer of the
/// first of `answers` whose word it holds, in any case. The commands
/// decide the order in which they ask. A line that is `failed` followed by
/// a number other than that of `done` fails at once.
fn converse(
    vm: &mut Vm,
    answers: &[(&str, &str)],
    done: &str,
    failed: Option<&str>,
    seconds: u64,
) -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_secs(seconds);
    let mut answered = (0, String::new());
    loop {
        let screen = vm.screen()?;
        if screen.iter().any(|line| line.contains(done)) {
            return Ok(());
        }
        let shown: Vec<&str> =
            screen.iter().map(|line| line.trim()).filter(|line| !line.is_empty()).collect();
        if let Some(prefix) = failed
            && shown.iter().any(|line| exit_code(line, prefix).is_some())
        {
            return Err(format!("the command failed: {}", shown.join(" | ")));
        }
        // The prompt as `answer_prompt` reads it, and how far down it is: a
        // question already answered is not answered again.
        let (waits, last) = prompt_waits(&without_hint(&screen), ":");
        let question = (shown.len(), last.to_lowercase());
        if waits
            && question != answered
            && let Some((_, answer)) =
                answers.iter().find(|(word, _)| question.1.contains(&word.to_lowercase()))
        {
            vm.type_text(&format!("{answer}\n"))?;
            answered = question;
        }
        if Instant::now() >= deadline {
            return Err(format!("no \"{done}\"; the screen: {}", shown.join(" | ")));
        }
        std::thread::sleep(Duration::from_millis(300));
    }
}

/// The lines of `screen` without the hint that a password question has
/// beside it while a security key would answer as well.
fn without_hint(screen: &[String]) -> Vec<String> {
    let before = |line: &String| match line.split_once(words::TAB_FOR_KEY) {
        Some((question, _)) => question.to_string(),
        None => line.clone(),
    };
    screen.iter().map(before).collect()
}

/// The number that follows `prefix` at the start of `line`.
fn exit_code(line: &str, prefix: &str) -> Option<u32> {
    line.trim().strip_prefix(prefix)?.trim().parse().ok()
}

/// A mark that no command before this one printed, so that what is left of
/// an earlier one on the screen is not taken for this one's end.
fn mark() -> String {
    static STEPS: AtomicU32 = AtomicU32::new(0);
    format!("step {} ended ", STEPS.fetch_add(1, Ordering::Relaxed))
}

/// Runs `command` in alice's shell on a clear screen, answering its
/// questions from `answers`, and wants it to succeed.
pub(super) fn run_answering(
    vm: &mut Vm,
    command: &str,
    answers: &[(&str, &str)],
) -> Result<(), String> {
    let mark = mark();
    // The shell prints 40 for success, which the typed line does not hold.
    answer_prompt(vm, "$", &format!("clear; {command}; echo \"{mark}$((40 + $?))\""))?;
    converse(vm, answers, &format!("{mark}40"), Some(&mark), 180)
        .map_err(|err| format!("`{command}`: {err}"))
}

/// [`run_answering`] with the security key's PIN and alice's password.
fn run(vm: &mut Vm, command: &str) -> Result<(), String> {
    run_with(vm, command, PIN)
}

/// [`run`], with `pin` for the questions that want a PIN.
fn run_with(vm: &mut Vm, command: &str, pin: &str) -> Result<(), String> {
    // The PIN's second asking may not name it: "The same again:".
    run_answering(vm, command, &[("pin", pin), ("again", pin), ("assword", PASSWORD)])
}

/// Runs `command`, which prints what the screen is then checked for.
fn shows(vm: &mut Vm, command: &str, shown: &[&str]) -> Result<(), String> {
    answer_prompt(vm, "$", &format!("clear; {command}"))?;
    vm.expect_screen(shown).map_err(|err| format!("`{command}`: {err}"))
}

/// Starts `command`, which asks something, on a screen that shows nothing
/// of an earlier question, and gives the mark of its end.
fn asks(vm: &mut Vm, command: &str) -> Result<String, String> {
    answer_prompt(vm, "$", "clear")?;
    vm.expect_screen_without(words::TAB_FOR_KEY)?;
    vm.expect_screen_without("assword")?;
    let mark = mark();
    answer_prompt(vm, "$", &format!("{command}; echo \"{mark}$((40 + $?))\""))?;
    Ok(mark)
}

/// Waits for the command of `mark` to have failed.
fn failed(vm: &mut Vm, mark: &str) -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let screen = vm.screen()?;
        match screen.iter().find_map(|line| exit_code(line, mark)) {
            Some(40) => return Err(format!("the command succeeded: {}", screen.join(" | "))),
            Some(_) => return Ok(()),
            None if Instant::now() >= deadline => {
                return Err(format!("the command did not end: {}", screen.join(" | ")));
            }
            None => std::thread::sleep(Duration::from_millis(300)),
        }
    }
}

/// The key comes in: the kernel's words, its files and lsusb's.
fn found(vm: &mut Vm) -> Result<(), String> {
    vm.expect_anywhere("a security key, /devices/keys/fido0")?;
    vm.expect_anywhere("a smart card reader, /devices/keys/card0")?;
    shows(
        vm,
        "echo /devices/keys/*; lsusb -d 1209:0001; lsusb -t | grep -o 'usb-[a-z]*' | sort",
        &["/devices/keys/card0 /devices/keys/fido0", "ID 1209:0001", "usb-ccid", "usb-fido"],
    )?;
    shows(vm, "security-key", &["Security key (fido0): ", words::CARD_LOCKED])
}

/// The key gets a PIN and is registered for alice's sign-in and elevate.
pub(super) fn registered(vm: &mut Vm, key: &SecurityKey) -> Result<(), String> {
    run(vm, "security-key pin fido0")?;
    shows(vm, "security-key list", &[words::PIN_SET])?;
    key.touch_when_it_blinks(true);
    run(vm, "user key add --security-key --label test-key --for sign-in,elevate")?;
    key.touch_when_it_blinks(false);
    shows(vm, "user key list", &["test-key"])
}

/// At elevate's question on the bottom line, goes to the key's PIN, and
/// gives `pin`.
fn give_the_pin(vm: &mut Vm, pin: &str) -> Result<(), String> {
    wait_for_screen(vm, words::TAB_FOR_KEY, 60)?;
    vm.press(&["tab"])?;
    wait_for_screen(vm, words::KEY_PIN, 60)?;
    vm.type_text(&format!("{pin}\n"))
}

/// Touches the key once it blinks.
pub(super) fn touch(key: &SecurityKey) -> Result<(), String> {
    key.wait_for_touch(Duration::from_secs(30))?;
    key.touch();
    Ok(())
}

/// Alice signs out and in again with the key, and elevates with it; a wrong
/// PIN is refused.
fn signs_in_and_elevates(vm: &mut Vm, key: &SecurityKey) -> Result<(), String> {
    answer_prompt(vm, "$", "clear; exit")?;
    answer_prompt_within(vm, "Name:", "alice", 120)?;
    wait_for_screen(vm, words::ENTER_FOR_KEY, 60)?;
    vm.type_text("\n")?;
    wait_for_screen(vm, words::KEY_PIN, 60)?;
    vm.type_text(&format!("{PIN}\n"))?;
    touch(key)?;
    vm.expect("authd: alice signed in on ")?;
    vm.expect_screen(&["$"])?;

    let mark = asks(vm, "elevate -k; elevate id -u")?;
    give_the_pin(vm, PIN)?;
    touch(key)?;
    vm.expect("authd: alice elevated on ")?;
    wait_for_screen(vm, &format!("{mark}40"), 60)?;

    // One wrong PIN of the key's eight, and the question given up.
    let mark = asks(vm, "elevate -k; elevate true")?;
    give_the_pin(vm, WRONG_PIN)?;
    wait_for_screen(vm, words::WRONG_PIN, 60)?;
    vm.press(&["esc"])?;
    failed(vm, &mark)
}

/// With the key out, the password works, and a request for the key waits
/// until Esc.
fn pulled_out(vm: &mut Vm, key: &SecurityKey) -> Result<(), String> {
    key.unplug();
    shows(
        vm,
        "while [ -e /devices/keys/fido0 ]; do sleep 0.2; done; echo \"gone $((6 * 7))\"",
        &["gone 42"],
    )?;
    run(vm, "elevate -k; elevate true")?;

    let mark = asks(vm, "elevate -k; elevate true")?;
    give_the_pin(vm, PIN)?;
    wait_for_screen(vm, words::PLUG_IN, 60)?;
    vm.press(&["esc"])?;
    failed(vm, &mark)?;

    key.plug_in_again();
    shows(
        vm,
        "until [ -e /devices/keys/card0 ] && [ -e /devices/keys/fido0 ]; do sleep 0.2; done; \
         echo \"back $((6 * 7))\"",
        &["back 42"],
    )
}

/// The card's key, unlocked: in the agent, over SSH to the machine itself
/// and through PKCS#11.
fn card(vm: &mut Vm) -> Result<(), String> {
    run_with(vm, "security-key unlock", CARD_PIN)?;
    // The key's line is longer than the screen is wide.
    shows(vm, "ssh-add -L | sed 's/.* PIV/PIV/'", &[words::CARD_KEY])?;
    run(vm, "elevate -k; elevate service sshd enable")?;
    run(
        vm,
        "mkdir -m 700 -p .ssh && ssh-add -L > .ssh/authorized_keys && \
         chmod 600 .ssh/authorized_keys",
    )?;
    shows(
        vm,
        "ssh -o StrictHostKeyChecking=no localhost 'echo over $((6 * 7))'",
        &["over 42"],
    )?;
    run_with(vm, &format!("{} {CARD_PIN}", words::PKCS11_TEST), CARD_PIN)
}

/// From a session over SSH, which the card's key opens, the card is not
/// unlocked and the security key is never made to blink.
fn over_ssh(vm: &mut Vm, key: &SecurityKey) -> Result<(), String> {
    answer_prompt(
        vm,
        "$",
        "clear; ssh -tt localhost 'security-key unlock && echo ssh-$((6 * 7))-open || \
         echo ssh-$((6 * 7))-refused'",
    )?;
    converse(vm, &[("pin", CARD_PIN)], "ssh-42-refused", None, 60)?;

    asks(vm, "ssh -tt localhost 'elevate -k; elevate true && echo ssh-$((6 * 7))-elevated'")?;
    wait_for_screen(vm, "assword", 60)?;
    // Enter would take the key if this question offered it.
    vm.type_text("\n")?;
    if key.wait_for_touch(Duration::from_secs(10)).is_ok() {
        return Err("the security key was asked for from a session over SSH".into());
    }
    vm.press(&["ctrl-c"])?;
    vm.expect_screen_without("ssh-42-elevated")
}

fn security_keys(vm: &mut Vm, case: &Case) -> Result<(), String> {
    let key = SecurityKey::plug_in(&security_key_line(vm.dir(), case.name), Options::default())
        .map_err(|err| format!("the virtual security key: {err}"))?;
    owner_signs_in(vm, case)?;
    found(vm)?;
    registered(vm, &key)?;
    signs_in_and_elevates(vm, &key)?;
    pulled_out(vm, &key)?;
    card(vm)?;
    over_ssh(vm, &key)?;
    run(vm, "user key remove 1")?;
    shows(vm, "echo \"keys $(user key list | grep -c test-key)\"", &["keys 0"])?;
    vm.press_power_button()?;
    vm.expect("spark: every service has stopped")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}
