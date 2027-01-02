// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The question on the serial consoles: one place for each that the
//! kernel's command line has, as serial-console(8) chooses and opens them
//! (`sysapi::serial_console`).
//!
//! It is plain text with no cursor movement but backspace, so that any
//! terminal or log of a BMC shows it. The line is read byte by byte with
//! the terminal's own echo off: each character typed shows as `*`, and what
//! was typed is written nowhere else. Ctrl-O asks for the passphrase in
//! place of a PIN or a security key, and the other way round, since any word
//! typed instead could be an answer.
//!
//! When a port has no prompt, the log says why in a line that begins with
//! `unlock-root:`, and `serial` shows what was chosen at this start. The
//! boot test `encrypted-root` types the passphrase here.

use std::fs::File;
use std::io::{self, Read as _, Write as _};
use std::os::fd::AsFd as _;
use std::path::Path;
use std::sync::mpsc::Sender;

use sysapi::poll::{self, PollFd};
use sysapi::serial_console::{self, Choice, Format};
use sysapi::terminal::{self, When};
use zeroize::{Zeroize as _, Zeroizing};

use crate::people::{Answer, Ear, Everywhere, KEY_IS_THERE, Question, Reply, TOUCH, Tell, What};

/// Where the kernel lists its serial ports.
const TTY_CLASS: &str = "/kernel/class/tty";

/// The most bytes of an answer.
const LONGEST: usize = 1024;

const CTRL_C: u8 = 0x03;
const CTRL_O: u8 = 0x0f;
const CTRL_U: u8 = 0x15;
const ESCAPE: u8 = 0x1b;
const DELETE: u8 = 0x7f;

/// Adds a place for each serial console that `command_line` asks for.
pub fn add(people: &mut Everywhere, command_line: &str) {
    let listed = serial_console::ports(Path::new(TTY_CLASS));
    for (name, format) in chosen(command_line, &listed) {
        let path = format!("/devices/{name}");
        let added = serial_console::open_line(&path, format)
            .and_then(|line| {
                quiet(&line)?;
                Ok(line)
            })
            .and_then(|line| {
                let place = format!("on the serial console {name}");
                people.add(&name, move |ear, answers| serve(line, &place, ear, &answers))
            });
        if let Err(err) = added {
            println!("unlock-root: nobody is asked on {path}: {err}");
        }
    }
}

/// The ports to ask on, each with its line's format.
fn chosen(command_line: &str, listed: &[(String, Option<String>)]) -> Vec<(String, Format)> {
    let asked = match serial_console::choose(command_line, listed) {
        Choice::Any(asked) | Choice::Flags(asked) => asked,
        Choice::Firmware(asked) => vec![asked],
        Choice::Nothing => Vec::new(),
    };
    asked.into_iter().map(|asked| (asked.name, asked.format.unwrap_or(Format::DEFAULT))).collect()
}

/// Has the terminal hand over each byte as it comes and show nothing of it.
/// Signals go too: Ctrl-C clears the line.
fn quiet(line: &File) -> io::Result<()> {
    let mut settings = terminal::attributes(line)?;
    settings.c_lflag = 0;
    // A carriage return stays one, so that the line feed a terminal sends
    // after it is not taken for an empty answer.
    settings.c_iflag &= !libc::ICRNL;
    terminal::set_attributes(line, When::Now, &settings)
}

/// A place: shows what `ear` is told on `line` and sends what is typed,
/// until the disk is open or the line is gone.
fn serve(line: File, place: &str, mut ear: Ear, answers: &Sender<Answer>) {
    let mut console = Console::new(line);
    loop {
        let mut waited = [
            PollFd::new(ear.as_fd(), libc::POLLIN),
            PollFd::new(console.line.as_fd(), libc::POLLIN),
        ];
        if let Err(err) = poll::poll(&mut waited, None) {
            if err.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            println!("unlock-root: cannot wait {place}: {err}");
            return;
        }
        let (told, typed) = (waited[0].revents() != 0, waited[1].revents() != 0);
        if told {
            loop {
                match ear.next() {
                    Ok(Some(tell)) => {
                        if !console.told(tell) {
                            return;
                        }
                    }
                    Ok(None) => break,
                    Err(_) => return,
                }
            }
        }
        if typed && let Err(err) = console.read(place, answers) {
            println!("unlock-root: nothing is read {place} any more: {err}");
            return;
        }
    }
}

