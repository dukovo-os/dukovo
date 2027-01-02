// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `TextDocument` against a `String` (sections 14.6 and 46.1 of the
//! design): random edits give the text the same edits give a `String`, the
//! inverses restore every earlier text, and the edits a document keeps
//! replay to its text. Files round-trip through every encoding and line
//! ending, and a document of 100 MB takes a Replace All of 10,000 ranges.
//! The texts are drawn from a seeded generator, so a failure names a seed
//! that fails again on every run.

#![forbid(unsafe_code)]

// The seeded generator, which draws the same on every machine.
#[path = "../src/rng.rs"]
mod rng;

use std::ops::Range;
use std::time::{Duration, Instant};

use dukui::__private::CommandField;
use dukui::document::{Encoding, LegacyEncoding, LineEnding};
use dukui::{Edit, EditKind, TextDocument};
use rng::Rng;

/// How many random documents each property runs over.
const SEEDS: u64 = 300;

/// The pieces random texts are made of: one-, two-, three- and four-byte
/// characters, and every kind of line break.
const PIECES: [&str; 12] =
    ["a", "b", " ", "é", "ñ", "日", "€", "😀", "\n", "\r\n", "\r", "\u{2028}"];

struct Draw(Rng);

impl Draw {
    fn below(&mut self, end: usize) -> usize {
        usize::try_from(self.0.next_u64() % end as u64).unwrap()
    }

    /// Fewer than `most` pieces.
    fn text(&mut self, most: usize) -> String {
        let pieces = self.below(most);
        (0..pieces).map(|_| PIECES[self.below(PIECES.len())]).collect()
    }

    /// An edit of one to four ranges of `text`, apart and on boundaries,
    /// in any order, with new text of its own.
    fn edit(&mut self, text: &str) -> Edit {
        let boundaries: Vec<usize> =
            text.char_indices().map(|(at, _)| at).chain([text.len()]).collect();
        let count = 1 + self.below(4);
        let mut offsets: Vec<usize> =
            (0..count * 2).map(|_| boundaries[self.below(boundaries.len())]).collect();
        offsets.sort_unstable();
        let mut ranges: Vec<(Range<usize>, String)> =
            offsets.chunks(2).map(|pair| (pair[0]..pair[1], self.text(4))).collect();
        if self.below(2) == 0 {
            ranges.reverse();
        }
        Edit::new(ranges, EditKind::Typing, self.below(2) == 0)
    }
}

/// What the same edit does to a `String`.
fn apply_to_string(text: &mut String, edit: &Edit) {
    let mut ranges: Vec<_> = edit.ranges().to_vec();
    ranges.sort_by_key(|(range, _)| (range.start, range.end));
    for (range, new) in ranges.into_iter().rev() {
        text.replace_range(range, &new);
    }
}

/// The ranges of the lines of `text`, as the text layout breaks them.
fn lines_of(text: &str) -> Vec<Range<usize>> {
    let mut lines = Vec::new();
    let mut start = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((at, character)) = chars.next() {
        let after = at + character.len_utf8();
        let ends = match character {
            '\r' if chars.next_if(|&(_, next)| next == '\n').is_some() => after + 1,
            '\n' | '\r' | '\u{b}' | '\u{c}' | '\u{85}' | '\u{2028}' | '\u{2029}' => after,
            _ => continue,
        };
        lines.push(start..at);
        start = ends;
    }
    lines.push(start..text.len());
    lines
}

#[test]
fn random_edits_match_the_same_edits_to_a_string() {
    for seed in 0..SEEDS {
        let mut draw = Draw(Rng::seeded(seed));
        let mut text = draw.text(120);
        let mut document = TextDocument::from(text.as_str());
        for step in 0..40 {
            let edit = draw.edit(&text);
            apply_to_string(&mut text, &edit);
            document
                .apply(edit)
                .unwrap_or_else(|error| panic!("seed {seed}, step {step}: {error}"));
            assert_eq!(document.to_string(), text, "seed {seed}, step {step}");
            assert_eq!(document.len(), text.len(), "seed {seed}, step {step}");
        }
    }
}

