// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Random intents on random text keep the selections in range and on
//! grapheme boundaries, and the changes the core gives fit the text and
//! carry another view's selections as the core's own, and the layouts kept
//! across them are those a fresh layout gives; and a key typed into a long
//! document reads and lays out only the paragraphs it touches.

use std::ops::Range;
use std::time::Duration;

use dukui_render::geometry::Point;

use super::{ACROSS, LINE, boundaries};
use crate::edit::segment::SEGMENTED;
use crate::edit::{
    Block, Change, ChangeKind, Changes, Composition, Editing, Intent, Layouts, Motion, Movement,
    Selection, Source, Splice, Stacked, Unit, map, map_selections,
};
use crate::{Direction, Fonts, Options, Shaper, TextStyle};

/// splitmix64: a small generator, the same on every machine for a seed.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn below(&mut self, bound: usize) -> usize {
        usize::try_from(self.next() % u64::try_from(bound.max(1)).unwrap_or(1)).unwrap_or(0)
    }

    fn pick<'a>(&mut self, from: &[&'a str]) -> &'a str {
        from[self.below(from.len())]
    }
}

/// Pieces of text that test the rules: combining marks alone and on a
/// letter, both directions, Thai and Devanagari signs, emoji with their
/// joiners, skin tones and flags, and every kind of line break.
const PIECES: [&str; 24] = [
    "a",
    "Z",
    " ",
    "é",
    "e\u{301}",
    "\u{301}",
    "ש",
    "م",
    "ก",
    "\u{e35}",
    "क",
    "\u{93f}",
    "\u{94d}",
    "\u{1f44d}",
    "\u{1f3fd}",
    "\u{200d}",
    "\u{1f1eb}",
    "\n",
    "\r\n",
    "\r",
    "\u{2028}",
    "日",
    ".",
    "1",
];

fn text(rng: &mut Rng, pieces: usize) -> String {
    (0..pieces).map(|_| rng.pick(&PIECES)).collect()
}

fn unit(rng: &mut Rng) -> Unit {
    [Unit::Character, Unit::Word, Unit::Line, Unit::Paragraph, Unit::Document][rng.below(5)]
}

fn intent(rng: &mut Rng, len: usize) -> Intent {
    let point = |rng: &mut Rng| {
        let x = rng.below(300) as f64 - 20.0;
        let y = rng.below(200) as f64 - 20.0;
        Point::new(x, y)
    };
    match rng.below(16) {
        0..=2 => {
            let pieces = 1 + rng.below(2);
            Intent::Type(text(rng, pieces))
        }
        3 => Intent::Commit { text: text(rng, 1), kind: ChangeKind::InputMethod },
        4 => {
            let composed = if rng.below(4) == 0 { String::new() } else { text(rng, 2) };
            let at = rng.below(composed.len() + 2);
            let cursor = (rng.below(2) == 0).then_some(at..at + rng.below(2));
            Intent::Compose(Composition { text: composed, cursor })
        }
        5 => Intent::DeleteBackward(unit(rng)),
        6 => Intent::DeleteForward(unit(rng)),
        7 => Intent::DeleteAround { before: rng.below(4), after: rng.below(4) },
        8 => {
            let pieces = rng.below(4);
            Intent::Paste(text(rng, pieces))
        }
        9 => Intent::Cut,
        10 => {
            let changes = (0..rng.below(3))
                .map(|_| {
                    let start = rng.below(len + 4);
                    let end = start + rng.below(6);
                    let pieces = rng.below(2);
                    Change { range: start..end, text: text(rng, pieces) }
                })
                .collect();
            Intent::Replace(changes, ChangeKind::Replace)
        }
        11 | 12 => {
            let motions = [
                Motion::Left,
                Motion::Right,
                Motion::WordLeft,
                Motion::WordRight,
                Motion::LineStart,
                Motion::LineEnd,
                Motion::Up,
                Motion::Down,
                Motion::PageUp(40.0),
                Motion::PageDown(40.0),
                Motion::Start,
                Motion::End,
            ];
            Intent::Move { motion: motions[rng.below(motions.len())], extend: rng.below(2) == 0 }
        }
        13 => Intent::Select(unit(rng), rng.below(len + 4)),
        14 => Intent::Place { at: point(rng), extend: rng.below(3) == 0 },
        _ => {
            if rng.below(2) == 0 {
                Intent::SelectAll
            } else {
                Intent::Drag { to: point(rng) }
            }
        }
    }
}

