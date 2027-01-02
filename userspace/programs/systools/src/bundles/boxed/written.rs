// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a box writes to the person's terminal: its text, and of the control
//! sequences those that change nothing but what the terminal shows
//! ([`Written`]).
//!
//! A terminal does more for a program than show text. It puts text on the
//! clipboard (`OSC 52`), and types answers for the program to read, some of
//! them words that a program chose, such as the window's title. A program
//! that ends before its answer comes leaves it to be read by the person's
//! shell. So a sequence passes whole and known, or not at all:
//!
//! - of the operating system commands (OSC) the title, the colors, links,
//!   the marks around prompts, how far a program is, and what it names for
//!   the screen reader ([`command_passes`]);
//! - no device control string (DCS), and none of the strings that no
//!   standard gives a meaning (APC, PM, SOS);
//! - every other sequence but those that move the window, print, or have the
//!   terminal say its title or what is on the screen ([`control_passes`]).
//!
//! What passes is UTF-8 with no C1 control, which some terminals take for
//! the start of a sequence. Where a program in a box draws wrongly and draws
//! well outside, try it with its sequence added here.

/// The longest sequence that passes: a link's address has a few thousand
/// letters at most.
const LONGEST: usize = 4096;

const ESC: u8 = 0x1b;
const BEL: u8 = 0x07;
/// They end a sequence that is not whole.
const CANCEL: [u8; 2] = [0x18, 0x1a];
/// Asks for the answer that a terminal's settings hold (ENQ).
const ENQUIRY: u8 = 0x05;

/// Where in what a program writes the next byte is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum At {
    #[default]
    Text,
    /// In a character of this many bytes.
    Character(usize),
    /// After ESC.
    Escape,
    /// In a control sequence (CSI).
    Control,
    /// In an operating system command, or after an ESC in one.
    Command { escape: bool },
    /// In a string that does not pass, which BEL ends too if it was a
    /// command, or after an ESC in one.
    Dropped { command: bool, escape: bool },
}

/// Reads what a box writes, and gives what of it goes to the terminal.
#[derive(Debug, Default)]
pub(super) struct Written {
    at: At,
    /// The character or sequence that is not whole yet.
    held: Vec<u8>,
}

impl Written {
    /// What of `bytes`, and of what was held before them, goes to the
    /// terminal.
    pub(super) fn pass(&mut self, bytes: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(bytes.len());
        for &byte in bytes {
            self.take(byte, &mut out);
        }
        out
    }

    fn take(&mut self, byte: u8, out: &mut Vec<u8>) {
        match self.at {
            At::Text => self.text(byte, out),
            At::Character(length) => self.character(byte, length, out),
            // A terminal ends a sequence at these, and begins another at ESC.
            At::Escape | At::Control if CANCEL.contains(&byte) => self.at = At::Text,
            At::Escape | At::Control if byte == ESC => self.begin(),
            // It acts on other control characters at once, and goes on.
            At::Escape | At::Control if byte < 0x20 => out.extend(shown(byte)),
            At::Escape => self.escape(byte, out),
            At::Control => self.control(byte, out),
            At::Command { escape } => self.command(byte, escape, out),
            At::Dropped { command, escape } => self.dropped(byte, command, escape, out),
        }
    }

    fn begin(&mut self) {
        self.held = vec![ESC];
        self.at = At::Escape;
    }

    fn text(&mut self, byte: u8, out: &mut Vec<u8>) {
        let length = match byte {
            ESC => return self.begin(),
            0..0x80 => return out.extend(shown(byte)),
            0xc2..=0xdf => 2,
            0xe0..=0xef => 3,
            0xf0..=0xf4 => 4,
            _ => return replaced(out),
        };
        self.held = vec![byte];
        self.at = At::Character(length);
    }

    fn character(&mut self, byte: u8, length: usize, out: &mut Vec<u8>) {
        if !matches!(byte, 0x80..=0xbf) {
            replaced(out);
            self.at = At::Text;
            return self.text(byte, out);
        }
        self.held.push(byte);
        if self.held.len() < length {
            return;
        }
        self.at = At::Text;
        match std::str::from_utf8(&self.held) {
            Ok(text) if text.chars().any(char::is_control) => {}
            Ok(text) => out.extend_from_slice(text.as_bytes()),
            Err(_) => replaced(out),
        }
    }

    fn escape(&mut self, byte: u8, out: &mut Vec<u8>) {
        let first = self.held.len() == 1;
        self.at = match byte {
            b'[' if first => At::Control,
            b']' if first => At::Command { escape: false },
            b'P' | b'X' | b'^' | b'_' if first => At::Dropped { command: false, escape: false },
            0x20..=0x2f => At::Escape,
            0x80.. => {
                self.at = At::Text;
                return self.text(byte, out);
            }
            _ => At::Text,
        };
        // One byte more than any that passes has.
        if self.held.len() < 4 {
            self.held.push(byte);
        }
        if self.at == At::Text && escape_passes(&self.held[1..]) {
            out.append(&mut self.held);
        }
    }

