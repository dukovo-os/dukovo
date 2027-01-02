// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The line editor on a real terminal, for the checks that need one: which
//! terminal the keys come from, what the child of a typed line gets, and how
//! the shell ends once its terminal is gone.
//!
//! A shell has a controlling terminal of its own, so each test runs
//! [`the_shell`] or [`a_shell_whose_terminal_goes`] in a process of its own,
//! with the name of its part in the environment. There, a second thread is the person, or a program,
//! at the other end of the pseudo-terminal.

use std::cell::RefCell;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::process::{Command as Program, Output};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use laid_line::{ToShell, ToTerminal};
use sysapi::fd;
use sysapi::terminal::{self, Pty, WindowSize};

use super::*;
use crate::editor::{Editor, Input};
use crate::laid::Lines;
use crate::parse::Parser;

/// Which part [`the_shell`] plays.
const PART: &str = "NUKESH_TEST_PART";

/// The history file of [`a_shell_whose_terminal_goes`].
const KEPT: &str = "NUKESH_TEST_KEPT";

/// The line that is typed.
const TYPED: &str = "actions call a";

/// The prompt it is typed at.
const PROMPT: &str = "ready> ";

/// Has the test `shell` of this module play `part` in a process of its own.
fn played(shell: &str, part: &str) -> Output {
    Program::new(std::env::current_exe().unwrap())
        .args(["--exact", &format!("typed::at_a_terminal::{shell}"), "--ignored", "--nocapture"])
        .env(PART, part)
        .env(KEPT, kept())
        .env("TERM", "xterm")
        .output()
        .unwrap()
}

/// What `shell` said, to tell why it failed.
fn said(shell: &Output) -> String {
    let [said, errors] = [&shell.stdout, &shell.stderr].map(|text| String::from_utf8_lossy(text));
    format!("{}: {said}{errors}", shell.status)
}

/// Has the test `shell` play `part`, which is to pass.
fn passes(shell: &str, part: &str) {
    let shell = played(shell, part);
    let said = said(&shell);
    assert!(shell.status.success() && said.contains("1 passed"), "{part}: {said}");
}

/// Has [`the_shell`] play `part`.
fn play(part: &str) {
    passes("the_shell", part);
}

#[test]
fn a_line_typed_at_the_shell_s_own_terminal_is_held() {
    play("own terminal");
}

#[test]
fn a_line_typed_at_a_terminal_that_exec_put_in_is_not_typed() {
    play("terminal of a program's");
    play("terminal of no session's");
}

#[test]
fn a_read_that_began_or_ended_at_another_terminal_is_not_typed() {
    play("began at another");
    play("ended at another");
}

#[test]
fn a_typed_line_whose_input_output_or_errors_exec_sent_elsewhere_is_not_held() {
    for part in ["input elsewhere", "output elsewhere", "errors elsewhere"] {
        play(part);
    }
    play("output elsewhere since the start");
}

#[test]
fn lines_typed_while_a_command_runs_are_read_one_after_the_other() {
    play("ahead");
}

#[test]
fn a_line_that_an_app_put_there_is_not_typed_whatever_the_person_makes_of_it() {
    for part in ["laid", "laid and changed", "laid and emptied and typed"] {
        play(part);
    }
}

#[test]
fn a_terminal_that_goes_with_no_signal_ends_the_shell_as_a_hang_up_does() {
    let kept = kept();
    let _ = std::fs::remove_file(&kept);
    for part in ["alone", "beside an app"] {
        let shell = played("a_shell_whose_terminal_goes", part);
        assert_eq!(shell.status.code(), Some(128 + libc::SIGHUP), "{part}: {}", said(&shell));
        let history = std::fs::read_to_string(&kept).unwrap();
        assert!(history.ends_with("echo kept\n"), "{part}: {history}");
        std::fs::remove_file(&kept).unwrap();
    }
}

#[test]
fn where_hang_ups_are_ignored_the_input_ends_with_the_terminal() {
    for part in ["alone, ignoring", "beside an app, ignoring", "beside an app, own, ignoring"] {
        passes("a_shell_whose_terminal_goes", part);
    }
}

/// Where [`a_shell_whose_terminal_goes`] is to keep its history: it has a
/// process number of its own, and is given the path in the environment.
fn kept() -> PathBuf {
    std::env::temp_dir().join(format!("nukesh-gone-{}", std::process::id()))
}

