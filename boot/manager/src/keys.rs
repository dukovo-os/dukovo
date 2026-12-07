// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Keys from the bytes of a serial port (design 3.6.7).
//!
//! A terminal sends an arrow as `ESC [ A` or `ESC O A`, Enter as CR and Esc
//! as a lone ESC byte. [`Decoder`] turns the bytes of one port into
//! [`Key`]s: the program feeds it every byte it reads and tells it how much
//! time has passed, since a lone ESC is only an Esc once [`ESC_WAIT_MS`]
//! have gone by with nothing following it. A sequence the decoder does not
//! know is read to its end and dropped, so that a key the menu has no use
//! for never shows up as text. If a port's keys do the wrong thing, compare
//! the bytes the terminal sends with the cases in this file's tests.

use crate::menu::Key;

/// How long a lone ESC waits for the rest of a sequence before it is Esc.
pub const ESC_WAIT_MS: u32 = 50;

/// Where the decoder is in a sequence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pending {
    /// Between keys.
    Ground,
    /// After ESC.
    Escape,
    /// After `ESC O`.
    Ss3,
    /// Inside `ESC [`: the first number of the parameters, if one came, and
    /// whether a `;` has ended it.
    Csi { first: Option<u16>, later: bool },
}

/// The keys of one serial port.
#[derive(Clone, Debug)]
pub struct Decoder {
    pending: Pending,
    waited_ms: u32,
    after_cr: bool,
}

impl Default for Decoder {
    fn default() -> Self {
        Decoder::new()
    }
}

impl Decoder {
    /// A decoder between keys.
    #[must_use]
    pub const fn new() -> Decoder {
        Decoder { pending: Pending::Ground, waited_ms: 0, after_cr: false }
    }

    /// One byte came from the port; `out` gets each key it completes.
    pub fn feed(&mut self, byte: u8, out: &mut impl FnMut(Key)) {
        let after_cr = core::mem::take(&mut self.after_cr);
        self.waited_ms = 0;
        match self.pending {
            Pending::Ground => self.ground(byte, after_cr, out),
            Pending::Escape => self.after_escape(byte, after_cr, out),
            Pending::Ss3 => {
                self.pending = Pending::Ground;
                out_some(ss3_key(byte), out);
            }
            Pending::Csi { first, later } => self.csi(byte, first, later, out),
        }
    }

    /// `elapsed_ms` passed with no byte: a lone ESC becomes Esc once it has
    /// waited long enough, and a sequence left unfinished is dropped.
    pub fn tick(&mut self, elapsed_ms: u32, out: &mut impl FnMut(Key)) {
        if self.pending == Pending::Ground {
            return;
        }
        self.waited_ms = self.waited_ms.saturating_add(elapsed_ms);
        if self.waited_ms < ESC_WAIT_MS {
            return;
        }
        if self.pending == Pending::Escape {
            out(Key::Esc);
        }
        self.pending = Pending::Ground;
        self.waited_ms = 0;
    }

    fn ground(&mut self, byte: u8, after_cr: bool, out: &mut impl FnMut(Key)) {
        match byte {
            0x1B => self.pending = Pending::Escape,
            b'\r' => {
                self.after_cr = true;
                out(Key::Enter);
            }
            // A terminal that ends Enter with CR LF sends one key.
            b'\n' if after_cr => {}
            b'\n' => out(Key::Enter),
            0x08 | 0x7F => out(Key::Backspace),
            0x20..=0x7E => out(Key::Char(char::from(byte))),
            _ => {}
        }
    }

    fn after_escape(&mut self, byte: u8, after_cr: bool, out: &mut impl FnMut(Key)) {
        match byte {
            b'[' => self.pending = Pending::Csi { first: None, later: false },
            b'O' => self.pending = Pending::Ss3,
            // ESC and then a key that is not a sequence: Esc was meant
            // alone, and the next byte is a key of its own.
            _ => {
                self.pending = Pending::Ground;
                out(Key::Esc);
                self.ground(byte, after_cr, out);
            }
        }
    }

    fn csi(&mut self, byte: u8, first: Option<u16>, later: bool, out: &mut impl FnMut(Key)) {
        match byte {
            b'0'..=b'9' if !later => {
                let number =
                    first.unwrap_or(0).saturating_mul(10).saturating_add(u16::from(byte - b'0'));
                self.pending = Pending::Csi { first: Some(number), later };
            }
            b';' => self.pending = Pending::Csi { first, later: true },
            // The rest of the parameters, and intermediates.
            0x20..=0x3F => {}
            0x40..=0x7E => {
                self.pending = Pending::Ground;
                out_some(csi_key(byte, first), out);
            }
            // A byte that cannot be in a sequence ends it.
            _ => self.pending = Pending::Ground,
        }
    }
}

fn out_some(key: Option<Key>, out: &mut impl FnMut(Key)) {
    if let Some(key) = key {
        out(key);
    }
}

/// The key a final byte names in `ESC [` and `ESC O`: the arrows, Home
/// and End.
fn cursor_key(byte: u8) -> Option<Key> {
    match byte {
        b'A' => Some(Key::Up),
        b'B' => Some(Key::Down),
        b'C' => Some(Key::Right),
        b'D' => Some(Key::Left),
        b'H' => Some(Key::Home),
        b'F' => Some(Key::End),
        _ => None,
    }
}

/// The key of `ESC O <final>`: those, and F4 as `ESC O S`.
fn ss3_key(byte: u8) -> Option<Key> {
    if byte == b'S' { Some(Key::F4) } else { cursor_key(byte) }
}