    fn control(&mut self, byte: u8, out: &mut Vec<u8>) {
        // The bytes past the longest are not kept, and it does not pass.
        if self.held.len() <= LONGEST {
            self.held.push(byte);
        }
        match byte {
            0x20..=0x3f => {}
            0x40..=0x7e => {
                self.at = At::Text;
                if self.held.len() <= LONGEST && control_passes(&self.held[2..]) {
                    out.append(&mut self.held);
                }
            }
            // No control sequence has one: what follows is text.
            _ => {
                self.at = At::Text;
                self.text(byte, out);
            }
        }
    }

    fn command(&mut self, byte: u8, escape: bool, out: &mut Vec<u8>) {
        match byte {
            b'\\' if escape => self.end_command(b"\x1b\\", out),
            _ if escape => {
                self.begin();
                self.take(byte, out);
            }
            ESC => self.at = At::Command { escape: true },
            BEL => self.end_command(&[BEL], out),
            _ if CANCEL.contains(&byte) => self.at = At::Text,
            _ if self.held.len() == LONGEST => {
                self.at = At::Dropped { command: true, escape: false };
            }
            _ => self.held.push(byte),
        }
    }

    fn end_command(&mut self, end: &[u8], out: &mut Vec<u8>) {
        self.at = At::Text;
        if std::str::from_utf8(&self.held[2..]).is_ok_and(command_passes) {
            out.append(&mut self.held);
            out.extend_from_slice(end);
        }
    }

    fn dropped(&mut self, byte: u8, command: bool, escape: bool, out: &mut Vec<u8>) {
        match byte {
            b'\\' if escape => self.at = At::Text,
            _ if escape => {
                self.begin();
                self.take(byte, out);
            }
            ESC => self.at = At::Dropped { command, escape: true },
            BEL if command => self.at = At::Text,
            _ if CANCEL.contains(&byte) => self.at = At::Text,
            _ => {}
        }
    }
}

/// A control character of ASCII, or one that shows, if it passes.
fn shown(byte: u8) -> Option<u8> {
    (byte != ENQUIRY).then_some(byte)
}

/// Shows what is no text as a terminal would.
fn replaced(out: &mut Vec<u8>) {
    out.extend_from_slice("\u{fffd}".as_bytes());
}

/// Whether the short sequence passes that is `sequence` after its ESC.
fn escape_passes(sequence: &[u8]) -> bool {
    match sequence {
        [0x30..=0x7e] => true,
        // Which letters the terminal draws, and its test picture. The others
        // of this form leave UTF-8 or make its answers 8-bit.
        [b'(' | b')' | b'*' | b'+' | b'#', 0x30..=0x7e] => true,
        _ => false,
    }
}

/// Whether a control sequence passes, whose parameters and last letter are
/// `sequence`.
fn control_passes(sequence: &[u8]) -> bool {
    let Some((letter, given)) = sequence.split_last() else { return false };
    match letter {
        // xterm's requests of a window: its size in pixels and characters is
        // told, and its title kept and put back. The rest move it, or answer
        // with its title.
        b't' => {
            let first = given.split(|byte| *byte == b';').next().unwrap_or_default();
            matches!(first, b"14" | b"16" | b"18" | b"19" | b"22" | b"23")
        }
        // It prints.
        b'i' => false,
        // The answer tells what the screen shows, what the person had there
        // before the box among it.
        b'y' => !given.contains(&b'*'),
        _ => true,
    }
}