/// A serial line being asked on.
struct Console {
    line: File,
    question: Option<Question>,
    /// What waits for the person to be done with `question`, which
    /// [`Question::outlasts`] it, or to press Ctrl-O for it.
    next: Option<Question>,
    /// An answer is being tried, and nothing typed counts.
    trying: bool,
    typed: Line,
    /// Whether something stands on the last line of the terminal.
    midline: bool,
}

impl Console {
    fn new(line: File) -> Console {
        let (typed, trying, midline) = (Line::new(), false, false);
        Console { line, question: None, next: None, trying, typed, midline }
    }

    /// Writes `text`. A line that takes nothing is left: there is nobody
    /// else to tell.
    fn write(&mut self, text: &str) {
        if let Some(last) = text.chars().last() {
            self.midline = last != '\n';
        }
        let _ = self.line.write_all(text.as_bytes());
    }

    /// Writes `text` on a line of its own.
    fn say(&mut self, text: &str) {
        let start = if self.midline { "\n" } else { "" };
        self.write(&format!("{start}{text}\n"));
    }

    /// Whether to go on after `tell`.
    fn told(&mut self, tell: Tell) -> bool {
        match tell {
            Tell::Ask(question) => self.ask(question),
            Tell::Trying => {
                self.trying = true;
                self.typed.clear();
                self.say("Trying it...");
            }
            Tell::Open(place) => {
                match place {
                    Some(place) => self.say(&format!("Unlocked {place}.")),
                    None => self.say("Unlocked."),
                }
                // The last words are sent before the program ends.
                let _ = terminal::drain(&self.line);
                return false;
            }
        }
        true
    }

    fn ask(&mut self, question: Question) {
        let same = self.question.as_ref() == Some(&question);
        if same && !self.trying {
            // The key that could be used instead is gone again.
            if self.next.take().is_some() {
                self.prompt();
            }
            return;
        }
        let old = self.question.as_ref().filter(|_| !self.trying);
        if self.typed.chars() > 0 && old.is_some_and(|old| old.outlasts(&question)) {
            if self.next.replace(question).is_none() {
                self.say(KEY_IS_THERE);
                self.prompt();
            }
            return;
        }
        if !old.is_some_and(|old| old.what == question.what) {
            self.typed.clear();
        }
        self.turn_to(question);
    }

    /// Asks `question`.
    fn turn_to(&mut self, question: Question) {
        self.next = None;
        self.trying = false;
        if let Some(wrong) = &question.wrong {
            self.say(wrong);
        }
        if let Some(why) = &question.why {
            self.say(why);
        }
        self.question = Some(question);
        self.prompt();
    }

    fn prompt(&mut self) {
        let Some(question) = &self.question else { return };
        let (other, prompt) = match question.what {
            What::Passphrase => ("use the security key", "Passphrase or recovery key: "),
            What::Pin => ("type the passphrase or the recovery key", "PIN: "),
            What::KeyPin => ("type the passphrase or the recovery key", "Security key PIN: "),
            What::Touch => ("type the passphrase or the recovery key", ""),
        };
        let (touch, other) = (question.what == What::Touch, question.other.then_some(other));
        if touch {
            self.say(TOUCH);
        }
        if let Some(other) = other.or(self.next.as_ref().map(|_| "use the security key")) {
            self.say(&format!("Press Ctrl-O to {other} instead."));
        }
        if touch {
            return;
        }
        let start = if self.midline { "\n" } else { "" };
        let stars = "*".repeat(self.typed.chars());
        self.write(&format!("{start}{prompt}{stars}"));
    }

    /// Takes what came in on the line.
    fn read(&mut self, place: &str, answers: &Sender<Answer>) -> io::Result<()> {
        let mut bytes = [0u8; 64];
        let read = match (&self.line).read(&mut bytes) {
            Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(read) => read,
            Err(err) if err.kind() == io::ErrorKind::Interrupted => return Ok(()),
            Err(err) => return Err(err),
        };
        for &byte in &bytes[..read] {
            if self.question.is_none() || self.trying {
                break;
            }
            self.key(byte, place, answers);
        }
        bytes.zeroize();
        Ok(())
    }

    fn key(&mut self, byte: u8, place: &str, answers: &Sender<Answer>) {
        let Some(question) = &self.question else { return };
        let (what, other) = (question.what, question.other);
        match self.typed.key(byte) {
            Key::Other => {
                if let Some(next) = self.next.take() {
                    self.typed.clear();
                    self.turn_to(next);
                } else if other {
                    self.typed.clear();
                    self.write("\n");
                    // The others are gone when nobody listens.
                    let reply = Reply::Other(what);
                    let _ = answers.send(Answer { place: place.to_owned(), reply });
                }
            }
            // There is nothing to type while the key blinks.
            _ if what == What::Touch => self.typed.clear(),
            Key::Added => self.write("*"),
            Key::Removed(stars) => self.write(&"\x08 \x08".repeat(stars)),
            Key::Entered => self.enter(what, place, answers),
            Key::Nothing => {}
        }
    }