#[test]
fn the_inverses_of_random_edits_restore_every_earlier_text() {
    for seed in 0..SEEDS {
        let mut draw = Draw(Rng::seeded(seed));
        let mut text = draw.text(120);
        let mut document = TextDocument::from(text.as_str());
        let mut undo = Vec::new();
        for step in 0..30 {
            let edit = draw.edit(&text);
            let before = text.clone();
            apply_to_string(&mut text, &edit);
            let inverse = document.apply(edit).unwrap();
            let mut redone = document.clone();
            let redo = redone.apply(inverse.clone()).unwrap();
            assert_eq!(redone.to_string(), before, "seed {seed}, step {step}: undo");
            redone.apply(redo).unwrap();
            assert_eq!(redone.to_string(), text, "seed {seed}, step {step}: redo");
            undo.push((before, inverse));
        }
        while let Some((before, inverse)) = undo.pop() {
            document.apply(inverse).unwrap();
            assert_eq!(document.to_string(), before, "seed {seed}: undoing all");
        }
    }
}

#[test]
fn the_edits_a_document_keeps_replay_to_its_text_from_every_revision() {
    for seed in 0..SEEDS {
        let mut draw = Draw(Rng::seeded(seed));
        let mut text = draw.text(120);
        let mut document = TextDocument::from(text.as_str());
        let mut shown = vec![(document.revision(), text.clone())];
        for _ in 0..40 {
            let edit = draw.edit(&text);
            apply_to_string(&mut text, &edit);
            document.apply(edit).unwrap();
            shown.push((document.revision(), text.clone()));
        }
        for (revision, mut replayed) in shown {
            let edits = document.edits_since(revision).unwrap();
            for edit in edits {
                apply_to_string(&mut replayed, edit);
            }
            assert_eq!(replayed, text, "seed {seed}, from revision {revision}");
        }
    }
}

#[test]
fn lines_paragraphs_and_finds_match_a_string() {
    for seed in 0..SEEDS {
        let mut draw = Draw(Rng::seeded(seed));
        let text = draw.text(150);
        let document = TextDocument::from(text.as_str());
        let expected = lines_of(&text);
        let lines: Vec<_> = document.lines().collect();
        assert_eq!(lines.len(), expected.len(), "seed {seed}");
        for (n, (line, range)) in lines.iter().zip(&expected).enumerate() {
            assert_eq!(*line, &text[range.clone()], "seed {seed}, line {n}");
            assert_eq!(document.line(n).unwrap(), *line, "seed {seed}, line {n}");
        }
        for offset in (0..=text.len()).filter(|&at| text.is_char_boundary(at)) {
            // An offset between the `\r` and the `\n` of one break is no place a cursor takes.
            if let Some(range) =
                expected.iter().find(|range| range.start <= offset && offset <= range.end)
            {
                assert_eq!(document.paragraph(offset), *range, "seed {seed}, offset {offset}");
            }
        }
        let from = draw.below(text.len() + 1);
        let from = (0..=from).rev().find(|&at| text.is_char_boundary(at)).unwrap();
        let pattern = text[from..].chars().take(1 + draw.below(4)).collect::<String>();
        assert_eq!(document.find(&pattern), text.find(&pattern), "seed {seed}, {pattern:?}");
        assert_eq!(document.chunks().collect::<String>(), text, "seed {seed}");
        for at in 0..text.len() + 2 {
            assert_eq!(
                document.is_char_boundary(at),
                text.is_char_boundary(at),
                "seed {seed}, {at}"
            );
        }
    }
}

/// A text of lines made of the pieces that no encoding here lacks, so every
/// line break is the one the file uses.
fn lines_with(draw: &mut Draw, pieces: &[&str], ending: &str) -> String {
    let lines: Vec<String> = (0..=draw.below(5))
        .map(|_| (0..draw.below(8)).map(|_| pieces[draw.below(pieces.len())]).collect())
        .collect();
    lines.join(ending)
}

