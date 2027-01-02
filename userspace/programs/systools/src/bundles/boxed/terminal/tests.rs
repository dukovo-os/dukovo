// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::process::{Command, Stdio};
use std::time::Instant;

use sysapi::fd;
use sysapi::poll::wait_readable;
use sysapi::terminal::{When, open_pty};

use super::*;

/// How long a step may take. It is reached only when one fails.
const STEP: Duration = Duration::from_secs(20);

const SMALL: WindowSize = WindowSize { rows: 24, cols: 80, width: 0, height: 0 };

/// The person's terminal, with its other end in the test's hands.
struct Person {
    leader: OwnedFd,
    terminal: OwnedFd,
}

impl Person {
    fn new() -> Person {
        let pty = open_pty(Some(SMALL)).unwrap();
        Person { leader: pty.master, terminal: pty.terminal }
    }

    /// Makes it raw, as [`Terminal::relay`] does with the runner's input.
    fn raw(&self) {
        let mut raw = terminal::attributes(&self.terminal).unwrap();
        terminal::make_raw(&mut raw);
        terminal::set_attributes(&self.terminal, When::Now, &raw).unwrap();
    }

    fn types(&self, keys: &str) {
        elevate::write_all(&self.leader, keys.as_bytes());
    }
}

/// Starts `program` as the box's: the leader of a session on `terminal`, by
/// the shell's line [`START`]. bash stands in for nukesh. It hands the
/// terminal over by its errors, which it says there for that reason.
#[expect(clippy::zombie_processes)] // The relay waits for it.
fn start(terminal: &Terminal<'_>, program: &[&str]) -> Pid {
    let end = || Stdio::from(terminal.program().try_clone().unwrap());
    let line = START.replace(" 2>/devices/null", "");
    assert_ne!(line, START);
    let child = Command::new("setsid")
        .args(["--ctty", "bash", "-c", &line, "bash"])
        .args(program)
        .stdin(end())
        .stdout(end())
        .stderr(end())
        .spawn()
        .unwrap();
    Pid::try_from(child.id()).unwrap()
}

/// Turns `relay` until the person has seen `text`, and gives all they saw.
#[track_caller]
fn sees(relay: &mut Relay<'_>, person: &Person, text: &str) -> String {
    let mut seen = Vec::new();
    until(relay, |turn| {
        assert_eq!(turn, Turn::Runs, "{:?}", String::from_utf8_lossy(&seen));
        let mut bytes = [0u8; 4096];
        while wait_readable(&person.leader, Duration::ZERO).unwrap() {
            let count = fd::read(&person.leader, &mut bytes).unwrap();
            seen.extend_from_slice(&bytes[..count]);
        }
        String::from_utf8_lossy(&seen).contains(text)
    });
    String::from_utf8(seen).unwrap()
}

/// Turns `relay` until `done` says so of a turn.
#[track_caller]
fn until(relay: &mut Relay<'_>, mut done: impl FnMut(Turn) -> bool) {
    let begun = Instant::now();
    while !done(relay.turn().unwrap()) {
        assert!(begun.elapsed() < STEP, "it did not come");
    }
}

