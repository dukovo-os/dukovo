// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::Duration;

use sysapi::terminal;

use super::*;
use crate::people::People;

fn typed(line: &mut Line, bytes: &[u8]) -> Vec<Key> {
    bytes.iter().map(|&byte| line.key(byte)).collect()
}

fn entered(bytes: &[u8]) -> String {
    let mut line = Line::new();
    typed(&mut line, bytes);
    line.take().unwrap().to_string()
}

#[test]
fn backspace_takes_a_whole_character_and_ctrl_u_and_ctrl_c_all() {
    assert_eq!(entered("a€\x7fb".as_bytes()), "ab");
    assert_eq!(entered(b"ab\x08\x08\x08c"), "c");
    let mut line = Line::new();
    typed(&mut line, "x€y".as_bytes());
    assert_eq!(line.key(CTRL_U), Key::Removed(3));
    typed(&mut line, b"ab");
    assert_eq!(line.key(CTRL_C), Key::Removed(2));
    assert_eq!(line.chars(), 0);
    assert_eq!(line.key(DELETE), Key::Nothing);
}

#[test]
fn arrows_and_other_controls_type_nothing() {
    assert_eq!(entered(b"a\x1b[Ab\x1bOPc\x1b[1;5Dd\x09\x01"), "abcd");
}

#[test]
fn a_line_feed_after_a_return_is_not_a_second_end() {
    let mut line = Line::new();
    assert_eq!(typed(&mut line, b"\r\n"), [Key::Entered, Key::Nothing]);
    assert_eq!(typed(&mut line, b"\n\r\r"), [Key::Entered, Key::Entered, Key::Entered]);
}

#[test]
fn no_more_than_1024_bytes_are_taken_and_no_half_character() {
    let mut line = Line::new();
    typed(&mut line, &[b'a'; LONGEST - 1]);
    assert_eq!(typed(&mut line, "€".as_bytes()), [const { Key::Nothing }; 3]);
    assert_eq!(line.key(b'b'), Key::Added);
    assert_eq!(line.key(b'c'), Key::Nothing);
    assert_eq!(line.take().unwrap().len(), LONGEST);
}

#[test]
fn bytes_that_are_not_text_give_nothing() {
    let mut line = Line::new();
    typed(&mut line, b"a\xff");
    assert!(line.take().is_none());
    assert_eq!(line.chars(), 0);
}

#[test]
fn the_ports_are_those_of_the_command_line_or_the_firmwares() {
    let listed = [("ttyS0".to_owned(), None), ("ttyS1".to_owned(), Some("57600n8".to_owned()))];
    let names = |line| chosen(line, &listed).into_iter().map(|port| port.0).collect::<Vec<_>>();
    assert_eq!(names("console=ttyS0,9600 console=tty0"), ["ttyS0"]);
    assert_eq!(names("quiet"), ["ttyS1"]);
    assert_eq!(names("serial-console=any"), ["ttyS0", "ttyS1"]);
    assert!(names("spcr=off").is_empty());
}

fn question(what: What, wrong: Option<&str>, other: bool) -> Question {
    Question { what, why: None, wrong: wrong.map(str::to_owned), other }
}

/// A serial line with a terminal at its other end: what the place wrote
/// comes out of the receiver.
fn terminal_and_line() -> (File, File, Receiver<Vec<u8>>) {
    let pty = terminal::open_pty(None).unwrap();
    let line = File::from(pty.terminal);
    quiet(&line).unwrap();
    let far = File::from(pty.master);
    let mut reader = far.try_clone().unwrap();
    let (sent, received) = mpsc::channel();
    thread::spawn(move || {
        let mut bytes = [0u8; 256];
        while let Ok(read @ 1..) = reader.read(&mut bytes) {
            if sent.send(bytes[..read].to_vec()).is_err() {
                return;
            }
        }
    });
    (far, line, received)
}

/// What the far end has of the line.
struct Shown {
    received: Receiver<Vec<u8>>,
    all: String,
    /// How much of it was waited for already.
    seen: usize,
}

impl Shown {
    /// Waits for `end`, after what was waited for before. More may have come
    /// with it, which the next wait looks at.
    fn until(&mut self, end: &str) {
        loop {
            if let Some(at) = self.all[self.seen..].find(end) {
                self.seen += at + end.len();
                return;
            }
            let more = self.received.recv_timeout(Duration::from_secs(10)).expect(end);
            self.all.push_str(&String::from_utf8_lossy(&more));
        }
    }
}

