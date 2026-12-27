// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! DukUI's editing core, `dukui_text::edit`: what a person does to a text
//! control, laid out in the test fonts. Whatever the text and the keys,
//! clicks and input method events, it never panics, every change it gives
//! fits the text, every selection stays within the text and, once the
//! next intent has read it, on a character's (grapheme cluster's) edges,
//! another view of the text carried through the changes stays within it,
//! and the core passes over its own changes when the text hands them back.
//! The same intents on the same text in a `TextDocument`, which reads its
//! paragraphs from a rope, give the same changes and selections; and a
//! selection made afresh, a text made afresh and changes made elsewhere
//! leave every selection on a character's edges once snapped.
//!
//! The first byte sets the text's direction, whether it wraps, the width
//! it wraps at, and whether the arrows move visually or through the
//! text's order. Each later step is a byte that names it and the bytes
//! of its arguments; text is pieces of a list that holds combining marks,
//! both directions, Thai and Devanagari signs, emoji with their joiners
//! and every kind of line break.

#![forbid(unsafe_code)]
#![no_main]

use std::ops::Range;
use std::time::Duration;

use dukui::{Edit, EditKind, TextDocument};
use dukui_render::geometry::Point;
use dukui_text::edit::{
    Block, Change, ChangeKind, Changes, Composition, Editing, Intent, Layouts, Motion, Movement,
    Selection, Source, Stacked, Unit, graphemes,
};
use dukui_text::{Direction, Fonts, Options, Shaper, TextStyle};
use libfuzzer_sys::fuzz_target;

/// All of a line's width.
const ACROSS: Range<f64> = 0.0..f64::INFINITY;

/// The pieces text is made of.
const PIECES: [&str; 26] = [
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
    "\u{fe0f}",
    "\u{20e3}",
];

/// The most intents one input takes, so that one input stays small work.
const INTENTS_MOST: usize = 64;

/// Bytes read in turn; 0 once they run out.
struct Bytes<'a>(&'a [u8]);

impl Bytes<'_> {
    fn byte(&mut self) -> u8 {
        let Some((&first, rest)) = self.0.split_first() else {
            return 0;
        };
        self.0 = rest;
        first
    }

    fn below(&mut self, bound: usize) -> usize {
        usize::from(self.byte()) % bound.max(1)
    }

    fn text(&mut self, most: usize) -> String {
        (0..self.below(most + 1)).map(|_| PIECES[self.below(PIECES.len())]).collect()
    }

    fn unit(&mut self) -> Unit {
        [Unit::Character, Unit::Word, Unit::Line, Unit::Paragraph, Unit::Document][self.below(5)]
    }

    fn point(&mut self) -> Point {
        Point::new(f64::from(self.byte()) * 1.5 - 20.0, f64::from(self.byte()) - 20.0)
    }

    /// A character boundary of `text` at or before a byte read.
    fn boundary(&mut self, text: &str) -> usize {
        let mut at = self.below(text.len() + 1);
        while !text.is_char_boundary(at) {
            at -= 1;
        }
        at
    }

    /// Up to three selections, which may fall inside characters.
    fn selections(&mut self, text: &str) -> Vec<Selection> {
        (0..self.below(4))
            .map(|_| Selection::new(self.boundary(text), self.boundary(text)))
            .collect()
    }

    /// Changes made elsewhere: sorted, apart, and on character boundaries
    /// of `text`, though they may cut a cluster or a carriage return and
    /// line feed.
    fn elsewhere(&mut self, text: &str) -> Changes {
        let mut cuts: Vec<usize> = (0..self.below(4) * 2).map(|_| self.boundary(text)).collect();
        cuts.sort_unstable();
        let changes = cuts
            .chunks_exact(2)
            .map(|pair| Change { range: pair[0]..pair[1], text: self.text(2) })
            .collect();
        Changes { changes, kind: ChangeKind::Replace, starts_new_step: true }
    }

    fn intent(&mut self, len: usize) -> Intent {
        match self.below(16) {
            0..=2 => Intent::Type(self.text(3)),
            3 => Intent::Commit { text: self.text(2), kind: ChangeKind::InputMethod },
            4 => {
                let text = self.text(3);
                let at = self.below(text.len() + 3);
                let cursor = (self.byte() % 2 == 0).then(|| at..at + self.below(3));
                Intent::Compose(Composition { text, cursor })
            }
            5 => Intent::DeleteBackward(self.unit()),
            6 => Intent::DeleteForward(self.unit()),
            7 => Intent::DeleteAround { before: self.below(5), after: self.below(5) },
            8 => Intent::Paste(self.text(4)),
            9 => Intent::Cut,
            10 => {
                let changes = (0..self.below(4))
                    .map(|_| {
                        let start = self.below(len + 5);
                        let end = start + self.below(7);
                        Change { range: start..end, text: self.text(2) }
                    })
                    .collect();
                Intent::Replace(changes, ChangeKind::Replace)
            }
            11 | 12 => {
                let motion = match self.below(12) {
                    0 => Motion::Left,
                    1 => Motion::Right,
                    2 => Motion::WordLeft,
                    3 => Motion::WordRight,
                    4 => Motion::LineStart,
                    5 => Motion::LineEnd,
                    6 => Motion::Up,
                    7 => Motion::Down,
                    8 => Motion::PageUp(f64::from(self.byte())),
                    9 => Motion::PageDown(f64::from(self.byte())),
                    10 => Motion::Start,
                    _ => Motion::End,
                };
                Intent::Move { motion, extend: self.byte() % 2 == 0 }
            }
            13 => Intent::Select(self.unit(), self.below(len + 5)),
            14 => Intent::Place { at: self.point(), extend: self.byte() % 3 == 0 },
            _ if self.byte() % 2 == 0 => Intent::SelectAll,
            _ => Intent::Drag { to: self.point() },
        }
    }
}