#[test]
fn every_encoding_and_line_ending_round_trips_a_file() {
    let windows_1252 = Encoding::Legacy(LegacyEncoding::named("windows-1252").unwrap());
    let encodings = [
        (Encoding::Utf8, &PIECES[..8]),
        (Encoding::Utf8Bom, &PIECES[..8]),
        (Encoding::Utf16Le, &PIECES[..8]),
        (Encoding::Utf16Be, &PIECES[..8]),
        // `é` and `ñ` are no valid UTF-8 beside ASCII, so the file reads as what it is.
        (windows_1252, &["a", "b", " ", "é", "ñ"][..]),
    ];
    let endings = [(LineEnding::Lf, "\n"), (LineEnding::CrLf, "\r\n"), (LineEnding::Cr, "\r")];
    for seed in 0..SEEDS {
        let mut draw = Draw(Rng::seeded(seed));
        for (encoding, pieces) in encodings {
            for (ending, written) in endings {
                let typed = lines_with(&mut draw, pieces, "\n");
                let file_text = typed.replace('\n', written);
                let bytes = TextDocument::from(typed.as_str()).encode(encoding, ending).unwrap();
                let decoded = TextDocument::decode(&bytes);
                let label = format!("seed {seed}, {encoding:?}, {ending:?}");
                assert_eq!(decoded.document().to_string(), file_text, "{label}");
                assert!(!decoded.lossy(), "{label}");
                let had_breaks = typed.contains('\n');
                assert_eq!(
                    decoded.line_ending(),
                    if had_breaks { ending } else { LineEnding::Lf },
                    "{label}"
                );
                let kept_encoding =
                    !matches!(encoding, Encoding::Legacy(_)) || !file_text.is_ascii();
                if kept_encoding && !(encoding == Encoding::Utf8 && typed.is_empty()) {
                    assert_eq!(decoded.encoding(), encoding, "{label}");
                }
                let saved =
                    decoded.document().encode(decoded.encoding(), decoded.line_ending()).unwrap();
                assert_eq!(saved, bytes, "{label}: saved again");
            }
        }
    }
}

#[test]
fn a_file_that_mixes_its_endings_is_saved_as_it_was() {
    for seed in 0..SEEDS {
        let mut draw = Draw(Rng::seeded(seed));
        let file: String =
            (0..draw.below(40)).map(|_| ["x", "é", "\n", "\r\n", "\r"][draw.below(5)]).collect();
        let decoded = TextDocument::decode(file.as_bytes());
        let saved = decoded.document().encode(decoded.encoding(), decoded.line_ending()).unwrap();
        assert_eq!(saved, file.as_bytes(), "seed {seed}");
    }
}

#[test]
fn an_emoji_is_refused_by_windows_1252_with_its_offset() {
    let windows_1252 = Encoding::Legacy(LegacyEncoding::named("windows-1252").unwrap());
    let document = TextDocument::from("café ☕ and 😀");
    let error = document.encode(windows_1252, LineEnding::Lf).unwrap_err();
    assert_eq!((error.character(), error.offset(), error.line()), ('☕', 6, 1));
    let mut without = document.clone();
    without.apply(Edit::replace(6..9, "tea")).unwrap();
    let error = without.encode(windows_1252, LineEnding::Lf).unwrap_err();
    assert_eq!((error.character(), error.offset()), ('😀', 14));
    without.apply(Edit::replace(14..18, ":)")).unwrap();
    assert_eq!(without.encode(windows_1252, LineEnding::Lf).unwrap(), b"caf\xE9 tea and :)");
}

#[test]
fn an_edit_is_a_field_an_internal_command_can_carry() {
    fn carried<T: CommandField + Send + 'static>() {}
    carried::<Edit>();
}

#[test]
fn a_replace_all_of_ten_thousand_ranges_in_a_100_megabyte_document_applies_in_one_pass() {
    const LINE: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcde\n";
    const LINES: usize = 100 * 1024 * 1024 / LINE.len();
    const RANGES: usize = 10_000;
    const STRIDE: usize = LINES / RANGES;
    const NEW: &str = "REPLACEMENT";
    let line_start = |line: usize| line * LINE.len();

    let original = TextDocument::from(LINE.repeat(LINES));
    assert_eq!(original.len(), 100 * 1024 * 1024);
    let ranges: Vec<(Range<usize>, String)> = (0..RANGES)
        .map(|n| (line_start(n * STRIDE) + 10..line_start(n * STRIDE) + 16, NEW.to_owned()))
        .collect();
    let mut document = original.clone();

    let started = Instant::now();
    let inverse = document.apply(Edit::new(ranges, EditKind::Replace, true)).unwrap();
    let took = started.elapsed();

    // Ten thousand whole-text copies would take minutes: this bound is loose
    // enough for a busy machine and far below that.
    assert!(took < Duration::from_secs(20), "the Replace All took {took:?}");
    assert_eq!(document.len(), original.len() + RANGES * (NEW.len() - 6));
    assert_eq!(document.find(NEW), Some(10));
    let last = line_start((RANGES - 1) * STRIDE) + (RANGES - 1) * (NEW.len() - 6);
    assert_eq!(document.slice(last..last + 10 + NEW.len()), "0123456789REPLACEMENT");
    assert_eq!(original.slice(10..16), "abcdef", "the document it was cloned from keeps its text");
    assert_eq!(inverse.ranges().len(), RANGES);

    document.apply(inverse).unwrap();
    assert!(document == original, "the inverse restores the text");
}