#[test]
fn nothing_typed_comes_back_on_the_line_and_each_end_is_asked_anew() {
    let (mut far, line, received) = terminal_and_line();
    let mut people = Everywhere::new();
    people.add("ttyS0", move |ear, answers| serve(line, "on ttyS0", ear, &answers)).unwrap();
    let mut shown = Shown { received, all: String::new(), seen: 0 };
    let script = thread::spawn(move || {
        shown.until("PIN: ");
        // An empty answer is asked again here, and reaches nobody.
        far.write_all(b"\r").unwrap();
        shown.until("PIN: ");
        far.write_all(b"QXZ!\x7fJ\r\n").unwrap();
        shown.until("Trying it...");
        shown.until("Passphrase or recovery key: ");
        far.write_all(b"VW\x0f").unwrap();
        shown.until("Unlocked on ttyS0.");
        shown.all
    });
    let pin = people.ask(&question(What::Pin, None, true)).unwrap();
    let Reply::Secret(What::Pin, pin_typed) = pin.reply else { panic!("{pin:?}") };
    assert_eq!(*pin_typed, "QXZJ");
    people.tell(&Tell::Trying);
    let next = question(What::Passphrase, Some("That PIN is not right."), true);
    assert!(matches!(people.ask(&next).unwrap().reply, Reply::Other(What::Passphrase)));
    people.tell(&Tell::Open(Some("on ttyS0".into())));
    let all = script.join().unwrap();
    assert!(all.contains("****") && all.contains("That PIN is not right."), "{all:?}");
    assert!(all.contains("Press Ctrl-O to use the security key instead."), "{all:?}");
    for secret in ['Q', 'X', 'Z', 'J', 'V', 'W', '!'] {
        assert!(!all.contains(secret), "{secret} in {all:?}");
    }
}

#[test]
fn what_is_typed_stays_for_the_same_question_and_goes_with_another() {
    let (_far, line, _received) = terminal_and_line();
    let mut console = Console::new(line);
    let first = question(What::Passphrase, None, false);
    console.told(Tell::Ask(first.clone()));
    typed(&mut console.typed, b"abc");
    console.told(Tell::Ask(first));
    assert_eq!(console.typed.chars(), 3);
    console.told(Tell::Ask(question(What::Passphrase, Some("No."), false)));
    assert_eq!(console.typed.chars(), 3);
    console.told(Tell::Trying);
    assert_eq!(console.typed.chars(), 0);
    console.told(Tell::Ask(question(What::Passphrase, Some("No."), false)));
    typed(&mut console.typed, b"abc");
    console.told(Tell::Ask(question(What::Pin, None, false)));
    assert_eq!(console.typed.chars(), 0);
}

#[test]
fn a_key_that_is_found_late_waits_for_what_is_typed() {
    let (mut far, line, received) = terminal_and_line();
    let (answers, answered) = mpsc::channel();
    let mut console = Console::new(line);
    let mut shown = Shown { received, all: String::new(), seen: 0 };
    console.told(Tell::Ask(question(What::Passphrase, None, false)));
    shown.until("Passphrase or recovery key: ");
    far.write_all(b"ab").unwrap();
    while console.typed.chars() < 2 {
        console.read("here", &answers).unwrap();
    }
    console.told(Tell::Ask(question(What::KeyPin, None, true)));
    shown.until("Your security key is plugged in.");
    shown.until("Press Ctrl-O to use the security key instead.");
    shown.until("Passphrase or recovery key: **");
    // Unplugged again, nothing is left of it.
    console.told(Tell::Ask(question(What::Passphrase, None, false)));
    shown.until("Passphrase or recovery key: **");
    assert!(console.next.is_none());
    console.told(Tell::Ask(question(What::KeyPin, None, true)));
    shown.until("Press Ctrl-O to use the security key instead.");
    shown.until("Passphrase or recovery key: **");
    far.write_all(b"\x0f").unwrap();
    console.read("here", &answers).unwrap();
    shown.until("Security key PIN: ");
    assert!(answered.try_recv().is_err(), "nobody need know");
    assert_eq!(console.typed.chars(), 0);

    console.told(Tell::Trying);
    console.told(Tell::Ask(question(What::Touch, None, true)));
    shown.until("Touch your security key when it blinks.");
    shown.until("Press Ctrl-O to type the passphrase or the recovery key instead.");
    far.write_all(b"12\r\x0f").unwrap();
    let answer = loop {
        console.read("here", &answers).unwrap();
        if let Ok(answer) = answered.try_recv() {
            break answer;
        }
    };
    assert!(matches!(answer.reply, Reply::Other(What::Touch)), "{answer:?}");
}