/// The key of `ESC [ <number> <final>`, the number being the first
/// parameter: the arrows have none, and `~` takes the key from it.
fn csi_key(byte: u8, first: Option<u16>) -> Option<Key> {
    match (byte, first) {
        (b'~', Some(1 | 7)) => Some(Key::Home),
        (b'~', Some(4 | 8)) => Some(Key::End),
        (b'~', Some(3)) => Some(Key::Delete),
        (b'~', Some(14)) => Some(Key::F4),
        (b'~', _) => None,
        _ => cursor_key(byte),
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use super::*;

    fn keys(bytes: &[u8]) -> Vec<Key> {
        let mut decoder = Decoder::new();
        let mut keys = Vec::new();
        for &byte in bytes {
            decoder.feed(byte, &mut |key| keys.push(key));
        }
        keys
    }

    #[test]
    fn arrows_come_as_csi_or_ss3() {
        assert_eq!(keys(b"\x1b[A\x1b[B\x1b[C\x1b[D"), [Key::Up, Key::Down, Key::Right, Key::Left]);
        assert_eq!(keys(b"\x1bOA\x1bOB\x1bOC\x1bOD"), [Key::Up, Key::Down, Key::Right, Key::Left]);
    }

    #[test]
    fn home_end_delete_and_f4_have_both_spellings() {
        assert_eq!(keys(b"\x1b[H\x1b[F\x1bOH\x1bOF"), [Key::Home, Key::End, Key::Home, Key::End]);
        assert_eq!(
            keys(b"\x1b[1~\x1b[4~\x1b[7~\x1b[8~"),
            [Key::Home, Key::End, Key::Home, Key::End]
        );
        assert_eq!(keys(b"\x1b[3~"), [Key::Delete]);
        assert_eq!(keys(b"\x1bOS\x1b[14~"), [Key::F4, Key::F4]);
    }

    #[test]
    fn a_modifier_in_a_sequence_does_not_change_the_key() {
        assert_eq!(keys(b"\x1b[1;5C\x1b[1;2A"), [Key::Right, Key::Up]);
    }

    #[test]
    fn enter_backspace_digits_and_letters_are_keys() {
        assert_eq!(
            keys(b"\r\x7f\x08e7 Z"),
            [
                Key::Enter,
                Key::Backspace,
                Key::Backspace,
                Key::Char('e'),
                Key::Char('7'),
                Key::Char(' '),
                Key::Char('Z'),
            ]
        );
    }

    #[test]
    fn cr_lf_is_one_enter_and_a_lone_lf_is_one_too() {
        assert_eq!(keys(b"\r\n"), [Key::Enter]);
        assert_eq!(keys(b"\n"), [Key::Enter]);
        assert_eq!(keys(b"\r\r\n\n"), [Key::Enter, Key::Enter, Key::Enter]);
    }

    #[test]
    fn a_sequence_nobody_knows_is_dropped_whole() {
        assert_eq!(keys(b"\x1b[5~\x1b[Z\x1b[2;3~a"), [Key::Char('a')]);
        assert_eq!(keys(b"\x1bOZb"), [Key::Char('b')]);
        assert_eq!(keys(&[0xC3, 0xA9, 0x00, 0x07]), []);
    }

    #[test]
    fn a_lone_esc_is_esc_after_the_wait_and_not_before() {
        let mut decoder = Decoder::new();
        let mut keys = Vec::new();
        decoder.feed(0x1B, &mut |key| keys.push(key));
        decoder.tick(ESC_WAIT_MS - 10, &mut |key| keys.push(key));
        assert!(keys.is_empty());
        decoder.tick(10, &mut |key| keys.push(key));
        assert_eq!(keys, [Key::Esc]);
        decoder.tick(1000, &mut |key| keys.push(key));
        assert_eq!(keys, [Key::Esc]);
    }

    #[test]
    fn a_byte_after_esc_restarts_the_wait() {
        let mut decoder = Decoder::new();
        let mut keys = Vec::new();
        decoder.feed(0x1B, &mut |key| keys.push(key));
        decoder.tick(40, &mut |key| keys.push(key));
        decoder.feed(b'[', &mut |key| keys.push(key));
        decoder.tick(40, &mut |key| keys.push(key));
        decoder.feed(b'A', &mut |key| keys.push(key));
        assert_eq!(keys, [Key::Up]);
    }

    #[test]
    fn esc_and_then_a_letter_are_two_keys_and_two_escs_are_two() {
        assert_eq!(keys(b"\x1bx"), [Key::Esc, Key::Char('x')]);
        let mut decoder = Decoder::new();
        let mut seen = Vec::new();
        decoder.feed(0x1B, &mut |key| seen.push(key));
        decoder.feed(0x1B, &mut |key| seen.push(key));
        decoder.tick(ESC_WAIT_MS, &mut |key| seen.push(key));
        assert_eq!(seen, [Key::Esc, Key::Esc]);
    }

    #[test]
    fn a_sequence_cut_short_is_dropped_after_the_wait() {
        let mut decoder = Decoder::new();
        let mut keys = Vec::new();
        decoder.feed(0x1B, &mut |key| keys.push(key));
        decoder.feed(b'[', &mut |key| keys.push(key));
        decoder.tick(ESC_WAIT_MS, &mut |key| keys.push(key));
        decoder.feed(b'A', &mut |key| keys.push(key));
        assert_eq!(keys, [Key::Char('A')]);
    }
}