/// Checks `changes` are sorted, apart, and fit `text`.
fn check_fits(changes: &Changes, text: &str) {
    let mut end = 0;
    for change in &changes.changes {
        let range = &change.range;
        assert!(range.start >= end && range.start <= range.end, "{changes:?}");
        assert!(range.end <= text.len(), "{changes:?} past {}", text.len());
        assert!(text.is_char_boundary(range.start) && text.is_char_boundary(range.end));
        end = range.end;
    }
}

/// Checks `editing`'s selections are on characters' edges once the next
/// intent has read `source`, and that its caret and highlights are found.
fn check_on_boundaries(editing: &Editing, source: &dyn Source, layouts: &mut Stacked) {
    let mut probe = editing.clone();
    let ended = Intent::Compose(Composition::default());
    probe.act(ended, source, &mut layouts.over(source, &probe.splice()), Duration::ZERO);
    check_snapped(&probe, source, layouts);
}

/// Checks `editing`'s selections are on characters' edges of `source`,
/// and that its caret and highlights are found.
fn check_snapped(editing: &Editing, source: &dyn Source, layouts: &mut Stacked) {
    let splice = editing.splice();
    let mut over = layouts.over(source, &splice);
    let mut bounds = vec![source.len()];
    for Block { range, laid, .. } in over.band(0.0..f64::INFINITY, ACROSS) {
        bounds.push(range.start);
        bounds.extend(laid.character_ends().into_iter().map(|end| range.start + end));
    }
    for selection in editing.selections() {
        for offset in [selection.anchor, selection.head] {
            assert!(bounds.contains(&offset), "{offset} is inside a character of the text");
        }
    }
    let caret = editing.caret(source, &mut over);
    assert!(caret.origin.x.is_finite() && caret.origin.y.is_finite());
    for rect in editing.highlights(&mut over, -100.0..1000.0, ACROSS) {
        assert!(rect.origin.x.is_finite() && rect.size.width >= 0.0);
    }
}

/// Checks `editing`'s selections are on characters' edges of `text`, as
/// its grapheme clusters have them, while a composition may show.
fn check_graphemes(editing: &Editing, text: &str) {
    let bounds = graphemes(text);
    for selection in editing.selections() {
        for offset in [selection.anchor, selection.head] {
            assert!(bounds.binary_search(&offset).is_ok(), "{offset} is inside a character");
        }
    }
}

/// A text, the same text in a `TextDocument`, and the layouts of each,
/// which the same reads keep alike: a paragraph not yet laid out counts as
/// one line, so what the layouts know steers Page Up and Page Down.
struct Texts {
    text: String,
    document: TextDocument,
    layouts: Stacked,
    kept: Stacked,
}

