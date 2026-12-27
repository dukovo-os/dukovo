// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Managed accounts (ADRs 1110 to 1113). Alice, the owner, makes sam's
//! account managed by her with the balanced rules, through elevate, and
//! reads them with *user rules*; making sam an administrator is refused
//! with ACC-106, and once her pane is locked, reading the rules asks for her
//! password. She gives sam sign-in hours of tomorrow only: sam's
//! sign-in on the second console is refused after the right password,
//! saying when sam may sign in and ACC-109. Alice gives two minutes more,
//! typing her password at the console's prompt, as her pane is locked;
//! sam signs in, is told until when, is refused sam's own rules and the
//! asks, asks for 30 more minutes with *user ask time*, and installs a bundle of sam's own making, which stops to
//! wait for a manager's yes. Alice lists the asks and says yes to the app,
//! and sam's install then works. At the two minutes' end authd pauses
//! sam's programs, which run nothing typed, and alice's yes to the 30
//! minutes lets them go on where they were. The power button ends it.

use super::super::console_client::{ALICE_PASSWORD, elevated};
use super::super::*;

/// Sam's password.
const SAM_PASSWORD: &str = "white rabbit hole";

/// The weekday of tomorrow, in UTC, which the test machine keeps, as
/// `user rules --hours` names days.
fn tomorrow() -> &'static str {
    const DAYS: [&str; 7] = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];
    let seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    // 1970-01-01 was a Thursday, the fourth day from Monday.
    let days = seconds / 86_400;
    DAYS[usize::try_from((days + 1 + 3) % 7).unwrap_or(0)]
}

/// The test.
pub const CASE: Case = Case {
    name: "managed-accounts",
    about: "managed accounts (ADRs 1110 to 1113): alice makes sam's account managed with the balanced rules, and making it an administrator's is refused with ACC-106; out of hours, sam's sign-in is refused with ACC-109 after the right password; two minutes more, given with alice's password at the console's prompt, lets sam in; sam asks for time, and an install waits for a manager's yes, which lets it install; at their end sam's programs pause, and alice's yes to more time lets them go on",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "lockdep",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: &[],
    script: managed_accounts,
    disks: &[],
    second: None,
};

/// Signs sam in on the second console: refused with the words `refused`,
/// or, with none, signed in.
fn sam_signs_in(vm: &mut Vm, refused: Option<&[&str]>) -> Result<(), String> {
    vm.press(&["alt-f2"])?;
    answer_prompt(vm, "Name:", "sam")?;
    answer_prompt(vm, "Password:", SAM_PASSWORD)?;
    match refused {
        Some(words) => vm.expect_screen(words),
        None => vm.expect_anywhere("authd: sam signed in on pts/"),
    }
}

