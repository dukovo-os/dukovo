// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Lines that an app puts at the prompt (ADR 1479), with the real shell on a
//! pseudo-terminal: the test is the terminal at its other end, with a screen
//! of its own, and the person who types there.

#![forbid(unsafe_code)]

mod connection;
mod keys;
mod shell;

use std::time::{Duration, Instant};

use laid_line::{LINE_MOST, ToTerminal, Why};
use sysapi::terminal::{self, WindowSize};

use shell::{PROMPT, QUIET, Shell, Size};

/// The label below a line of the app Fern's.
const LABEL: &str = "  Put here by “Fern”. Enter runs it, Ctrl+C takes it away.";

#[test]
fn a_line_is_shown_with_who_put_it_there_and_runs_at_enter() {
    let mut shell = Shell::start();
    shell.pass(Duration::from_millis(50));
    shell.wrote.clear();
    let asked = Instant::now();
    shell.lay(1, "echo one two > made");
    shell.shows(&["ready> echo one two > made", LABEL]);
    // One paint: the prompt is drawn once, with the cursor away meanwhile,
    // and the terminal is asked nothing.
    let wrote = String::from_utf8_lossy(&shell.wrote).into_owned();
    assert_eq!(wrote.matches("\x1b[?25l").count(), 1, "{wrote:?}");
    assert_eq!(wrote.matches(PROMPT).count(), 1, "{wrote:?}");
    assert!(!wrote.contains("\x1b[6n"), "{wrote:?}");
    shell.says(ToTerminal::Laid { number: 1 });
    assert!(asked.elapsed() >= QUIET);
    assert_eq!(shell.file("made"), "");
    // A program that wrote over it is wiped away by Ctrl+L.
    shell.parser.advance(&mut shell.screen, b"\x1b[2K\rcargo test");
    shell.types("\x0c");
    shell.until("the line", |shell| shell.shown() == ["ready> echo one two > made", LABEL]);

    shell.types("\r");
    shell.says(ToTerminal::Runs);
    shell.waits();
    shell.shows(&["ready>"]);
    assert_eq!(shell.file("made"), "one two\n");
    assert_eq!(shell.shown(), ["ready> echo one two > made", "ready>"]);
    shell.runs("history > list");
    assert!(shell.file("list").contains("echo one two > made"), "{}", shell.file("list"));
}

#[test]
fn only_an_empty_prompt_takes_a_line() {
    let mut shell = Shell::start();
    let busy = |number| ToTerminal::Refused { number, why: Why::Busy };
    shell.types("ec");
    shell.shows(&["ready> ec"]);
    shell.lay(1, "ls");
    shell.says(busy(1));
    shell.types("\x15");
    shell.shows(&["ready>"]);
    // The search through the history.
    shell.types("\x12");
    shell.until("the picker", |shell| shell.shown().join("\n").contains("search:"));
    shell.lay(2, "ls");
    shell.says(busy(2));
    shell.types("\x03");
    shell.until("the prompt", |shell| shell.prompt() == ["ready>"]);
    // A command that goes on in the next line.
    shell.types("echo 'a\r");
    shell.until("the second line", |shell| shell.shown().join("\n").contains("echo 'a\n"));
    shell.lay(3, "ls");
    shell.says(busy(3));
}

#[test]
fn an_editor_for_the_line_makes_the_shell_busy() {
    let mut shell = Shell::with(Size(24, 80), "echo 'sleep 0.3' > edits; EDITOR='sh edits'");
    shell.types("\x0f");
    shell.says(ToTerminal::Runs);
    shell.waits();
}

/// Starts `program` in the shell, which is there once the screen shows
/// `there`, sends a line meanwhile, and has the program end at `keys`. Nothing
/// of the line comes to the program or to the prompt after it.
fn busy_with(program: &str, there: &str, keys: &str) {
    let mut shell = Shell::start();
    shell.types(&format!("{program}; echo 'left'\" it\"\r"));
    shell.says(ToTerminal::Runs);
    shell.until(there, |shell| shell.shown().iter().any(|line| line.contains(there)));
    shell.pass(Duration::from_millis(200));
    let before = shell.shown();
    shell.lay(1, "touch made");
    shell.pass(Duration::from_millis(700));
    assert_eq!(shell.shown(), before, "{program}");
    shell.types(keys);
    shell.until("its end", |shell| shell.shown().iter().any(|line| line == "left it"));
    shell.waits();
    shell.says(ToTerminal::Refused { number: 1, why: Why::Busy });
    shell.shows(&["ready>"]);
    shell.pass(Duration::from_millis(700));
    assert_eq!(shell.prompt(), ["ready>"], "{program}");
    assert!(!shell.home.join("made").exists(), "{program}");
}