/// Checks `changes` are sorted, apart, and fit `text`.
fn assert_fits(changes: &Changes, text: &str) {
    let mut end = 0;
    for change in &changes.changes {
        let range = &change.range;
        assert!(range.start >= end && range.start <= range.end, "{changes:?}");
        assert!(range.end <= text.len(), "{changes:?} past {}", text.len());
        assert!(text.is_char_boundary(range.start) && text.is_char_boundary(range.end));
        assert!(!range.is_empty() || !change.text.is_empty(), "a change that changes nothing");
        end = range.end;
    }
}

/// Checks every selection of `editing` is on a grapheme boundary of
/// `text`, once the next intent has read the text.
fn assert_on_boundaries(editing: &Editing, text: &str, layouts: &mut Stacked, intent: &Intent) {
    let splice = editing.splice();
    let layouts = &mut layouts.over(&text, &splice);
    let mut probe = editing.clone();
    probe.act(Intent::Compose(Composition::default()), &text, layouts, Duration::ZERO);
    let bounds = boundaries(text);
    for selection in probe.selections() {
        for offset in [selection.anchor, selection.head] {
            assert!(
                bounds.binary_search(&offset).is_ok() || offset == text.len(),
                "{offset} is not a boundary of {text:?} after {intent:?}: {:?}",
                probe.selections()
            );
        }
    }
    let _ = probe.caret(&text, layouts);
    let _ = probe.highlights(layouts, -100.0..1000.0, ACROSS);
}

/// Checks that the layouts `kept` across changes give each paragraph of
/// `text` the text and the top that `fresh`, made for the text as it is,
/// gives it.
fn assert_as_fresh(kept: &mut Stacked, fresh: &mut Stacked, text: &str, splice: &Splice) {
    let mut kept = kept.over(&text, splice);
    let mut fresh = fresh.over(&text, splice);
    let mut at = 0;
    loop {
        let paragraph = text.paragraph(at);
        let block = kept.block(at, false);
        let wanted = fresh.block(at, false);
        assert_eq!(block.range, paragraph);
        let of = |block: &Block| (block.laid.text().to_owned(), block.at);
        assert_eq!(of(&block), of(&wanted), "{paragraph:?} of {text:?}");
        assert_eq!(kept.block_at(Point::new(0.0, block.at.y + 0.5)).range, paragraph);
        let gap = text.break_at(paragraph.end);
        if gap == 0 {
            break;
        }
        at = paragraph.end + gap;
    }
    assert_eq!(kept.size(), fresh.size());
}