impl Texts {
    /// Runs `check` on the text and on the document, each with its layouts.
    fn check(&mut self, check: impl Fn(&dyn Source, &mut Stacked)) {
        check(&self.text, &mut self.layouts);
        check(&self.document, &mut self.kept);
    }

    /// Makes `changes` to both.
    fn change(&mut self, changes: &Changes) {
        changes.apply(&mut self.text);
        self.document.apply(edit_of(changes)).expect("the changes fit the document");
        assert_eq!(self.document.to_string(), self.text);
        self.layouts.changed(&self.text, changes);
        self.kept.changed(&self.document, changes);
    }
}

/// `changes` as the edit a `TextDocument` takes.
fn edit_of(changes: &Changes) -> Edit {
    let ranges = changes.changes.iter().map(|change| (change.range.clone(), change.text.clone()));
    Edit::new(ranges.collect(), EditKind::Replace, changes.starts_new_step)
}

fuzz_target!(|data: &[u8]| {
    let mut bytes = Bytes(data);
    let flags = bytes.byte();
    let direction = if flags & 1 == 0 { Direction::LeftToRight } else { Direction::RightToLeft };
    let width = (flags & 2 != 0).then(|| 20.0 + f64::from(bytes.byte()));
    let movement = if flags & 4 == 0 { Movement::Visual } else { Movement::Logical };
    let options = Options { direction, ..Options::default() };
    let shaper = Shaper::new(Fonts::for_tests());
    let text = bytes.text(24);
    let mut texts = Texts {
        document: TextDocument::from(text.as_str()),
        text,
        layouts: Stacked::new(shaper.clone(), TextStyle::body(), options.clone(), width, 1.0),
        kept: Stacked::new(shaper, TextStyle::body(), options, width, 1.0),
    };
    let mut editing = Editing::new(movement);
    let mut now = Duration::ZERO;
    for _ in 0..INTENTS_MOST {
        if bytes.0.is_empty() {
            break;
        }
        now += Duration::from_millis(u64::from(bytes.byte()) * 4);
        match bytes.below(20) {
            17 => {
                editing.select(bytes.selections(&texts.text), &texts.text);
                texts.check(|source, layouts| check_snapped(&editing, source, layouts));
                continue;
            }
            18 => {
                let fresh = bytes.text(24);
                editing.reset(&texts.text, &fresh);
                texts.document = TextDocument::from(fresh.as_str());
                texts.text = fresh;
                texts.layouts.forget();
                texts.kept.forget();
                texts.check(|source, layouts| check_snapped(&editing, source, layouts));
                continue;
            }
            19 => {
                let changes = bytes.elsewhere(&texts.text);
                texts.change(&changes);
                if bytes.byte() % 2 == 0 {
                    editing.select_changed(&changes);
                } else {
                    editing.applied(&changes);
                }
                editing.snap(&texts.text);
                check_graphemes(&editing, &texts.text);
                texts.check(|source, layouts| check_on_boundaries(&editing, source, layouts));
                continue;
            }
            _ => {}
        }
        let intent = bytes.intent(texts.text.len());
        let before = editing.clone();
        let mut on_document = editing.clone();
        let splice = before.splice();
        let changes = editing.act(
            intent.clone(),
            &texts.text,
            &mut texts.layouts.over(&texts.text, &splice),
            now,
        );
        let document_changes = on_document.act(
            intent,
            &texts.document,
            &mut texts.kept.over(&texts.document, &splice),
            now,
        );
        assert_eq!(changes, document_changes, "a document reads as its text does");
        assert_eq!(on_document.selections(), editing.selections());
        if let Some(changes) = &changes {
            check_fits(changes, &texts.text);
            texts.change(changes);
            let mut other = before;
            other.applied(changes);
            for selection in other.selections() {
                assert!(selection.anchor.max(selection.head) <= texts.text.len());
            }
            let mut again = editing.clone();
            again.rebased(std::slice::from_ref(changes));
            assert_eq!(again.selections(), editing.selections());
            texts.check(|source, layouts| check_on_boundaries(&other, source, layouts));
        }
        for selection in editing.selections() {
            for offset in [selection.anchor, selection.head] {
                assert!(offset <= texts.text.len() && texts.text.is_char_boundary(offset));
            }
        }
        texts.check(|source, layouts| check_on_boundaries(&editing, source, layouts));
    }
});