#[test]
fn a_question_takes_no_line() {
    busy_with("read -p 'Sure? (y/n) ' answer", "Sure? (y/n)", "n\r");
}

#[test]
fn a_program_that_takes_each_key_as_it_comes_takes_no_line() {
    // As ssh does, whose other end acts on each key.
    let keys =
        "stty raw -echo; printf \"there\\r\\n\"; dd bs=1 count=1 >/dev/null 2>&1; stty -raw echo";
    let program = &format!("sh -c '{keys}'");
    busy_with(program, "there", "q");
}

#[test]
fn a_shell_in_the_shell_takes_no_line() {
    let inner = env!("CARGO_BIN_EXE_nukesh");
    busy_with(&format!("PS1='inner> ' {inner} --norc"), "inner>", "exit\r");
}

#[test]
fn an_editor_and_an_interpreter_take_no_line() {
    // Where this computer has them.
    for (program, arguments, there, keys) in [
        ("/usr/bin/vi", "-u NONE", "~", ":q!\r"),
        ("/usr/bin/python3", "-q", ">>>", "exit()\r"),
        ("/usr/local/bin/python3", "-q", ">>>", "exit()\r"),
    ] {
        if std::path::Path::new(program).exists() {
            busy_with(&format!("{program} {arguments}"), there, keys);
        }
    }
}

#[test]
fn what_is_not_seen_or_not_what_runs_is_refused() {
    let mut shell = Shell::start();
    let control = (0..0x20).chain(0x7f..0xa0).map(|code| char::from_u32(code).unwrap());
    let mut refused: Vec<String> = control.map(|c| format!("echo a{c}echo b")).collect();
    for text in [
        "",
        " ls",
        "ls   -l",
        "ls \u{202e}a",
        "ls\u{200b}",
        "!!",
        "^a^b",
        "echo 'a",
        "echo a\\",
        "if true",
        "cat <<END",
        "echo )",
        // An abbreviation of the person's, for which Enter puts in another.
        "gst",
    ] {
        refused.push(text.to_owned());
    }
    refused.push("a".repeat(LINE_MOST + 1));
    for (number, text) in (1..).zip(&refused) {
        shell.lay(number, text);
        shell.says(ToTerminal::Refused { number, why: Why::Line });
        assert_eq!(shell.prompt(), ["ready>"], "{text:?}");
    }
}

#[test]
fn a_line_is_seen_whole_in_a_small_window_or_is_not_there() {
    let mut shell = Shell::with(Size(5, 40), "");
    // The prompt, 60 characters and the label fill two rows each.
    let long = format!("echo {}", "b".repeat(55));
    shell.lay(1, &long);
    shell.says(ToTerminal::Laid { number: 1 });
    let shown = shell.prompt().concat();
    assert!(shown.contains(&long) && shell.prompt().len() == 4, "{:?}", shell.prompt());
    shell.types("\x03");
    shell.shows(&["ready>"]);
    // One row more leaves no room, and is never drawn.
    shell.wrote.clear();
    shell.lay(2, &format!("echo {}", "b".repeat(80)));
    shell.says(ToTerminal::Refused { number: 2, why: Why::Line });
    shell.shows(&["ready>"]);
    assert!(!String::from_utf8_lossy(&shell.wrote).contains("bbb"));

    // A window that is made smaller takes the line away.
    shell.lay(3, &long);
    shell.says(ToTerminal::Laid { number: 3 });
    let size = Size(3, 40);
    shell.screen.resize(size);
    let window = WindowSize { rows: size.0, cols: size.1, ..WindowSize::default() };
    terminal::set_window_size(&shell.master, window).unwrap();
    shell.shows(&["ready>"]);
    shell.types("\r");
    shell.pass(Duration::from_millis(100));
    assert!(shell.said.is_empty(), "{:?}", shell.said);
}

#[test]
fn a_shell_without_colors_shows_the_same() {
    let mut shell = Shell::with(Size(24, 80), "NO_COLOR=1");
    shell.wrote.clear();
    shell.lay(1, "ls");
    shell.shows(&["ready> ls", LABEL]);
    let wrote = String::from_utf8_lossy(&shell.wrote).into_owned();
    assert!(wrote.contains(LABEL) && !wrote.contains("\x1b[3"), "{wrote:?}");
}
