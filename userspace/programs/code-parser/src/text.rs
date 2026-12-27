// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A text in chunks, which an edit changes and a parser reads from: DukUI's
//! rope is of DukUI, and what this process holds it holds within its walls.
//!
//! Each chunk knows its offset and its row, so a place is found by halving,
//! and an edit goes over the list of the chunks once, however many parts it
//! has. A copy shares the chunks. Rows are what tree-sitter counts: lines
//! that end in a line feed, whatever else a text shows as an end of one.
//!
//! A text that colors in the wrong places after an edit has a point here
//! that a new text would not have: `an_edited_text_is_as_a_new_one` looks.

use std::io::{self, Read};
use std::iter;
use std::ops::Range;
use std::rc::Rc;

use dukui_code_protocol::{Malformed, Replace};
use tree_sitter::{InputEdit, Point};

/// About how large a chunk is: small enough to be copied at each keystroke,
/// large enough that a text of 10 MB has a few thousand.
const CHUNK: usize = 4 << 10;

/// Part of a text, never empty.
#[derive(Clone, Debug)]
struct Chunk {
    text: Rc<str>,
    /// Where it starts.
    start: usize,
    /// How many line feeds are before it.
    row: usize,
    /// Where the line starts that it starts in.
    line: usize,
    /// How many line feeds it has, and where in it the line after the last
    /// one starts: an edit moves every chunk after it, and looks into none.
    feeds: usize,
    last: Option<usize>,
}

/// A text.
#[derive(Clone, Debug, Default)]
pub struct Text {
    chunks: Vec<Chunk>,
}

impl From<&str> for Text {
    fn from(text: &str) -> Text {
        let mut chunks = Vec::with_capacity(text.len() / CHUNK + 1);
        cut(text, &mut chunks);
        Text { chunks }
    }
}

impl Text {
    /// Reads `length` bytes.
    ///
    /// # Errors
    ///
    /// What `from` fails with; `ErrorKind::UnexpectedEof` when it has less,
    /// `ErrorKind::InvalidData` for what is no UTF-8.
    pub fn read(mut from: impl Read, length: usize) -> io::Result<Text> {
        let mut chunks = Vec::with_capacity(length / CHUNK + 1);
        let mut buffer = [0; CHUNK];
        let (mut left, mut had) = (length, 0);
        while left > 0 {
            let end = CHUNK.min(had + left);
            from.read_exact(&mut buffer[had..end])?;
            left -= end - had;
            // A character may go on in the next part.
            let whole = match std::str::from_utf8(&buffer[..end]) {
                Ok(_) => end,
                Err(why) if why.error_len().is_none() && left > 0 => why.valid_up_to(),
                Err(_) => return Err(Malformed.into()),
            };
            let text = std::str::from_utf8(&buffer[..whole]).map_err(|_| Malformed)?;
            push(text.into(), &mut chunks);
            buffer.copy_within(whole..end, 0);
            had = end - whole;
        }
        Ok(Text { chunks })
    }

    /// How many bytes it has.
    #[must_use]
    pub fn len(&self) -> usize {
        self.chunks.last().map_or(0, |last| last.start + last.text.len())
    }