/// Whether the operating system command `command` passes: its number, and
/// after a semicolon what it is given.
fn command_passes(command: &str) -> bool {
    if command.chars().any(char::is_control) {
        return false;
    }
    let (number, given) = command.split_once(';').unwrap_or((command, ""));
    match number {
        // The title, links, the marks around prompts, and the words for the
        // screen reader (ADR 0325).
        "0" | "1" | "2" | "8" | "133" | "7700" => true,
        // The colors, which the terminal tells too, as numbers.
        "4" | "104" => true,
        "10" | "11" | "12" | "17" | "19" | "110" | "111" | "112" | "117" | "119" => true,
        // How far the program is. Other terminals show a notification for
        // the rest of this number.
        "9" => given == "4" || given.starts_with("4;"),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What passes of `text`, given whole and a byte at a time.
    fn pass(text: &str) -> String {
        let whole = Written::default().pass(text.as_bytes());
        let mut written = Written::default();
        let bits: Vec<u8> = text.bytes().flat_map(|byte| written.pass(&[byte])).collect();
        assert_eq!(whole, bits, "{text:?} passes the same in one piece and in many");
        String::from_utf8(whole).unwrap()
    }

    #[test]
    fn text_and_what_a_full_screen_program_draws_with_pass_as_they_are() {
        for text in [
            "two\r\n\tlines\u{7}\u{8} äöü 日本 🦀",
            "\x1b[1;31mred\x1b[0m\x1b[38;2;1;2;3m\x1b[2J\x1b[10;5H\x1b[K",
            "\x1b[?1049h\x1b[?2004h\x1b[?25l\x1b[>1u\x1b[<u\x1b[2 q\x1b[!p",
            "\x1b7\x1b8\x1bM\x1b(0lqk\x1b(B\x1b=\x1b>\x1bc\x1b#8",
            "\x1b]0;a title\x07\x1b]2;ein Titel für ihn\x1b\\",
            "\x1b]8;;https://example.org\x1b\\a link\x1b]8;;\x1b\\",
            "\x1b]4;1;#ff0000\x07\x1b]104\x07\x1b]11;?\x07\x1b]133;A\x07\x1b]7700;Save\x07",
            "\x1b]9;4;1;50\x07",
            // The cursor's place and what the terminal is: programs lay
            // themselves out by the answers.
            "\x1b[6n\x1b[c\x1b[>c\x1b[?2026$p\x1b[18t\x1b[22;0t\x1b[23;0t",
        ] {
            assert_eq!(pass(text), text);
        }
    }

    #[test]
    fn what_sets_or_asks_for_the_clipboard_does_not_pass() {
        for text in [
            "\x1b]52;c;ZWxldmF0ZSBybQ==\x07",
            "\x1b]52;c;ZWxldmF0ZSBybQ==\x1b\\",
            "\x1b]52;c;?\x07",
            "\x1b]052;c;aGk=\x07",
            "\x1b]1337;Copy=:aGk=\x07",
            "\x1b]5522;type=read\x07",
        ] {
            assert_eq!(pass(&format!("a{text}b")), "ab", "{text:?}");
        }
    }

    #[test]
    fn what_the_terminal_answers_with_words_does_not_pass() {
        for text in [
            // The title, and the same with a parameter after it.
            "\x1b[21t",
            "\x1b[20;0t",
            "\x1b[021t",
            // A setting that is said again, and a named capability.
            "\x1bP$qm\x1b\\",
            "\x1bP+q544e\x1b\\",
            // The font, and what the person set as the answer.
            "\x1b]50;?\x07",
            "\x05",
            // A checksum of the screen.
            "\x1b[1;1;1;1;1;1*y",
            // Pictures by the path of a file, and tmux's way past itself.
            "\x1b_Gt=f;L3NlY3JldA==\x1b\\",
            "\x1bPtmux;\x1b\x1b]52;c;aGk=\x07\x1b\\",
            "\x1bXany\x1b\\\x1b^any\x1b\\",
        ] {
            // An end that ends nothing passes, and does nothing or rings.
            let passed = pass(&format!("a{text}b")).replace("\u{1b}\\", "");
            assert_eq!(passed.replace('\u{7}', ""), "ab", "{text:?}");
        }
    }

    #[test]
    fn nothing_moves_the_window_prints_or_leaves_utf_8() {
        for text in
            ["\x1b[3;0;0t", "\x1b[2t", "\x1b[8;1;1t", "\x1b[5i", "\x1b%@", "\x1b G", "\x1b(((((B"]
        {
            assert_eq!(pass(&format!("a{text}b")), "ab", "{text:?}");
        }
    }

    #[test]
    fn a_sequence_hides_in_no_other_way() {
        // C1 controls, which are one character in UTF-8.
        assert_eq!(pass("a\u{9d}52;c;aGk=\u{7}"), "a52;c;aGk=\u{7}");
        assert_eq!(pass("\x1b]0;t\u{9c}\u{9d}52;c;aGk=\x07b"), "b");
        // And as they are in 8-bit sets.
        let passed = Written::default().pass(b"a\x9d52;c;aGk=\x07 \xc3(");
        assert_eq!(passed, "a\u{fffd}52;c;aGk=\u{7} \u{fffd}(".as_bytes());
        // One in the middle of another.
        assert_eq!(pass("\x1b[1\x1b]52;c;aGk=\x07b"), "b");
        assert_eq!(pass("\x1b]0;t\x1b]52;c;aGk=\x07b"), "b");
        assert_eq!(pass("\x1b]0;t\x1b[21tb"), "b");
        assert_eq!(pass("\x1b]0;t\x18\x1b]52;c;aGk=\x07b"), "b");
        // A control character in a sequence is acted on, and the sequence
        // is what it was.
        assert_eq!(pass("\x1b[2\n1tb"), "\nb");
        assert_eq!(pass("\x1b[3\n1mb"), "\n\x1b[31mb");
    }

    #[test]
    fn a_sequence_without_an_end_is_held_and_one_too_long_goes() {
        let mut written = Written::default();
        assert_eq!(written.pass(b"a\x1b]0;half a title"), b"a");
        assert_eq!(written.pass(b" and the rest\x07"), b"\x1b]0;half a title and the rest\x07");
        let long = "x".repeat(LONGEST);
        assert_eq!(pass(&format!("a\x1b]0;{long}\x07b")), "ab");
        assert_eq!(pass(&format!("a\x1b[{}mb", "1;".repeat(LONGEST))), "ab");
        assert_eq!(pass(&format!("a\x1bP{long}\x1b\\b")), "ab");
        assert!(written.held.capacity() <= 2 * LONGEST);
    }
}
