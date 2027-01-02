// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Who has the connection between the shell and its terminal, and what either
//! makes of an other end that says too much, nothing or what it should not.

use std::io::{Read as _, Write as _};
use std::os::unix::net::UnixStream;
use std::process::Command;
use std::time::{Duration, Instant};

use laid_line::{ToShell, ToTerminal, Why};

use crate::LABEL;
use crate::shell::{SOON, Shell, Size};

#[test]
fn a_shell_that_exec_put_in_has_no_connection() {
    let mut shell = Shell::start();
    shell.types(&format!("exec {} --norc\r", env!("CARGO_BIN_EXE_nukesh")));
    shell.says(ToTerminal::Runs);
    let mut ended = false;
    let until = Instant::now() + SOON;
    while !ended {
        assert!(Instant::now() < until, "the connection stays open");
        shell.take_in(Duration::from_millis(50));
        ended = matches!(shell.terminal.read(&mut [0; 16]), Ok(0));
    }
}

#[test]
fn no_program_of_the_shell_s_has_the_connection() {
    // From the startup file on.
    let list = "ls -l /proc/self/fd /proc/self/environ";
    let mut shell = Shell::with(Size(24, 80), &format!("{list} > first; env > names"));
    shell.runs(&format!("{list} > second; (ls -l /proc/self/fd > third)"));
    for name in ["first", "second", "third"] {
        let listed = shell.file(name);
        assert!(listed.contains(" 1 -> "), "{listed}");
        assert!(!listed.contains("socket:"), "{listed}");
    }
    assert!(!shell.file("names").to_lowercase().contains("lines"), "{}", shell.file("names"));
    // Nor is its number in the way of the shell's redirections.
    shell.runs("exec 5>five && echo five >&5; exec 5>&-");
    assert_eq!(shell.file("five"), "five\n");
}

#[test]
fn a_program_in_the_shell_cannot_speak_for_it() {
    let mut shell = Shell::start();
    // By the number that the shell has it at, in the shell's own words and in
    // a child's, and by its name among the shell's files.
    let by_number = "for n in {3..30}; do echo '\"runs\"' >&$n; (echo '\"runs\"' >&$n); done";
    let by_name = "for f in /proc/$$/fd/*; do [ -S $f ] && echo found > socket; \
                   [ -S $f ] && echo '\"runs\"' > $f; done";
    shell.runs(&format!("{{ {by_number}; {by_name}; }} 2>/dev/null"));
    assert_eq!(shell.file("socket"), "found\n");
    shell.lay(1, "ls");
    shell.says(ToTerminal::Laid { number: 1 });
}

#[test]
fn a_terminal_that_sends_without_end_does_not_keep_the_keys_away() {
    let mut shell = Shell::start();
    let (prompt, from) = (0, String::new());
    let lay = ToShell::Lay { number: 1, prompt, text: "ls".into(), from };
    let many = laid_line::encode(&lay).repeat(100);
    shell.types("echo typed > made\r");
    let until = Instant::now() + SOON;
    while shell.file("made") != "typed\n" {
        assert!(Instant::now() < until, "the keys are not read");
        // What the shell does not take in time is cut anywhere, and ends the
        // connection.
        let _ = shell.terminal.write(&many);
        shell.take_in(Duration::ZERO);
    }
}

#[test]
fn what_is_no_message_ends_the_connection_and_not_the_shell() {
    let mut shell = Shell::start();
    shell.terminal.write_all(b"ls\n").unwrap();
    shell.pass(Duration::from_millis(100));
    assert!(matches!(shell.terminal.read(&mut [0; 16]), Ok(0)));
    shell.types("echo on > made\r");
    shell.until("the command", |shell| shell.file("made") == "on\n");
    shell.shows(&["ready>"]);
}

#[test]
fn a_terminal_that_ends_the_connection_does_not_end_the_shell() {
    let mut shell = Shell::start();
    let (other, _) = UnixStream::pair().unwrap();
    other.set_nonblocking(true).unwrap();
    drop(std::mem::replace(&mut shell.terminal, other));
    shell.types("echo on > made\r");
    shell.until("the command", |shell| shell.file("made") == "on\n");
    shell.shows(&["ready>"]);
}

#[test]
fn the_option_takes_a_connection_alone() {
    for (given, said) in [
        (&["--lines-from"][..], "--lines-from: option requires an argument"),
        (&["--lines-from", "a"], "--lines-from: a: not a number"),
        (&["--lines-from", "1"], "--lines-from: 1: "),
        (&["--lines-from", "77"], "--lines-from: 77: "),
    ] {
        let shell = Command::new(env!("CARGO_BIN_EXE_nukesh")).args(given).output().unwrap();
        let errors = String::from_utf8_lossy(&shell.stderr).into_owned();
        assert_eq!(shell.status.code(), Some(2), "{errors}");
        assert!(errors.contains(said), "{errors}");
    }
    // A file is none.
    let script = r#"exec 5</dev/null; exec "$0" --lines-from 5 -c true"#;
    let shell = Command::new("sh").args(["-c", script, env!("CARGO_BIN_EXE_nukesh")]).output();
    assert_eq!(shell.unwrap().status.code(), Some(2));
}

#[test]
fn one_line_waits_and_no_more() {
    let mut shell = Shell::start();
    for number in 1..=200 {
        shell.lay(number, "ls");
    }
    for number in 2..=200 {
        shell.says(ToTerminal::Refused { number, why: Why::Busy });
    }
    shell.says(ToTerminal::Laid { number: 1 });
    assert_eq!(shell.prompt(), ["ready> ls", LABEL]);
    shell.lay(201, "ls");
    shell.says(ToTerminal::Refused { number: 201, why: Why::Busy });
}

#[test]
fn a_line_for_the_prompt_before_is_not_put_at_the_next() {
    let mut shell = Shell::start();
    shell.runs("true");
    shell.prompted -= 1;
    shell.lay(1, "ls");
    shell.says(ToTerminal::Refused { number: 1, why: Why::Busy });
    assert_eq!(shell.prompt(), ["ready>"]);
}
