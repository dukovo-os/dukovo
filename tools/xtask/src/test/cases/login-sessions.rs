// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Login sessions (ADR 1121): every process has one, a number and a kind,
//! which authd gives the first process of each sign-in and its children
//! keep. Alice, the owner, signs in at the console. Her shell's status
//! file in /processes shows `login: NUMBER console`, and a program she
//! runs shows the same line. An `at` job shows a session of its own of
//! kind `job`. She turns sshd on, lets her own key in and signs in over
//! SSH to the machine: that session is of kind `ssh`, with a number of
//! its own, and *who* and *users* list the console's and the SSH one.
//! A program's `socket_peer` reports the login session of the process
//! at the other end: the SSH session's program, which connects to a
//! socket the console's program listens on, reads the console's, and the
//! listener reads the SSH session's. `new_login` and `signal_login` from
//! a program that is not authd are refused with not_permitted. Last,
//! display-test borrows the screens from consoled and lends them to a
//! second holder: RECALL takes them back, the borrower reads
//! EVENT_RECALLED and the lender is in front again; a holder that lent
//! nothing is refused RECALL, and one the secure key has not raised is
//! refused ATTENTION_PASS.

use super::super::*;

/// The test program that reports login sessions and the display layer.
const PROGRAM: &str = "/system/tests/posix/display-test";

/// Waits up to `seconds` for the file `file` to hold something.
fn wait_for(file: &str, seconds: u32) -> String {
    format!("for i in $(seq 1 {seconds}); do [ -s {file} ] && break; sleep 1; done")
}

/// The test.
pub const CASE: Case = Case {
    name: "login-sessions",
    about: "login sessions (ADR 1121): a console sign-in, an SSH sign-in and an at job each have a session of their own, of kind console, ssh and job, in /processes/N/status; who and users list the console's and the SSH one; a child keeps its parent's session; a program's socket_peer reports the session of the process at the other end; new_login and signal_login from a program that is not authd are refused; RECALL takes the front back from a borrower, which reads EVENT_RECALLED, and a holder that lent nothing is refused it, as is ATTENTION_PASS from a holder that is not raised",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "lockdep",
    cpus: 2,
    memory: "1G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    qemu: &[],
    script: login_sessions,
    disks: &[],
    second: None,
};

/// A login session as the screen shows it: its number and its kind.
type Login = (u64, String);