/// One test, since a process hears its signals in one place.
#[test]
#[cfg_attr(target_os = "radix", ignore = "it starts a session with setsid(1), which is Linux's")]
fn a_box_has_a_terminal_of_its_own_whose_keys_and_size_are_the_persons() {
    let person = Person::new();
    let mut terminal = Terminal::open([person.terminal.as_fd(); 3]).unwrap();
    person.raw();
    hear(terminal.wake.take()).unwrap();
    assert!((0..3).all(|fd| terminal.is_at(fd)));

    let lines = "printf 'on %s, ' \"$(stty size)\"; stty -echo; echo ready; read line; \
                 printf '\\033]52;c;aGk=\\007got %s\\n' \"$line\"; \
                 trap 'echo heard' INT; (exec cat); cat; exit 7";
    let program = start(&terminal, &["bash", "-c", lines]);
    let mut relay = Relay::new(&terminal, program);
    sees(&mut relay, &person, "ready");
    person.types("words\r");
    let seen = sees(&mut relay, &person, "got words");
    assert!(!seen.contains("52;c"), "{seen:?}");
    // Ctrl+C ends what is in front in the box. That is cat once it gives a
    // word back: a bash that is about to become another program loses it.
    person.types("waits\r");
    sees(&mut relay, &person, "waits");
    person.types("\x03");
    sees(&mut relay, &person, "heard");

    // Ctrl+Z stops the program, the shell above it and then the runner,
    // which has them go on.
    person.types("one\r");
    sees(&mut relay, &person, "one");
    person.types("\x1a");
    until(&mut relay, |turn| turn == Turn::Stopped);
    let large = WindowSize { rows: 50, cols: 132, ..SMALL };
    terminal::set_window_size(&person.leader, large).unwrap();
    relay.copy_size();
    assert_eq!(terminal::window_size(terminal.program()).unwrap(), large);
    process::kill(program, libc::SIGCONT).unwrap();
    person.types("two\r");
    sees(&mut relay, &person, "two");
    // The end of the input is a key, too.
    person.types("\x04");
    until(&mut relay, |turn| turn == Turn::Ended(7));

    // What the runner's own shell sends to it goes to what is in front. That
    // is cat once it gives a word back: bash ignores this signal.
    let program = start(&terminal, &["bash", "-c", "stty -echo; echo ready; exec cat"]);
    let mut relay = Relay::new(&terminal, program);
    sees(&mut relay, &person, "ready");
    person.types("three\r");
    sees(&mut relay, &person, "three");
    signal::raise(libc::SIGQUIT).unwrap();
    until(&mut relay, |turn| turn == Turn::Ended(128 + libc::SIGQUIT));

    // A box that reads nothing holds up neither its own words nor its end.
    let lines = "echo begins; sleep 1; echo ends; exec sleep 100";
    let program = start(&terminal, &["bash", "-c", lines]);
    let mut relay = Relay::new(&terminal, program);
    sees(&mut relay, &person, "begins");
    // More than the terminal holds.
    relay.owed = vec![b'\n'; 4 * OWED_MOST];
    sees(&mut relay, &person, "ends");
    assert!(!relay.owed.is_empty());
    signal::raise(libc::SIGTERM).unwrap();
    until(&mut relay, |turn| turn == Turn::Ended(128 + libc::SIGTERM));
    process::kill(-terminal::foreground_group(&terminal.leader).unwrap(), libc::SIGKILL).unwrap();
}

#[test]
fn a_box_has_a_terminal_beside_streams_that_are_none() {
    let (read, write) = fd::pipe().unwrap();
    let terminal = Terminal::open([read.as_fd(), write.as_fd(), write.as_fd()]).unwrap();
    assert!((0..3).all(|fd| !terminal.is_at(fd)));
    assert!(terminal.typed.is_none() && terminal.shown.is_none());
    let mut relay = Relay::new(&terminal, sysapi::process::group_of(0).unwrap());
    elevate::write_all(terminal.program(), &[b'x'; 1024]);
    // It is read, so that a program which writes there does not wait, and
    // goes nowhere.
    relay.show_last();
    assert!(!wait_readable(&terminal.leader, Duration::ZERO).unwrap());
    assert!(!wait_readable(&read, Duration::ZERO).unwrap());

    let person = Person::new();
    let terminal = Terminal::open([read.as_fd(), person.terminal.as_fd(), write.as_fd()]).unwrap();
    assert_eq!([0, 1, 2].map(|fd| terminal.is_at(fd)), [false, true, false]);
    assert!(terminal.typed.is_none() && terminal.shown.is_some());
    assert_eq!(terminal::window_size(terminal.program()).unwrap(), SMALL);
}