#[test]
fn random_intents_keep_selections_on_boundaries_and_changes_consistent() {
    let shaper = Shaper::new(Fonts::for_tests());
    for seed in 0..100 {
        let mut rng = Rng(seed);
        let direction =
            if rng.below(3) == 0 { Direction::RightToLeft } else { Direction::LeftToRight };
        let width = (rng.below(2) == 0).then(|| 30.0 + rng.below(150) as f64);
        let options = Options { direction, ..Options::default() };
        let fresh = || Stacked::new(shaper.clone(), TextStyle::body(), options.clone(), width, 1.0);
        let mut layouts = fresh();
        let movement = if rng.below(2) == 0 { Movement::Visual } else { Movement::Logical };
        let pieces = rng.below(20);
        let mut text = text(&mut rng, pieces);
        let mut editing = Editing::new(movement);
        let mut now = Duration::ZERO;
        for _ in 0..80 {
            now += Duration::from_millis(rng.below(700) as u64);
            let intent = intent(&mut rng, text.len());
            let before = editing.clone();
            let splice = editing.splice();
            let changes =
                editing.act(intent.clone(), &text, &mut layouts.over(&text, &splice), now);
            if let Some(changes) = &changes {
                assert_fits(changes, &text);
                changes.apply(&mut text);
                layouts.changed(&text, changes);
                // Another view of the text, carried through the changes.
                let mut other = before.clone();
                other.applied(changes);
                for selection in other.selections() {
                    assert!(selection.anchor <= text.len() && selection.head <= text.len());
                }
                // The core knows its own changes when the value hands them
                // back.
                let mut again = editing.clone();
                again.rebased(std::slice::from_ref(changes));
                assert_eq!(again.selections(), editing.selections(), "seed {seed}: {intent:?}");
                assert_on_boundaries(&other, &text, &mut layouts, &intent);
            }
            for selection in editing.selections() {
                assert!(selection.head <= text.len() && text.is_char_boundary(selection.head));
                assert!(selection.anchor <= text.len() && text.is_char_boundary(selection.anchor));
            }
            assert_on_boundaries(&editing, &text, &mut layouts, &intent);
            assert_as_fresh(&mut layouts, &mut fresh(), &text, &editing.splice());
        }
    }
}

#[test]
fn mapping_keeps_offsets_in_order() {
    let mut rng = Rng(7);
    for _ in 0..500 {
        let mut changes = Vec::new();
        let mut at = 0;
        for _ in 0..rng.below(5) {
            let start = at + rng.below(4);
            let end = start + rng.below(4);
            changes.push(Change { range: start..end, text: "x".repeat(rng.below(4)) });
            at = end;
        }
        let mut last = (0, 0);
        for offset in 0..at + 4 {
            let mapped = (map(offset, &changes, false), map(offset, &changes, true));
            assert!(mapped.0 >= last.0 && mapped.1 >= last.1, "{changes:?} at {offset}");
            assert!(mapped.0 <= mapped.1);
            last = mapped;
        }
        let marks: Vec<Selection> = (0..rng.below(6))
            .map(|_| Selection::new(rng.below(at + 4), rng.below(at + 4)))
            .collect();
        for after_insertions in [false, true] {
            let mut walked = marks.clone();
            map_selections(&mut walked, &changes, after_insertions);
            for (mark, walked) in marks.iter().zip(&walked) {
                let one = |offset| map(offset, &changes, after_insertions);
                assert_eq!((walked.anchor, walked.head), (one(mark.anchor), one(mark.head)));
            }
        }
    }
}

/// A long document's layouts: a paragraph to a line, each laid out when
/// asked for, counting what the core asks for.
struct Long<'t> {
    shaper: &'t Shaper,
    starts: &'t [usize],
    text: &'t str,
    asked: usize,
}

impl Long<'_> {
    fn index(&self, offset: usize) -> usize {
        self.starts.partition_point(|&start| start <= offset).saturating_sub(1)
    }
}

/// Moves the paragraph starts of a text of line feeds on through
/// `changes`, which split or join paragraphs where they hold line feeds.
fn moved(starts: &mut Vec<usize>, changes: &Changes) {
    for change in changes.changes.iter().rev() {
        let Range { start, end } = change.range;
        let gone =
            starts.partition_point(|&at| at <= start)..starts.partition_point(|&at| at <= end);
        let shift = change.text.len() as isize - change.range.len() as isize;
        let after = gone.start;
        starts.drain(gone);
        for at in &mut starts[after..] {
            *at = at.saturating_add_signed(shift);
        }
        let new: Vec<usize> =
            change.text.match_indices('\n').map(|(at, _)| start + at + 1).collect();
        starts.splice(after..after, new);
    }
}

impl Long<'_> {
    fn line(&mut self, index: usize) -> Block {
        self.asked += 1;
        let range = self.text.paragraph(self.starts[index]);
        let laid = self.shaper.layout(
            &self.text[range.clone()],
            &TextStyle::body(),
            &Options::default(),
            None,
            1.0,
        );
        Block::whole(range, laid, index, index as f64 * LINE)
    }
}