/// The login session that the line of the screen with `tag` shows after
/// `login: `, waiting up to 30 seconds for the line: the typed command
/// carries the tag too, but never a `login: ` with a space after it.
fn login_shown(vm: &mut Vm, tag: &str) -> Result<Login, String> {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let screen = vm.screen()?;
        let shown = screen
            .iter()
            .filter(|line| line.contains(&format!("{tag} ")))
            .find_map(|line| line.split_once("login: ").map(|(_, rest)| (line, rest)));
        if let Some((line, rest)) = shown {
            let mut words = rest.split_whitespace();
            let number = words.next().and_then(|word| word.parse().ok());
            return match (number, words.next()) {
                (Some(number), Some(kind)) => Ok((number, kind.to_string())),
                _ => Err(format!("`{tag}`: the line `{}` has no login session", line.trim())),
            };
        }
        if Instant::now() >= deadline {
            return Err(format!("no line `{tag} ... login: NUMBER KIND` on the screen"));
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

/// Fails unless `shown` is a session of kind `kind` with a number.
fn is_kind(what: &str, shown: &Login, kind: &str) -> Result<(), String> {
    if shown.0 == 0 || shown.1 != kind {
        return Err(format!(
            "{what} is in login session {} {}, not one of kind {kind}",
            shown.0, shown.1
        ));
    }
    Ok(())
}

/// Fails unless `one` and `other` are two sessions.
fn are_apart(one: (&str, &Login), other: (&str, &Login)) -> Result<(), String> {
    if one.1.0 == other.1.0 {
        return Err(format!("{} and {} share login session {}", one.0, other.0, one.1.0));
    }
    Ok(())
}

/// Types `command` at alice's prompt, waits for it to end, and returns
/// when the prompt is back: for commands that wait for a job or a
/// sign-in, which a screen check alone does not wait as long for.
fn run_long(vm: &mut Vm, command: &str, seconds: u64) -> Result<(), String> {
    answer_prompt(vm, "$", command)?;
    answer_prompt_within(vm, "$", "", seconds)
}

fn login_sessions(vm: &mut Vm, case: &Case) -> Result<(), String> {
    owner_signs_in(vm, case)?;
    vm.expect_anywhere("timerd: keeping time")?;

    // The console's sign-in, and what a program she runs inherits.
    answer_prompt(vm, "$", "clear; echo \"console-shell $(grep '^login:' /processes/$$/status)\"")?;
    let console = login_shown(vm, "console-shell")?;
    is_kind("alice's console shell", &console, "console")?;
    answer_prompt(
        vm,
        "$",
        &format!("clear; echo \"console-child $({PROGRAM} own-login | grep '^own login:')\""),
    )?;
    let child = login_shown(vm, "console-child")?;
    if child != console {
        return Err(format!("a program of the console's shell is in {child:?}, not {console:?}"));
    }

    // A job of hers has a session of its own.
    answer_prompt(
        vm,
        "$",
        &format!(
            "clear; echo '{PROGRAM} own-login > ~/job.out' | at now + 1 minute; echo \"queued $(atq | wc -l)\""
        ),
    )?;
    vm.expect_screen(&["job 1 at ", "queued 1"])?;
    run_long(
        vm,
        &format!(
            "clear; {}; echo \"job-own $(grep '^own login:' ~/job.out)\"",
            wait_for("~/job.out", 100)
        ),
        130,
    )?;
    let job = login_shown(vm, "job-own")?;
    is_kind("alice's at job", &job, "job")?;
    are_apart(("the console", &console), ("the job", &job))?;

    // Her key lets her in over SSH, to the loopback.
    unlock(vm)?;
    answer_prompt(vm, "$", "clear; elevate service sshd enable; echo \"enable $?\"")?;
    vm.expect_screen(&["sshd is running, and starts at each boot.", "enable 0"])?;
    answer_prompt(
        vm,
        "$",
        "clear; mkdir -p ~/.ssh; chmod 700 ~/.ssh; ssh-keygen -q -t ed25519 -N '' -f ~/.ssh/id_ed25519; \
         cp ~/.ssh/id_ed25519.pub ~/.ssh/authorized_keys; chmod 600 ~/.ssh/authorized_keys; echo \"keyed $?\"",
    )?;
    vm.expect_screen(&["keyed 0"])?;

    // A program of the console listens; the SSH session's program says
    // its own session, connects, and says whose it found.
    answer_prompt(
        vm,
        "$",
        &format!(
            "clear; rm -f ~/peer.sock ~/listen.out ~/ssh.out; {PROGRAM} peer-listen /users/alice/peer.sock > ~/listen.out &"
        ),
    )?;
    run_long(
        vm,
        "clear; for i in $(seq 1 20); do [ -e ~/peer.sock ] && break; sleep 1; done; [ -e ~/peer.sock ]; echo \"bound $?\"",
        60,
    )?;
    vm.expect_screen(&["bound 0"])?;
    // -tt gives the session a terminal, as who lists sessions by.
    let remote = format!(
        "{PROGRAM} own-login > ~/ssh.out; {PROGRAM} peer-connect /users/alice/peer.sock >> ~/ssh.out; sleep 150"
    );
    answer_prompt(
        vm,
        "$",
        &format!(
            "clear; ssh -tt -o StrictHostKeyChecking=accept-new -o UserKnownHostsFile=/users/alice/known_hosts \
             -o BatchMode=yes -o LogLevel=ERROR alice@127.0.0.1 '{remote}' < /dev/null > /dev/null 2>&1 &"
        ),
    )?;
    // Each program writes more than the line it is read for, as
    // display-test ends with its own word: lines are found by what they
    // begin with.
    run_long(
        vm,
        "clear; for i in $(seq 1 120); do [ $(cat ~/listen.out ~/ssh.out | grep -c '^peer login:') = 2 ] \
         && break; sleep 1; done 2>/dev/null; \
         [ $(cat ~/listen.out ~/ssh.out | grep -c '^peer login:') = 2 ]; echo \"seen $?\"",
        150,
    )?;
    vm.expect_screen(&["seen 0"])?;
    answer_prompt(
        vm,
        "$",
        "clear; echo \"ssh-own $(grep '^own login:' ~/ssh.out)\"; \
         echo \"ssh-sees $(grep '^peer login:' ~/ssh.out)\"; \
         echo \"console-sees $(grep '^peer login:' ~/listen.out)\"",
    )?;
    let ssh = login_shown(vm, "ssh-own")?;
    is_kind("the SSH session's program", &ssh, "ssh")?;
    are_apart(("the console", &console), ("the SSH session", &ssh))?;
    are_apart(("the job", &job), ("the SSH session", &ssh))?;
    // Each end reports the other's session, as it was at the connect.
    let sees = login_shown(vm, "ssh-sees")?;
    if sees != console {
        return Err(format!(
            "socket_peer of the connector reports {sees:?}, not the console's {console:?}"
        ));
    }
    let listener_sees = login_shown(vm, "console-sees")?;
    if listener_sees != ssh {
        return Err(format!(
            "socket_peer of the listener reports {listener_sees:?}, not the SSH session's {ssh:?}"
        ));
    }

    // who and users list the console's session and the SSH one.
    answer_prompt(vm, "$", "clear; echo \"who $(who | wc -l)\"; echo \"users $(users)\"; who")?;
    vm.expect_screen(&["who 2", "users alice alice"])?;

    // Only authd names a login session.
    answer_prompt(vm, "$", &format!("clear; {PROGRAM} new-login"))?;
    vm.expect_screen(&["new_login: refused: not_permitted", "display-test: passed"])?;
    answer_prompt(vm, "$", &format!("clear; {PROGRAM} signal-login"))?;
    vm.expect_screen(&["signal_login: refused: not_permitted", "display-test: passed"])?;

    // RECALL and ATTENTION_PASS on the display layer, as the administrator
    // who may open it.
    unlock(vm)?;
    run_long(vm, &format!("clear; elevate {PROGRAM} recall; echo \"recall $?\""), 180)?;
    vm.expect_screen(&[
        "RECALL and ATTENTION_PASS refused as they are to holders that may not",
        "the lender recalled the front: the borrower read EVENT_RECALLED",
        "the front is the lender's again, and back with consoled",
        "display-test: passed",
        "recall 0",
    ])?;

    vm.press_power_button()?;
    vm.expect("spark: every service has stopped")?;
    vm.expect_exit(QEMU_EXIT_POWER_OFF)
}