    /// Whether it has none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.chunks.is_empty()
    }

    /// How many lines it has.
    #[must_use]
    pub fn lines(&self) -> usize {
        self.chunks.last().map_or(0, |last| last.row + last.feeds) + 1
    }

    /// The chunk that `at` is in; the last one for the end of the text.
    fn chunk(&self, at: usize) -> Option<&Chunk> {
        let next = self.chunks.partition_point(|chunk| chunk.start <= at);
        self.chunks.get(next.checked_sub(1)?)
    }

    /// Bytes from `at` on, not all; none at the end of the text and after.
    #[must_use]
    pub fn rest(&self, at: usize) -> &[u8] {
        let chunk = self.chunk(at);
        chunk.and_then(|chunk| chunk.text.as_bytes().get(at - chunk.start..)).unwrap_or_default()
    }

    /// The bytes in `range`, as far as there are any, in parts.
    pub fn parts(&self, range: Range<usize>) -> impl Iterator<Item = &[u8]> {
        let mut at = range.start;
        iter::from_fn(move || {
            let part = self.rest(at);
            let part = &part[..part.len().min(range.end.saturating_sub(at))];
            at += part.len();
            (!part.is_empty()).then_some(part)
        })
    }

    /// The text in `range`, which lies on characters' bounds.
    #[must_use]
    pub fn slice(&self, range: Range<usize>) -> String {
        let bytes = self.parts(range).collect::<Vec<_>>().concat();
        String::from_utf8_lossy(&bytes).into_owned()
    }

    /// The last character's bound at or before `at`.
    #[must_use]
    pub fn floor(&self, at: usize) -> usize {
        self.chunk(at)
            .map_or(0, |chunk| chunk.start + chunk.text.floor_char_boundary(at - chunk.start))
    }

    /// Where the line starts that `at` is in.
    #[must_use]
    pub fn line_start(&self, at: usize) -> usize {
        let point = self.point(at);
        at.min(self.len()) - point.column
    }

    /// The row of `at`, or of the end, and how many bytes of it are before.
    #[must_use]
    pub fn point(&self, at: usize) -> Point {
        let Some(chunk) = self.chunk(at) else { return Point::default() };
        let within = (at - chunk.start).min(chunk.text.len());
        let before = &chunk.text.as_bytes()[..within];
        let line = last_line(before).map_or(chunk.line, |line| chunk.start + line);
        Point { row: chunk.row + line_feeds(before), column: chunk.start + within - line }
    }

    /// Puts `parts` in their places, and gives what a tree of the text is to
    /// be told, in that order.
    ///
    /// # Errors
    ///
    /// [`Malformed`], and nothing changes, for a part that is not in the text
    /// or is within a character.
    pub fn replace(&mut self, parts: &[Replace<'_>]) -> Result<Vec<InputEdit>, Malformed> {
        let is_bound = |at: usize| at <= self.len() && self.floor(at) == at;
        let mut end = 0;
        for Replace { range, .. } in parts {
            let is_right = end <= range.start && range.start <= range.end;
            if !(is_right && is_bound(range.start) && is_bound(range.end)) {
                return Err(Malformed);
            }
            end = range.end;
        }
        // From the last to the first, each is by the text as it was.
        let edits = parts.iter().rev().map(|part| self.edit(part)).collect();
        self.put(parts);
        Ok(edits)
    }

    pub(crate) fn edit(&self, Replace { range, text }: &Replace<'_>) -> InputEdit {
        let start = self.point(range.start);
        let new_end = match last_line(text.as_bytes()) {
            Some(line) => {
                Point { row: start.row + line_feeds(text.as_bytes()), column: text.len() - line }
            }
            None => Point { row: start.row, column: start.column + text.len() },
        };
        InputEdit {
            start_byte: range.start,
            old_end_byte: range.end,
            new_end_byte: range.start + text.len(),
            start_position: start,
            old_end_position: self.point(range.end),
            new_end_position: new_end,
        }
    }

    fn put(&mut self, parts: &[Replace<'_>]) {
        let had = std::mem::take(&mut self.chunks);
        let mut chunks = Vec::with_capacity(had.len() + 1);
        // What is not in a chunk yet. While it is empty, chunks go over as
        // they are.
        let mut loose = String::new();
        let mut parts = parts.iter().peekable();
        // Up to where the text as it was went over, or was left out.
        let mut at = 0;
        for chunk in had {
            let end = chunk.start + chunk.text.len();
            while let Some(part) = parts.next_if(|part| part.range.start < end) {
                let kept = at.max(chunk.start) - chunk.start..part.range.start - chunk.start;
                loose.push_str(&chunk.text[kept]);
                loose.push_str(part.text);
                at = part.range.end;
            }
            if at >= end {
                continue;
            }
            // A small rest takes the next chunk in, so that a text from which
            // much was taken does not lie about in crumbs.
            if at <= chunk.start && !(1..CHUNK / 2).contains(&loose.len()) {
                cut(&std::mem::take(&mut loose), &mut chunks);
                go_over(chunk, &mut chunks);
            } else {
                loose.push_str(&chunk.text[at.saturating_sub(chunk.start)..]);
            }
        }
        // At the end of the text.
        parts.for_each(|part| loose.push_str(part.text));
        cut(&loose, &mut chunks);
        self.chunks = chunks;
    }
}

/// Puts `text` at the end of `chunks`, in as many as it takes.
fn cut(mut text: &str, chunks: &mut Vec<Chunk>) {
    while !text.is_empty() {
        // Two of a bit more than half are better than one that is full and
        // another that is nearly empty.
        let size = if text.len() <= 2 * CHUNK { text.len() } else { CHUNK };
        let (first, rest) = text.split_at(text.floor_char_boundary(size));
        push(first.into(), chunks);
        text = rest;
    }
}

fn push(text: Rc<str>, chunks: &mut Vec<Chunk>) {
    let (feeds, last) = (line_feeds(text.as_bytes()), last_line(text.as_bytes()));
    go_over(Chunk { text, start: 0, row: 0, line: 0, feeds, last }, chunks);
}

/// Puts a chunk at the end, wherever it was.
fn go_over(chunk: Chunk, chunks: &mut Vec<Chunk>) {
    let (start, row, line) = chunks.last().map_or((0, 0, 0), |before| {
        let line = before.last.map_or(before.line, |line| before.start + line);
        (before.start + before.text.len(), before.row + before.feeds, line)
    });
    chunks.push(Chunk { start, row, line, ..chunk });
}

fn line_feeds(bytes: &[u8]) -> usize {
    bytes.iter().map(|&byte| usize::from(byte == b'\n')).sum()
}

/// Where the last line starts that starts in `bytes`.
fn last_line(bytes: &[u8]) -> Option<usize> {
    Some(bytes.iter().rposition(|&byte| byte == b'\n')? + 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Random;

    /// What it must be, said slowly.
    fn hold(text: &Text, model: &str) {
        assert_eq!(text.slice(0..text.len()), model);
        assert_eq!(text.len(), model.len());
        for at in (0..=model.len()).step_by(97).chain([model.len()]) {
            let before = &model.as_bytes()[..at];
            let line = last_line(before).unwrap_or(0);
            let point = Point { row: line_feeds(before), column: at - line };
            assert_eq!(text.point(at), point, "{at}");
            assert_eq!(text.floor(at), model.floor_char_boundary(at), "{at}");
            assert_eq!(text.line_start(at), line);
        }
        assert!(text.chunks.iter().all(|chunk| (1..=2 * CHUNK).contains(&chunk.text.len())));
    }

    #[test]
    fn an_edited_text_is_as_a_new_one() {
        let mut random = Random(7);
        let long: String = (0..4000).flat_map(|line| [line.to_string(), " äöü\n".into()]).collect();
        for start in ["", "a", "é\n\n", &long, &"x".repeat(9 * CHUNK)] {
            let (mut text, mut model) = (Text::from(start), start.to_owned());
            hold(&text, &model);
            for _ in 0..25 {
                let mut bounds: Vec<usize> = (0..2 * random.up_to(4))
                    .map(|_| model.floor_char_boundary(random.up_to(model.len() + 1)))
                    .collect();
                bounds.sort_unstable();
                let news =
                    ["", "\n", "ß", "word", &long[..long.floor_char_boundary(random.up_to(400))]];
                let parts: Vec<Replace<'_>> = bounds
                    .chunks(2)
                    .map(|pair| {
                        let end = if random.up_to(2) == 0 { pair[1] } else { pair[0] };
                        let new = news[random.up_to(news.len())];
                        Replace { range: pair[0]..end, text: new }
                    })
                    .collect();
                let before = text.clone();
                text.replace(&parts).unwrap();
                hold(&before, &model);
                for part in parts.iter().rev() {
                    model.replace_range(part.range.clone(), part.text);
                }
                hold(&text, &model);
            }
        }
    }

    #[test]
    fn an_edit_out_of_the_text_or_within_a_character_changes_nothing() {
        let mut text = Text::from("aäb");
        for range in [2..3, 0..2, 4..5, 5..5] {
            assert!(text.replace(&[Replace { range, text: "x" }]).is_err());
        }
        let apart = |start, end| Replace { range: start..end, text: "x" };
        assert!(text.replace(&[apart(1, 3), apart(0, 1)]).is_err());
        assert_eq!(text.slice(0..9), "aäb");
    }

    #[test]
    fn a_text_is_read_whole_or_not_at_all() {
        let long = "aé€😀".repeat(3000);
        let read = Text::read(long.as_bytes(), long.len()).unwrap();
        hold(&read, &long);
        hold(&Text::read(&b""[..], 0).unwrap(), "");
        for (bytes, length) in [(&b"abc"[..], 4), (b"ab\xff", 3), (b"ab\xc3", 3), (b"a\xc3b", 3)] {
            assert!(Text::read(bytes, length).is_err());
        }
    }
}
