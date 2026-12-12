// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the reader asks of the window server (`dukovo_reader_v1`): its
//! words said, its page shown on a braille display, a mark drawn around
//! what it reads, and a thing in a window done, with an argument where
//! the window's program speaks version 2.
//!
//! [`Out`] is what the reader's rules ask through, so that they are
//! tested with no window server; [`Wire`] is the protocol itself.

use display::loan::reader::{Screen, TEXT_MAX};
use reading::Voice;
use window_protocols::accessibility::Action;
use window_protocols::client::{NotSent, Reader};

/// The reader's way to the person and to the windows' programs.
pub trait Out: Voice {
    /// The update of `serial` of the tree of `window` was read.
    fn read(&mut self, window: u32, serial: u32);
    /// Shows `screen` on the braille display.
    fn show(&mut self, screen: &Screen);
    /// Asks the program of `window` to do `action` with its node `node`.
    fn act(&mut self, window: u32, node: u32, action: Action);
    /// Asks the program of `window`, which speaks version 2, to do
    /// `action` with its node `node` and `argument`.
    fn act_on(&mut self, window: u32, node: u32, action: Action, argument: &str);
    /// Has a box drawn around the rectangle `at` (x, y, width, height)
    /// of `window`, or none.
    fn mark(&mut self, window: u32, at: Option<[i32; 4]>);
}

/// `text` in pieces of at most `most` bytes, each cut after a sentence
/// where one ends in it, after a word otherwise, and within a word only
/// when a word alone is longer.
pub fn pieces(text: &str, most: usize) -> Vec<&str> {
    let mut pieces = Vec::new();
    let mut rest = text.trim();
    while rest.len() > most {
        let mut end = most;
        while !rest.is_char_boundary(end) {
            end -= 1;
        }
        // A piece holds a letter at least, however little it may hold.
        if end == 0 {
            end = rest.chars().next().map_or(rest.len(), char::len_utf8);
        }
        let within = &rest[..end];
        let sentence = within
            .rmatch_indices(['.', '!', '?'])
            .map(|(at, _)| at + 1)
            .find(|&at| rest[at..].starts_with(char::is_whitespace));
        let word = within.rfind(char::is_whitespace);
        let cut = sentence.or(word).filter(|&cut| cut > 0).unwrap_or(end);
        pieces.push(rest[..cut].trim_end());
        rest = rest[cut..].trim_start();
    }
    if !rest.is_empty() {
        pieces.push(rest);
    }
    pieces
}

/// The window server, through the reader's object.
#[derive(Debug)]
pub struct Wire {
    reader: Reader,
    /// Whether a request could not be sent: the window server is gone.
    gone: bool,
}

impl Wire {
    /// The way through `reader`.
    pub fn new(reader: Reader) -> Wire {
        Wire { reader, gone: false }
    }

    /// The reader's object, to hear the window server through.
    pub fn reader(&self) -> &Reader {
        &self.reader
    }

    /// Whether the window server is gone.
    pub fn gone(&self) -> bool {
        self.gone
    }

    fn sent(&mut self, sent: Result<(), NotSent>) {
        self.gone |= sent.is_err();
    }

    /// Has `text` said in pieces the window server takes: the first at
    /// once if `now`, and each other after the one before.
    fn speak(&mut self, text: &str, now: bool) {
        for (place, piece) in pieces(text, TEXT_MAX).into_iter().enumerate() {
            let sent = self.reader.say(piece, now && place == 0);
            self.sent(sent);
        }
    }
}

impl Voice for Wire {
    fn say(&mut self, text: &str) {
        self.speak(text, false);
    }

    fn now(&mut self, text: &str) {
        self.speak(text, true);
    }

    fn stop(&mut self) {
        let sent = self.reader.stop();
        self.sent(sent);
    }

    fn faster(&mut self) {
        let sent = self.reader.rate(true);
        self.sent(sent);
    }

    fn slower(&mut self) {
        let sent = self.reader.rate(false);
        self.sent(sent);
    }
}

impl Out for Wire {
    fn read(&mut self, window: u32, serial: u32) {
        let sent = self.reader.read(window, serial);
        self.sent(sent);
    }

    fn show(&mut self, screen: &Screen) {
        let shape = screen.shape;
        let sent = self.reader.show(shape.columns, &screen.rows, (shape.x, shape.y));
        self.sent(sent);
    }

    fn act(&mut self, window: u32, node: u32, action: Action) {
        let sent = self.reader.act(window, node, action);
        self.sent(sent);
    }

    fn act_on(&mut self, window: u32, node: u32, action: Action, argument: &str) {
        let sent = self.reader.act_on(window, node, action, argument);
        self.sent(sent);
    }

    fn mark(&mut self, window: u32, at: Option<[i32; 4]>) {
        let sent = self.reader.mark(window, at);
        self.sent(sent);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_that_fits_is_one_piece() {
        assert_eq!(pieces("Notes, window", 40), ["Notes, window"]);
        assert_eq!(pieces("  ", 40), [] as [&str; 0]);
        assert_eq!(pieces(" padded ", 40), ["padded"]);
    }

    #[test]
    fn long_text_is_cut_after_a_sentence_then_after_a_word_then_within_one() {
        let text = "One sentence here. And a second one that runs on and on";
        assert_eq!(
            pieces(text, 30),
            ["One sentence here.", "And a second one that runs on", "and on"]
        );
        // A full stop within a word ends no sentence.
        assert_eq!(
            pieces("see notes.txt and more.txt now", 20),
            ["see notes.txt and", "more.txt now"]
        );
        assert_eq!(pieces("abcdefghij", 4), ["abcd", "efgh", "ij"]);
        // A letter of several bytes is never cut.
        assert_eq!(pieces("ééé", 3), ["é", "é", "é"]);
        for piece in pieces(&"word. ".repeat(2000), TEXT_MAX) {
            assert!(piece.len() <= TEXT_MAX && piece.ends_with('.'));
        }
    }
}
