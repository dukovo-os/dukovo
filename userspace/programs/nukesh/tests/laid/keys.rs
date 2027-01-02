// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! No key runs a line that an app put there but an Enter that was meant for it,
//! and every other key does what the person expects of it.

use std::net::Shutdown;
use std::process::Command;
use std::time::{Duration, Instant};

use laid_line::{ToTerminal, Why};

use crate::LABEL;
use crate::shell::{PROMPT, QUIET, Shell, Size};

/// A line that leaves a file `made` if it runs.
const LINE: &str = "echo ran > made";

/// The prompt with that line.
const SHOWN: [&str; 2] = ["ready> echo ran > made", LABEL];

/// How long apart the keys are of somebody who types fast or holds one.
const NEXT_KEY: Duration = Duration::from_millis(30);

/// Sends the shell the signal `name`.
fn signal(shell: &Shell, name: &str) {
    let number = shell.child.id().to_string();
    assert!(Command::new("kill").args([name, &number]).status().unwrap().success());
}

/// Types each of `keys` by itself.
fn types_one_by_one(shell: &mut Shell, keys: &str) {
    for key in keys.chars() {
        shell.types(key.encode_utf8(&mut [0; 4]));
        shell.pass(NEXT_KEY);
    }
}

#[test]
fn neither_a_held_enter_nor_one_meant_for_the_empty_prompt_runs_a_line() {
    let mut shell = Shell::start();
    // Held since before the line came.
    for _ in 0..10 {
        shell.types("\r");
        shell.pass(Duration::from_millis(30));
    }
    shell.lay(1, "echo ran > made");
    for _ in 0..50 {
        shell.types("\r");
        shell.pass(Duration::from_millis(30));
    }
    assert!(shell.said.is_empty(), "{:?}", shell.said);
    assert_eq!(shell.prompt(), ["ready> echo ran > made", LABEL]);
    let released = Instant::now();
    shell.says(ToTerminal::Laid { number: 1 });
    assert!(released.elapsed() >= QUIET - Duration::from_millis(50));
    assert_eq!(shell.file("made"), "");
    shell.types("\r");
    shell.says(ToTerminal::Runs);
    shell.waits();
    assert_eq!(shell.file("made"), "ran\n");
}

#[test]
fn who_types_wins() {
    let mut shell = Shell::start();
    // Each key does what it does at the empty prompt.
    for (number, key, left) in [(1, "x", "x"), (2, "\u{1b}[200~ab\u{1b}[201~", "ab"), (3, "é", "é")]
    {
        shell.lay(number, "echo ran > made");
        shell.shows(&["ready> echo ran > made", LABEL]);
        shell.types(key);
        shell.says(ToTerminal::Refused { number, why: Why::Busy });
        shell.shows(&[&format!("{PROMPT}{left}")]);
        shell.types("\x15");
        shell.shows(&["ready>"]);
    }
    // The command before, as Up gives it.
    shell.runs("true");
    shell.lay(4, "echo ran > made");
    shell.shows(&["ready> echo ran > made", LABEL]);
    shell.types("\x1b[A");
    shell.says(ToTerminal::Refused { number: 4, why: Why::Busy });
    shell.shows(&["ready> true"]);
    shell.types("\x03");
    shell.shows(&["ready>"]);

    shell.lay(5, "echo ran > made");
    shell.shows(&["ready> echo ran > made", LABEL]);
    shell.types("\x03");
    shell.says(ToTerminal::Refused { number: 5, why: Why::Busy });
    shell.shows(&["ready>"]);
    assert_eq!(shell.file("made"), "");
}

#[test]
fn a_line_that_is_there_goes_away_with_its_label() {
    let mut shell = Shell::start();
    for (number, keys) in [(1, "\x03"), (2, "\x15"), (3, "\x7f\x7f")] {
        shell.lay(number, "ls");
        shell.says(ToTerminal::Laid { number });
        shell.types(keys);
        shell.shows(&["ready>"]);
    }
    assert!(shell.said.is_empty(), "{:?}", shell.said);
    // None of them ran, so none is in the history.
    shell.runs("history > list");
    assert!(!shell.file("list").contains("ls"), "{}", shell.file("list"));
}

#[test]
fn a_line_that_the_person_changed_runs_as_it_is_then() {
    let mut shell = Shell::start();
    shell.lay(1, "echo one > made");
    shell.says(ToTerminal::Laid { number: 1 });
    shell.types("2");
    shell.shows(&["ready> echo one > made2", LABEL]);
    shell.types("\r");
    shell.says(ToTerminal::Runs);
    shell.waits();
    assert_eq!((shell.file("made2").as_str(), shell.file("made").as_str()), ("one\n", ""));
    shell.runs("history > list");
    assert!(shell.file("list").contains("echo one > made2"), "{}", shell.file("list"));
}