impl Layouts for Long<'_> {
    fn block(&mut self, offset: usize, _: bool) -> Block {
        self.line(self.index(offset))
    }

    fn block_at(&mut self, at: Point) -> Block {
        self.line(((at.y / LINE).max(0.0) as usize).min(self.starts.len() - 1))
    }

    fn beside(&mut self, block: &Block, down: bool, _: f64) -> Option<Block> {
        if down { self.after(block) } else { self.before(block) }
    }

    fn after(&mut self, block: &Block) -> Option<Block> {
        (block.paragraph + 1 < self.starts.len()).then(|| self.line(block.paragraph + 1))
    }

    fn before(&mut self, block: &Block) -> Option<Block> {
        block.paragraph.checked_sub(1).map(|index| self.line(index))
    }

    fn band(&mut self, down: Range<f64>, _: Range<f64>) -> Vec<Block> {
        vec![self.block_at(Point::new(0.0, down.start))]
    }
}

#[test]
fn a_key_in_a_ten_megabyte_document_reads_only_its_paragraphs() {
    let line = "The quick brown fox jumps over the lazy dog, again and again, line";
    let mut text = String::with_capacity(10 << 20);
    let mut number = 0;
    while text.len() < 10 << 20 {
        text.push_str(&format!("{line} {number:06}\n"));
        number += 1;
    }
    let shaper = Shaper::new(Fonts::for_tests());
    let mut starts: Vec<usize> =
        std::iter::once(0).chain(text.match_indices('\n').map(|(at, _)| at + 1)).collect();
    let mut editing = Editing::default();
    let middle = starts[starts.len() / 2] + 10;
    editing.select(vec![crate::edit::Selection::caret(middle)], &text);
    let typed = |letter: &str| Intent::Type(letter.to_owned());
    let mut keys = Vec::new();
    for letter in "hello world, typed into the middle\nof a long text".split("") {
        if !letter.is_empty() {
            keys.push((120, typed(letter)));
        }
    }
    keys.extend([
        (700, typed(" ")),
        (100, Intent::DeleteBackward(Unit::Character)),
        (100, Intent::DeleteBackward(Unit::Word)),
        (100, Intent::Move { motion: Motion::Up, extend: false }),
        (100, Intent::Move { motion: Motion::Down, extend: true }),
        (100, Intent::Move { motion: Motion::WordRight, extend: false }),
        (100, Intent::Move { motion: Motion::LineEnd, extend: false }),
        (100, Intent::Move { motion: Motion::Right, extend: false }),
        (100, Intent::Move { motion: Motion::PageDown(20.0 * LINE), extend: false }),
        (100, Intent::DeleteForward(Unit::Character)),
        (100, Intent::Paste("pasted".to_owned())),
        (100, Intent::Select(Unit::Word, middle)),
        (100, Intent::Place { at: Point::new(30.0, 5000.0 * LINE), extend: false }),
    ]);
    let mut now = Duration::ZERO;
    let longest = text.lines().map(str::len).max().unwrap_or(0) + 64;
    for (pause, key) in keys {
        now += Duration::from_millis(pause);
        SEGMENTED.with(|count| count.set(0));
        let mut layouts = Long { shaper: &shaper, starts: &starts, text: &text, asked: 0 };
        let changes = editing.act(key.clone(), &text, &mut layouts, now);
        let _ = editing.caret(&text, &mut layouts);
        let asked = layouts.asked;
        let segmented = SEGMENTED.with(std::cell::Cell::get);
        assert!(asked <= 6, "{key:?} laid out {asked} paragraphs");
        assert!(segmented <= 4 * longest, "{key:?} segmented {segmented} bytes");
        if let Some(changes) = changes {
            changes.apply(&mut text);
            moved(&mut starts, &changes);
        }
    }
    assert!(text.contains("The quick hello world, typed into the middle\nof a long brown fox"));
    let wanted: Vec<usize> =
        std::iter::once(0).chain(text.match_indices('\n').map(|(at, _)| at + 1)).collect();
    assert_eq!(starts, wanted, "the test kept its paragraphs");
}