fn managed_accounts(vm: &mut Vm, case: &Case) -> Result<(), String> {
    owner_signs_in(vm, case)?;
    elevated(vm)?;

    // Alice makes sam's account, managed by her, with the balanced rules.
    answer_prompt(
        vm,
        "$",
        &format!(
            "clear; elevate sh -c 'echo {SAM_PASSWORD} | user add --managed --preset balanced \
             sam'; echo \"made $?\""
        ),
    )?;
    vm.expect_screen(&["Made sam", "sam has the balanced rules.", "made 0"])?;
    answer_prompt(vm, "$", "clear; user rules sam")?;
    vm.expect_screen(&[
        "sam is managed by alice, with the balanced rules.",
        "Installs:   ask",
        "Signs in:   at this machine",
        "may sign in at any time",
    ])?;
    answer_prompt(vm, "$", "clear; elevate user set --admin sam; echo \"set $?\"")?;
    vm.expect_screen(&["(ACC-106)", "set 1"])?;

    // Hours of tomorrow only: sam's sign-in is refused, after the right
    // password, saying when.
    answer_prompt(
        vm,
        "$",
        &format!("clear; user rules --hours '{} 10:00-11:00' sam; echo \"hours $?\"", tomorrow()),
    )?;
    vm.expect_screen(&["The rules of sam are changed: hours any time ->", "hours 0"])?;
    sam_signs_in(vm, Some(&["Sam may sign in from 10:00", "(ACC-109)."]))?;
    vm.expect_anywhere("authd: no session for sam: sam may sign in from 10:00")?;

    // Alice reads the rules with her password alone once her pane is locked.
    vm.press(&["alt-f1"])?;
    answer_prompt(vm, "$", "clear; elevate -k; user rules sam")?;
    answer_prompt(vm, "to unlock elevate in this pane:", ALICE_PASSWORD)?;
    vm.expect_screen(&["sam is managed by alice", "AI actions: ask"])?;

    // Two minutes more, which alice's locked pane asks her password for.
    answer_prompt(vm, "$", "clear; elevate -k; user rules --more 2 sam; echo \"more $?\"")?;
    answer_prompt(vm, "to unlock elevate in this pane:", ALICE_PASSWORD)?;
    vm.expect_screen(&["The rules of sam are changed: more time until", "more 0"])?;
    vm.expect_anywhere("authd: changed the rules of sam (1001): more time until")?;

    // Sam signs in, is told until when, asks for time and for an app.
    sam_signs_in(vm, None)?;
    vm.expect_screen(&["You may use this account until"])?;
    answer_prompt(vm, "$", "clear; user rules; echo \"rules $?\"; user asks; echo \"asks $?\"")?;
    vm.expect_screen(&[
        "only root and an account's managers read and change its rules",
        "rules 1",
        "only root and a manager read asks",
        "asks 1",
    ])?;
    answer_prompt(vm, "$", "clear; user ask time 30")?;
    vm.expect_screen(&["Sent."])?;
    answer_prompt(
        vm,
        "$",
        "clear; cd; bundle new org.example.notes notes > /dev/null; echo echo notes > \
         notes/bin/notes; chmod 755 notes/bin/notes; bundle pack notes -o notes.dkv > /dev/null; \
         bundle install --yes notes.dkv; echo \"installed $?\"",
    )?;
    vm.expect_screen(&["waits for a manager's yes: Sent.", "installed 1"])?;

    // Alice says yes to the app, and sam installs it.
    vm.press(&["alt-f1"])?;
    answer_prompt(vm, "$", "clear; user asks")?;
    vm.expect_screen(&["sam: 30 more minutes  (waiting)", "sam: notes 0.1.0 by"])?;
    answer_prompt(vm, "$", "clear; user answer 2 yes")?;
    vm.expect_screen(&["Said yes to ask 2."])?;
    vm.press(&["alt-f2"])?;
    answer_prompt(vm, "$", "clear; bundle install --yes notes.dkv > /dev/null; echo \"installed $?\"")?;
    vm.expect_screen(&["installed 0"])?;

    // At their end, sam's programs pause: what sam types runs only once
    // more time lets them go on.
    vm.expect_anywhere("authd: paused the programs of sam (1001): their hours are over")?;
    vm.type_text("clear; echo went-$((20+22))\n")?;
    std::thread::sleep(Duration::from_secs(5));
    if vm.screen()?.iter().any(|line| line.contains("went-42")) {
        return Err("sam's shell ran a command while sam's programs were paused".into());
    }
    vm.press(&["alt-f1"])?;
    answer_prompt(vm, "$", "clear; user answer 1 yes")?;
    vm.expect_screen(&["Said yes to ask 1."])?;
    vm.expect_anywhere("authd: let the programs of sam (1001) go on")?;
    vm.press(&["alt-f2"])?;
    vm.expect_screen(&["went-42"])?;

    let log = vm.log();
    for line in [
        "authd: made the account sam (1001), a managed account, managed by alice",
        "authd: sam (1001) asks for 30 more minutes: ask 1",
        "authd: sam (1001) asks to install notes 0.1.0: ask 2",
        "authd: alice said yes to ask 2 of account 1001",
    ] {
        if !log.contains(line) {
            return Err(format!("the log does not show \"{line}\""));
        }
    }

    vm.press_power_button()?;
    vm.expect("spark: every service has stopped")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}