#[test]
fn a_held_enter_runs_no_line_in_either_mode_of_vi() {
    for mode in ["", "\x1b"] {
        let mut shell = Shell::with(Size(24, 80), "set -o vi");
        shell.types(mode);
        shell.pass(Duration::from_millis(100));
        shell.lay(1, LINE);
        shell.shows(&SHOWN);
        types_one_by_one(&mut shell, &"\r".repeat(20));
        assert_eq!(shell.prompt(), SHOWN, "{mode:?}");
        shell.says(ToTerminal::Laid { number: 1 });
        assert_eq!(shell.file("made"), "", "{mode:?}");
        shell.types("\r");
        shell.says(ToTerminal::Runs);
        shell.waits();
        assert_eq!(shell.file("made"), "ran\n", "{mode:?}");
    }
}

#[test]
fn undo_does_not_bring_back_a_line_that_a_key_took_away() {
    // Ctrl+Z is undo, Ctrl+G redo, and Enter is meant for the empty prompt.
    for keys in ["\x1a\r", "\x07\r", "\x1a\x07\r", "x\x1a\x1a\r", "x\x7f\x1a\x1a\x1a\r"] {
        let mut shell = Shell::start();
        shell.lay(1, LINE);
        shell.shows(&SHOWN);
        types_one_by_one(&mut shell, keys);
        shell.says(ToTerminal::Refused { number: 1, why: Why::Busy });
        shell.types("echo next > then\r");
        shell.until("the next command", |shell| shell.file("then") == "next\n");
        assert_eq!(shell.file("made"), "", "{keys:?}");
    }
}

#[test]
fn undo_brings_back_a_line_that_the_person_took_away_with_who_put_it_there() {
    let mut shell = Shell::start();
    shell.lay(1, LINE);
    shell.says(ToTerminal::Laid { number: 1 });
    shell.types("\x15");
    shell.shows(&["ready>"]);
    shell.types("\x1a");
    shell.shows(&SHOWN);
    // The same line typed is the person's own.
    shell.types("\x15");
    shell.shows(&["ready>"]);
    types_one_by_one(&mut shell, LINE);
    shell.shows(&SHOWN[..1]);
}

#[test]
fn a_command_that_the_shell_made_has_no_name_of_an_app_below_it() {
    let mut shell = Shell::start();
    shell.runs("git init -q . && echo one > one && git add one");
    shell.lay(1, LINE);
    shell.says(ToTerminal::Laid { number: 1 });
    // The sheet that Alt+C opens puts its command in the line's place.
    shell.types("\x1bc");
    shell.says(ToTerminal::Runs);
    shell.until("the sheet", |shell| shell.shown().concat().contains("Subject"));
    shell.types("Add one\r");
    shell.waits();
    shell.shows(&["ready> git commit -m 'Add one'"]);
}

#[test]
fn a_shell_that_was_stopped_finds_the_enter_that_came_meanwhile() {
    let mut shell = Shell::start();
    shell.lay(1, LINE);
    shell.shows(&SHOWN);
    signal(&shell, "-STOP");
    shell.types("\r");
    shell.pass(QUIET * 2);
    signal(&shell, "-CONT");
    shell.says(ToTerminal::Laid { number: 1 });
    assert_eq!(shell.file("made"), "");
}

#[test]
fn a_trap_that_runs_meanwhile_presses_no_enter() {
    // The editor ends its read for a trap, and goes on with the line.
    let mut shell = Shell::with(Size(24, 80), "trap 'echo >> trapped' USR1");
    shell.lay(1, LINE);
    shell.shows(&SHOWN);
    signal(&shell, "-USR1");
    shell.types("\r");
    shell.until("the trap", |shell| !shell.file("trapped").is_empty());
    shell.types("\r");
    shell.says(ToTerminal::Laid { number: 1 });
    assert_eq!(shell.file("made"), "");
    shell.types("\r");
    shell.until("the command", |shell| shell.file("made") == "ran\n");
}

#[test]
fn a_line_outlives_its_connection() {
    let mut shell = Shell::start();
    shell.lay(1, LINE);
    shell.shows(&SHOWN);
    shell.terminal.shutdown(Shutdown::Both).unwrap();
    shell.pass(NEXT_KEY);
    shell.types("\r");
    shell.pass(QUIET * 3 / 2);
    assert_eq!(shell.file("made"), "");
    shell.types("\r");
    shell.until("the command", |shell| shell.file("made") == "ran\n");
}

#[test]
fn a_paste_with_a_line_end_runs_nothing() {
    let mut shell = Shell::start();
    shell.lay(1, LINE);
    shell.says(ToTerminal::Laid { number: 1 });
    shell.types("\x1b[200~ab\r\x1b[201~");
    shell.until("the second line", |shell| shell.prompt().len() == 3);
    shell.pass(Duration::from_millis(100));
    assert_eq!((shell.file("made").as_str(), shell.file("madeab").as_str()), ("", ""));
}

#[test]
fn lines_typed_ahead_are_all_read_beside_the_connection() {
    let mut shell = Shell::start();
    shell.types("echo one > one\recho two > two\r");
    shell.until("the second line", |shell| shell.file("two") == "two\n");
    assert_eq!(shell.file("one"), "one\n");
}