/// A pseudo-terminal of a usual size.
fn pty() -> Pty {
    terminal::open_pty(Some(WindowSize { rows: 24, cols: 80, ..WindowSize::default() })).unwrap()
}

/// Types [`TYPED`] and Enter for `shell`, one key for each drawing of the
/// prompt: the characters at `at.0`, then, with the terminal `then` as the
/// input if one is given, Enter at `at.1`. The prompt is drawn on `drawn`,
/// and is taken in until the line is `read`. A line that is not read in
/// time ends the process, since the editor would wait on; `harness` hears
/// why.
fn type_line(
    drawn: &OwnedFd,
    at: (&OwnedFd, &OwnedFd),
    keys: &Keys,
    read: &AtomicBool,
    harness: i32,
    then: Option<i32>,
) {
    let until = Instant::now() + Duration::from_secs(20);
    let mut seen = Vec::new();
    let mut characters = TYPED.bytes();
    let mut typed = 0;
    let mut entered = false;
    while !read.load(Ordering::SeqCst) {
        if Instant::now() > until {
            give_up(harness, &format!("{:?}, {:?}", keys.line(), String::from_utf8_lossy(&seen)));
        }
        take_in(drawn, at.0, &mut seen);
        let shown = seen.windows(PROMPT.len()).any(|text| text == PROMPT.as_bytes());
        let taken = !keys.line().undrawn && keys.line().text.len() == typed;
        if !shown || !taken {
            continue;
        }
        if let Some(character) = characters.next() {
            typed += 1;
            fd::write(at.0, &[character]).unwrap();
        } else if !std::mem::replace(&mut entered, true) {
            if let Some(then) = then {
                // Enter is a key where the terminal hands keys over raw,
                // as the one the editor began at does.
                sys::tcsetattr(then, &sys::tcgetattr(0).unwrap());
                // The editor waits at that one still, and reads from
                // descriptor 0 when something comes there.
                sys::dup_high(0).unwrap();
                sys::dup2(then, 0).unwrap();
            }
            fd::write(at.1, b"\r").unwrap();
            if then.is_some() {
                fd::write(at.0, b" ").unwrap();
            }
        }
    }
}

/// Adds what is drawn on `drawn` to `seen`. The editor asks there where the
/// cursor is, and reads the answer where it reads its keys, at `keys`.
fn take_in(drawn: &OwnedFd, keys: &OwnedFd, seen: &mut Vec<u8>) {
    if sysapi::poll::wait_readable(drawn, Duration::from_millis(5)).unwrap() {
        let mut some = [0; 512];
        let count = fd::read(drawn, &mut some).unwrap();
        if some[..count].windows(4).any(|asked| asked == b"\x1b[6n") {
            fd::write(keys, b"\x1b[1;1R").unwrap();
        }
        seen.extend_from_slice(&some[..count]);
    }
}

/// Ends the process, whose editor would wait on for a line. `harness` hears
/// `why`.
fn give_up(harness: i32, why: &str) -> ! {
    let _ = sys::write_all(harness, format!("not read: {why}\n").as_bytes());
    sys::exit_now(1)
}

/// Reads two lines that were typed at `own` before the first is read, where
/// the terminal makes lines of what is typed, as it does while a command
/// runs.
fn read_ahead(editor: &mut Editor, own: &OwnedFd, harness: i32) -> [Input; 2] {
    fd::write(own, b"one\rtwo\r").unwrap();
    let read = AtomicBool::new(false);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let until = Instant::now() + Duration::from_secs(20);
            let mut seen = Vec::new();
            while !read.load(Ordering::SeqCst) {
                if Instant::now() > until {
                    give_up(harness, &String::from_utf8_lossy(&seen));
                }
                take_in(own, own, &mut seen);
            }
        });
        let lines = [editor.read_command(), editor.read_command()];
        read.store(true, Ordering::SeqCst);
        lines
    })
}

