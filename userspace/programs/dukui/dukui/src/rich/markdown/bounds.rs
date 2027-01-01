// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Holds a source to what a reader of Markdown gets through in time.
//!
//! For each line, the parser looks at every list and quote that is open, so
//! a source of ten thousand quotes in one another, and of as many lines
//! after them, takes hours. A line has room for a few on its left, and what
//! goes on past that is left out: no page that anyone writes has it.

use std::borrow::Cow;

/// How many marks of a list or a quote a line can begin with.
const MOST_MARKS: usize = 32;

/// How far in, in blanks, a line with such a mark can begin.
const MOST_BLANKS: usize = 128;

/// `source` with one kind of line end, and with no more to the left of a
/// line than there can be. It has the lines it had.
pub(super) fn tamed(source: &str) -> Cow<'_, str> {
    let source = if source.contains('\r') {
        Cow::Owned(source.replace("\r\n", "\n").replace('\r', "\n"))
    } else {
        Cow::Borrowed(source)
    };
    if !source.split('\n').any(|line| excess(line).is_some()) {
        return source;
    }
    let mut tamed = String::with_capacity(source.len());
    for (number, line) in source.split('\n').enumerate() {
        if number > 0 {
            tamed.push('\n');
        }
        match excess(line) {
            Some((from, to)) => {
                tamed.push_str(&line[..from]);
                tamed.push_str(&line[to..]);
            }
            None => tamed.push_str(line),
        }
    }
    Cow::Owned(tamed)
}

/// The bytes of `line` that are one mark or one blank too many, up to where
/// its words begin.
fn excess(line: &str) -> Option<(usize, usize)> {
    let bytes = line.as_bytes();
    let (mut marks, mut blanks) = (0, 0);
    let mut from = None;
    let mut at = 0;
    while let Some(byte) = bytes.get(at) {
        let next_is_blank = matches!(bytes.get(at + 1), None | Some(b' ' | b'\t'));
        match byte {
            b' ' => blanks += 1,
            // As many as it can stand for.
            b'\t' => blanks += 4,
            b'>' => marks += 1,
            b'-' | b'+' | b'*' | b'.' | b')' if next_is_blank => marks += 1,
            b'0'..=b'9' => {}
            _ => break,
        }
        if from.is_none() && (marks > MOST_MARKS || blanks > MOST_BLANKS) {
            from = Some(at);
        }
        at += 1;
    }
    // Blanks alone are how code is set in.
    from.filter(|_| marks > 0).map(|from| (from, at))
}