    fn enter(&mut self, what: What, place: &str, answers: &Sender<Answer>) {
        self.write("\n");
        if self.typed.chars() == 0 {
            self.prompt();
            return;
        }
        match self.typed.take() {
            Some(secret) => {
                self.trying = true;
                let reply = Reply::Secret(what, secret);
                let _ = answers.send(Answer { place: place.to_owned(), reply });
            }
            None => {
                self.say("That is not UTF-8 text. Set the terminal to UTF-8 and type it again.");
                self.prompt();
            }
        }
    }
}

/// What a byte did to the line being typed.
#[derive(Debug, PartialEq, Eq)]
enum Key {
    /// A character was added.
    Added,
    /// This many characters were taken away.
    Removed(usize),
    /// CR or LF ended it.
    Entered,
    /// Ctrl-O.
    Other,
    Nothing,
}

/// Where an escape sequence, as an arrow key sends, is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Escape {
    None,
    Started,
    Inside,
}

/// The line being typed, as the terminal sends it.
struct Line {
    /// Never grown, so that no copy of it is left behind.
    bytes: Zeroizing<Vec<u8>>,
    escape: Escape,
    after_return: bool,
    /// The rest of a character that did not fit is dropped.
    dropping: bool,
}

impl Line {
    fn new() -> Line {
        let bytes = Zeroizing::new(Vec::with_capacity(LONGEST));
        Line { bytes, escape: Escape::None, after_return: false, dropping: false }
    }

    /// How many characters there are.
    fn chars(&self) -> usize {
        self.bytes.iter().filter(|&&byte| byte & 0xc0 != 0x80).count()
    }

    fn clear(&mut self) {
        self.bytes.zeroize();
        self.escape = Escape::None;
    }

    /// The line as text, which leaves it empty; `None` if it is not UTF-8.
    fn take(&mut self) -> Option<Zeroizing<String>> {
        let bytes = std::mem::replace(&mut *self.bytes, Vec::with_capacity(LONGEST));
        match String::from_utf8(bytes) {
            Ok(text) => Some(Zeroizing::new(text)),
            Err(err) => {
                err.into_bytes().zeroize();
                None
            }
        }
    }

    fn key(&mut self, byte: u8) -> Key {
        let after_return = std::mem::replace(&mut self.after_return, byte == b'\r');
        match (self.escape, byte) {
            (Escape::Started, b'[' | b'O') => {
                self.escape = Escape::Inside;
                return Key::Nothing;
            }
            (Escape::Started, _) | (Escape::Inside, 0x40..=0x7e) => {
                self.escape = Escape::None;
                return Key::Nothing;
            }
            (Escape::Inside, _) => return Key::Nothing,
            (Escape::None, _) => {}
        }
        match byte {
            b'\n' if after_return => Key::Nothing,
            b'\r' | b'\n' => Key::Entered,
            CTRL_O => Key::Other,
            0x08 | DELETE => self.remove_one(),
            CTRL_C | CTRL_U => {
                let chars = self.chars();
                self.clear();
                Key::Removed(chars)
            }
            ESCAPE => {
                self.escape = Escape::Started;
                Key::Nothing
            }
            0..0x20 => Key::Nothing,
            _ => self.add(byte),
        }
    }

    fn remove_one(&mut self) -> Key {
        let Some(at) = self.bytes.iter().rposition(|&byte| byte & 0xc0 != 0x80) else {
            return Key::Nothing;
        };
        self.bytes[at..].zeroize();
        self.bytes.truncate(at);
        Key::Removed(1)
    }

    fn add(&mut self, byte: u8) -> Key {
        let continues = byte & 0xc0 == 0x80;
        if !continues {
            let needs = match byte {
                0xf0.. => 4,
                0xe0.. => 3,
                0xc0.. => 2,
                _ => 1,
            };
            self.dropping = self.bytes.len() + needs > LONGEST;
        }
        if self.dropping || self.bytes.len() >= LONGEST {
            return Key::Nothing;
        }
        self.bytes.push(byte);
        if continues { Key::Nothing } else { Key::Added }
    }
}

#[cfg(test)]
mod tests;