/// Reads a line that the other end of `terminal` puts at the prompt and the
/// person runs, after the changes that `part` names.
fn read_laid(editor: &mut Editor, own: &OwnedFd, terminal: UnixStream, part: &str) -> Input {
    let (put, keys) = match part {
        "laid" => (TYPED, "\r".to_owned()),
        "laid and changed" => ("actions call b", "\x7fa\r".to_owned()),
        _ => (TYPED, format!("{}{TYPED}\r", "\x7f".repeat(TYPED.len()))),
    };
    let read = AtomicBool::new(false);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let mut terminal = terminal;
            let mut seen = Vec::new();
            let mut said = [0; 64];
            // The prompt waits, and then the line is there.
            let lay = ToShell::Lay { number: 1, prompt: 1, text: put.into(), from: "Fern".into() };
            for (message, answer) in [
                (None, ToTerminal::Waits { prompt: 1 }),
                (Some(lay), ToTerminal::Laid { number: 1 }),
            ] {
                if let Some(message) = message {
                    terminal.write_all(&laid_line::encode(&message)).unwrap();
                }
                while !sysapi::poll::wait_readable(&terminal, Duration::ZERO).unwrap() {
                    take_in(own, own, &mut seen);
                }
                let count = terminal.read(&mut said).unwrap();
                assert_eq!(said[..count], laid_line::encode(&answer));
            }
            for key in keys.bytes() {
                seen.clear();
                fd::write(own, &[key]).unwrap();
                while !read.load(Ordering::SeqCst) && !seen.ends_with(b"\x1b[?25h") {
                    take_in(own, own, &mut seen);
                }
            }
        });
        let input = editor.read_command();
        read.store(true, Ordering::SeqCst);
        input
    })
}

/// The hold of the line `text` that the person typed, as `shell` runs it.
fn held_for(shell: &mut Shell, text: &str) -> Option<Hold> {
    let complete = Parser::new(text, "test".into(), 1, shell.parse_options())
        .next_command()
        .ok()
        .flatten()
        .unwrap();
    shell.typed = Line::of(&complete);
    let [Command::Simple(command)] = complete.items[0].0.first.commands.as_slice() else {
        panic!("{text} is no simple command")
    };
    let fields: Vec<String> = text.split(' ').map(str::to_owned).collect();
    hold(shell, Some(command), ACTIONS, &fields)
}

/// Runs `text` in `shell`, as a startup file's line is.
fn run(shell: &mut Shell, text: &str) {
    assert!(matches!(shell.run_text(text, "test".into(), None), Ok(0)), "{text}");
}

/// Puts the harness's own descriptors back.
fn give_back(harness: [i32; 3], own: Pty) {
    for (number, harness) in harness.into_iter().enumerate() {
        sys::dup2(harness, i32::try_from(number).unwrap()).unwrap();
    }
    // The end of the master would hang up the process, whose terminal it is.
    std::mem::forget(own);
}

#[test]
#[ignore = "the tests above run it, each in a process of its own"]
fn the_shell() {
    let part = std::env::var(PART).unwrap();
    let own = pty();
    let other = pty();
    sysapi::process::new_session().unwrap();
    terminal::take_control(&own.terminal).unwrap();
    // The harness has its own descriptors back at the end.
    let harness = [0, 1, 2].map(|number| sys::dup_high(number).unwrap());
    let mut shell = Shell::new("test", false);
    for number in 0..3 {
        let path = own.path.display();
        run(&mut shell, &format!("exec {number}<>{path}"));
    }
    shell.interactive = true;
    shell.set_var("PS1", PROMPT);
    shell.set_var("WAYLAND_DISPLAY", "/run/wayland-0");
    crate::interactive::take_terminal_control(&mut shell);

    let elsewhere = format!("exec 0<>{}", other.path.display());
    let [own_input, other_input] = [&own, &other].map(|pty| {
        let path = pty.path.to_str().unwrap();
        sys::dup_at_least(sys::open(path, libc::O_RDWR | libc::O_NOCTTY, 0).unwrap(), 10).unwrap()
    });
    let (pipe, _) = sys::pipe().unwrap();
    let mut drawn = &own.master;
    let mut at = (&own.master, &own.master);
    let mut then = None;
    match part.as_str() {
        "terminal of a program's" | "terminal of no session's" => {
            run(&mut shell, &format!("{elsewhere} 1>&0 2>&0"));
            if part == "terminal of no session's" {
                shell.tty = Some(other_input);
            }
            (drawn, at) = (&other.master, (&other.master, &other.master));
        }
        "began at another" => {
            run(&mut shell, &elsewhere);
            (at, then) = ((&other.master, &own.master), Some(own_input));
        }
        "ended at another" => {
            (at, then) = ((&own.master, &other.master), Some(other_input));
        }
        "output elsewhere since the start" => run(&mut shell, &format!("exec 1>&{pipe}")),
        _ => {}
    }

    let shell = Rc::new(RefCell::new(shell));
    let (terminal, connection) = UnixStream::pair().unwrap();
    connection.set_nonblocking(true).unwrap();
    let lines = part.starts_with("laid").then(|| Lines::over(connection));
    let mut editor = Editor::new(shell.clone(), lines);
    let keys = editor.keys();
    if part == "ahead" {
        let [one, two] = read_ahead(&mut editor, &own.master, harness[2]);
        give_back(harness, own);
        assert!(matches!(one, Input::Command(line) if line == "one"));
        assert!(matches!(two, Input::Command(line) if line == "two"));
        return;
    }
    if part.starts_with("laid") {
        let input = read_laid(&mut editor, &own.master, terminal, &part);
        give_back(harness, own);
        assert!(matches!(input, Input::Command(line) if line == TYPED));
        assert!(!editor.typed());
        return;
    }
    let read = AtomicBool::new(false);
    let input = std::thread::scope(|scope| {
        scope.spawn(|| type_line(drawn, at, &keys, &read, harness[2], then));
        let input = editor.read_command();
        read.store(true, Ordering::SeqCst);
        input
    });
    let mut shell = shell.borrow_mut();
    match part.as_str() {
        "input elsewhere" => run(&mut shell, &elsewhere),
        "output elsewhere" => run(&mut shell, &format!("exec 1>&{pipe}")),
        "errors elsewhere" => run(&mut shell, &format!("exec 2>&{pipe}")),
        _ => {}
    }
    let held = held_for(&mut shell, TYPED).is_some();
    give_back(harness, own);
    assert!(matches!(input, Input::Command(line) if line == TYPED));
    let typed = part == "own terminal" || part.contains("elsewhere");
    assert_eq!(editor.typed(), typed, "typed");
    assert_eq!(held, part == "own terminal" || part == "began at another", "held");
}

/// Its terminal goes while it waits for a key. That terminal controls no
/// session but in the parts with one of its "own", so no signal tells of it.
/// Only a shell that ignores hang-ups comes to the end of this.
#[test]
#[ignore = "the tests above run it, each in a process of its own"]
fn a_shell_whose_terminal_goes() {
    let part = std::env::var(PART).unwrap();
    let Pty { master, terminal, .. } = pty();
    sysapi::process::new_session().unwrap();
    if part.contains("own") {
        terminal::take_control(&terminal).unwrap();
    }
    let harness = [0, 1, 2].map(|number| sys::dup_high(number).unwrap());
    let terminal = sysapi::numbered::keep(terminal);
    for number in 0..3 {
        sys::dup2(terminal, number).unwrap();
    }
    sys::close(terminal);
    let mut shell = Shell::new("test", false);
    shell.interactive = true;
    shell.set_var("PS1", PROMPT);
    shell.set_var("HISTFILE", &std::env::var(KEPT).unwrap());
    shell.install_signals();
    if part.contains("ignoring") {
        run(&mut shell, "trap '' HUP");
    }
    crate::interactive::take_terminal_control(&mut shell);
    shell.history.on = true;
    shell.add_history("echo kept");

    let (_app, connection) = UnixStream::pair().unwrap();
    connection.set_nonblocking(true).unwrap();
    let lines = part.starts_with("beside an app").then(|| Lines::over(connection));
    let mut editor = Editor::new(Rc::new(RefCell::new(shell)), lines);
    let ended = AtomicBool::new(false);
    let input = std::thread::scope(|scope| {
        let ended = &ended;
        scope.spawn(move || {
            let until = Instant::now() + Duration::from_secs(20);
            let mut seen = Vec::new();
            while !seen.windows(PROMPT.len()).any(|text| text == PROMPT.as_bytes()) {
                take_in(&master, &master, &mut seen);
            }
            // The editor comes to its wait.
            std::thread::sleep(Duration::from_millis(200));
            drop(master);
            while !ended.load(Ordering::SeqCst) {
                if Instant::now() > until {
                    give_up(harness[2], "the shell goes on with no terminal");
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        });
        let input = editor.read_command();
        ended.store(true, Ordering::SeqCst);
        input
    });
    for (number, harness) in harness.into_iter().enumerate() {
        sys::dup2(harness, i32::try_from(number).unwrap()).unwrap();
    }
    assert!(matches!(input, Input::Eof));
    assert!(part.contains("ignoring"));
}
