// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

mod parts;
mod props;

use std::ops::Range;
use std::sync::Arc;
use std::time::Duration;

use dukui_render::geometry::{Point, Rect};
use icu_segmenter::GraphemeClusterSegmenter;

use super::{
    Block, Change, ChangeKind, Changes, Composition, Editing, Intent, Layouts, Motion, Movement,
    Selection, Source, Stacked, Unit, word_starts,
};
use crate::{Direction, Fonts, Laid, Options, Shaper, TextStyle};

/// A body line's height.
const LINE: f64 = 19.0;

/// All of a line's width.
const ACROSS: Range<f64> = 0.0..f64::INFINITY;

/// A text being edited, laid out a paragraph to a line or for a width,
/// with each change made to it.
struct Ed {
    text: String,
    editing: Editing,
    layouts: Stacked,
    now: Duration,
    made: Vec<Changes>,
}

impl Ed {
    fn new(text: &str) -> Ed {
        Ed::with(text, Direction::LeftToRight, None, Movement::Visual)
    }

    fn rtl(text: &str) -> Ed {
        Ed::with(text, Direction::RightToLeft, None, Movement::Visual)
    }

    fn wrapped(text: &str, width: f64) -> Ed {
        Ed::with(text, Direction::LeftToRight, Some(width), Movement::Visual)
    }

    fn with(text: &str, direction: Direction, width: Option<f64>, movement: Movement) -> Ed {
        let options = Options { direction, ..Options::default() };
        let shaper = Shaper::new(Fonts::for_tests());
        let layouts = Stacked::new(shaper, TextStyle::body(), options, width, 1.0);
        let editing = Editing::new(movement);
        Ed { text: text.to_owned(), editing, layouts, now: Duration::ZERO, made: Vec::new() }
    }

    fn act(&mut self, intent: Intent) -> Option<Changes> {
        let splice = self.editing.splice();
        let mut layouts = self.layouts.over(&self.text, &splice);
        let changes = self.editing.act(intent, &self.text, &mut layouts, self.now);
        if let Some(changes) = &changes {
            changes.apply(&mut self.text);
            self.layouts.changed(&self.text, changes);
            self.made.push(changes.clone());
        }
        changes
    }

    /// The layout of the paragraph that holds `offset`, as the core sees
    /// it.
    fn laid(&mut self, offset: usize) -> Arc<Laid> {
        let splice = self.editing.splice();
        self.layouts.over(&self.text, &splice).block(offset, false).laid
    }

    fn highlights(&mut self, within: Range<f64>) -> Vec<Rect> {
        let splice = self.editing.splice();
        let layouts = &mut self.layouts.over(&self.text, &splice);
        self.editing.highlights(layouts, within, ACROSS)
    }

    fn press(&mut self, motion: Motion) -> usize {
        self.act(Intent::Move { motion, extend: false });
        self.head()
    }

    fn shift(&mut self, motion: Motion) -> usize {
        self.act(Intent::Move { motion, extend: true });
        self.head()
    }

    /// The heads after pressing `motion` `times` times.
    fn walk(&mut self, motion: Motion, times: usize) -> Vec<usize> {
        (0..times).map(|_| self.press(motion)).collect()
    }

    fn head(&self) -> usize {
        self.editing.selections()[0].head
    }

    fn range(&self) -> std::ops::Range<usize> {
        self.editing.selections()[0].range()
    }

    fn at(&mut self, offset: usize) {
        self.editing.select(vec![Selection::caret(offset)], &self.text);
    }

    fn caret(&mut self) -> Rect {
        let splice = self.editing.splice();
        self.editing.caret(&self.text, &mut self.layouts.over(&self.text, &splice))
    }

    fn type_text(&mut self, text: &str) -> Option<Changes> {
        self.act(Intent::Type(text.to_owned()))
    }

    fn later(&mut self, milliseconds: u64) {
        self.now += Duration::from_millis(milliseconds);
    }
}

/// The grapheme boundaries of the whole of `text`.
fn boundaries(text: &str) -> Vec<usize> {
    GraphemeClusterSegmenter::new().segment_str(text).collect()
}

/// Texts of every script the editing core is held to (section 45.7).
const SCRIPTS: [&str; 8] = [
    "Hello",
    "cafe\u{301} na\u{ef}ve",
    "ภาษาไทยง่าย",
    "नमस्ते दुनिया",
    "a\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}b",
    "\u{1f1eb}\u{1f1f7}\u{1f1ef}\u{1f1f5}",
    "\u{1f44d}\u{1f3fd}\u{1f44b}\u{1f3ff}",
    "1\u{fe0f}\u{20e3}#\u{fe0f}\u{20e3}",
];

#[test]
fn left_and_right_move_by_character_in_every_script() {
    for text in SCRIPTS {
        let bounds = boundaries(text);
        let mut ed = Ed::new(text);
        let right = ed.walk(Motion::Right, bounds.len());
        let mut wanted: Vec<usize> = bounds[1..].to_vec();
        wanted.push(text.len());
        assert_eq!(right, wanted, "{text:?}");
        let left = ed.walk(Motion::Left, bounds.len());
        let mut wanted: Vec<usize> = bounds[..bounds.len() - 1].iter().rev().copied().collect();
        wanted.push(0);
        assert_eq!(left, wanted, "{text:?}");
    }
}

#[test]
fn shift_selects_by_character_in_every_script() {
    for text in SCRIPTS {
        let bounds = boundaries(text);
        let mut ed = Ed::new(text);
        ed.shift(Motion::Right);
        ed.shift(Motion::Right);
        assert_eq!(ed.range(), 0..bounds[2], "{text:?}");
        assert_eq!(ed.editing.selected_text(&ed.text).as_deref(), Some(&text[..bounds[2]]));
    }
}

#[test]
fn arabic_and_hebrew_move_the_way_the_arrow_points() {
    for text in ["مرحبا بالعالم", "שלום עולם"] {
        let bounds = boundaries(text);
        let mut ed = Ed::rtl(text);
        let mut x = ed.caret().origin.x;
        for &bound in &bounds[1..] {
            assert_eq!(ed.press(Motion::Left), bound, "{text:?}");
            let now = ed.caret().origin.x;
            assert!(now < x, "{text:?}: Left moved from {x} to {now}");
            x = now;
        }
        assert_eq!(ed.press(Motion::Right), bounds[bounds.len() - 2]);
        assert_eq!(ed.press(Motion::LineStart), 0);
    }
}

#[test]
fn a_paragraph_takes_its_direction_from_its_first_strong_letter() {
    for text in ["مرحبا بالعالم", "שלום עולם"] {
        let bounds = boundaries(text);
        let mut ed = Ed::new(text);
        assert_eq!(ed.press(Motion::Left), bounds[1], "{text:?} in a left-to-right window");
        assert_eq!(ed.press(Motion::Right), 0, "{text:?} in a left-to-right window");
    }
    let mut ed = Ed::rtl("Hello world");
    assert_eq!(ed.press(Motion::Right), 1);
    let mut ed = Ed::new("Hello\n«مرحبا»");
    ed.at(6);
    assert_eq!(ed.press(Motion::Left), 6 + "«".len());
}

#[test]
fn a_change_of_direction_is_crossed_as_it_is_drawn() {
    // "abc " then Hebrew, drawn right to left, then " def".
    let text = "abc שלום def";
    let mut ed = Ed::new(text);
    let mut x = ed.caret().origin.x;
    let mut right = Vec::new();
    for _ in 0..13 {
        right.push(ed.press(Motion::Right));
        let now = ed.caret().origin.x;
        assert!(now > x || ed.head() == text.len(), "Right moved from {x} to {now}");
        x = now;
    }
    assert_eq!(right, [1, 2, 3, 4, 10, 8, 6, 12, 13, 14, 15, 16, 16]);
    let left = ed.walk(Motion::Left, 13);
    assert_eq!(left, [15, 14, 13, 12, 6, 8, 10, 4, 3, 2, 1, 0, 0]);
}

#[test]
fn logical_movement_follows_the_text_order() {
    let text = "abc שלום def";
    let mut ed = Ed::with(text, Direction::LeftToRight, None, Movement::Logical);
    let bounds = boundaries(text);
    assert_eq!(ed.walk(Motion::Right, bounds.len() - 1), bounds[1..]);
    let mut ed = Ed::with("שלום", Direction::RightToLeft, None, Movement::Logical);
    assert_eq!(ed.walk(Motion::Left, 2), [2, 4]);
    assert_eq!(ed.walk(Motion::Right, 3), [2, 0, 0]);
}

#[test]
fn a_soft_line_break_shows_the_cursor_on_the_line_it_types_into() {
    let mut ed = Ed::wrapped("hello world", 40.0);
    assert_eq!(ed.walk(Motion::Right, 6), [1, 2, 3, 4, 5, 6]);
    let caret = ed.caret();
    assert_eq!((caret.origin.x, caret.origin.y), (0.0, LINE));
    assert_eq!(ed.press(Motion::Right), 7);
    assert_eq!(ed.press(Motion::Left), 6);
    assert_eq!(ed.press(Motion::Left), 5);
    ed.at(2);
    assert_eq!(ed.press(Motion::LineEnd), 6);
    let caret = ed.caret();
    assert_eq!(caret.origin.y, 0.0, "End keeps the cursor on its line");
    assert!(caret.origin.x > 30.0);
    assert_eq!(ed.press(Motion::LineStart), 0);
    ed.at(8);
    assert_eq!(ed.press(Motion::LineStart), 6);
    assert_eq!(ed.press(Motion::LineEnd), 11);
}

#[test]
fn up_and_down_keep_their_x_across_paragraphs() {
    let mut ed = Ed::new("abcdefgh\nab\nabcdefgh");
    ed.at(6);
    assert_eq!(ed.walk(Motion::Down, 3), [11, 18, 20]);
    ed.at(18);
    assert_eq!(ed.walk(Motion::Up, 3), [11, 6, 0]);
    ed.at(6);
    assert_eq!(ed.press(Motion::Down), 11);
    assert_eq!(ed.press(Motion::Left), 10);
    assert_eq!(ed.press(Motion::Down), 13, "a key other than Up or Down forgets the x");
}

#[test]
fn up_and_down_cross_the_lines_of_a_wrapped_paragraph() {
    let mut ed = Ed::wrapped("hello world", 40.0);
    ed.at(1);
    assert_eq!(ed.press(Motion::Down), 7);
    assert_eq!(ed.caret().origin.y, LINE);
    assert_eq!(ed.press(Motion::Up), 1);
}

#[test]
fn page_up_and_down_move_by_a_height() {
    let text = (0..10).map(|line| format!("line {line}")).collect::<Vec<_>>().join("\n");
    let mut ed = Ed::new(&text);
    ed.at(2);
    let page = 3.0 * LINE;
    assert_eq!(ed.press(Motion::PageDown(page)), 3 * 7 + 2);
    assert_eq!(ed.press(Motion::PageDown(page)), 6 * 7 + 2);
    assert_eq!(ed.press(Motion::PageUp(page)), 3 * 7 + 2);
    assert_eq!(ed.press(Motion::PageDown(100.0 * LINE)), 9 * 7 + 2);
    assert_eq!(ed.press(Motion::Start), 0);
    assert_eq!(ed.press(Motion::End), text.len());
}

#[test]
fn words_are_the_language_s_own() {
    let cases: [(&str, &[usize]); 6] = [
        ("hello, world 42", &[5, 12, 15]),
        ("ภาษาไทยง่าย", &[12, 21, 33]),
        ("我爱北京天安门", &[3, 6, 12, 21]),
        ("日本語の文章です", &[9, 12, 18, 24]),
        ("नमस्ते दुनिया", &[18, 37]),
        ("مرحبا بالعالم", &[10, 25]),
    ];
    for (text, ends) in cases {
        let mut ed = if text.starts_with('م') { Ed::rtl(text) } else { Ed::new(text) };
        let motion = if text.starts_with('م') { Motion::WordLeft } else { Motion::WordRight };
        assert_eq!(ed.walk(motion, ends.len()), ends, "{text:?}");
    }
    let mut ed = Ed::new("hello, world 42");
    ed.at(15);
    assert_eq!(ed.walk(Motion::WordLeft, 4), [13, 7, 0, 0]);
    let mut ed = Ed::new("foo\nbar baz");
    ed.at(3);
    assert_eq!(ed.walk(Motion::WordRight, 2), [7, 11]);
    assert_eq!(ed.walk(Motion::WordLeft, 3), [8, 4, 0]);
}

#[test]
fn a_double_click_selects_a_word_and_a_drag_extends_by_words() {
    let mut ed = Ed::new("hello brave new world");
    ed.act(Intent::Select(Unit::Word, 8));
    assert_eq!(ed.range(), 6..11);
    let x = ed.laid(0).range_rects(17..18)[0].origin.x + 1.0;
    ed.act(Intent::Drag { to: Point::new(x, 5.0) });
    assert_eq!(ed.range(), 6..21);
    ed.act(Intent::Drag { to: Point::new(1.0, 5.0) });
    assert_eq!(ed.range(), 0..11);
    assert_eq!(ed.editing.selections()[0].head, 0);
    ed.act(Intent::Select(Unit::Word, 5));
    assert_eq!(ed.range(), 0..5, "a word beside the spaces is chosen over them");
    ed.act(Intent::SelectAll);
    assert_eq!(ed.range(), 0..21);
}

#[test]
fn a_click_lands_on_the_nearest_edge() {
    let mut ed = Ed::new("ab\ncd");
    let cells = ed.laid(0).range_rects(0..1)[0];
    ed.act(Intent::Place { at: Point::new(cells.size.width * 0.4, 5.0), extend: false });
    assert_eq!(ed.head(), 0);
    ed.act(Intent::Place { at: Point::new(cells.size.width * 0.6, 5.0), extend: false });
    assert_eq!(ed.head(), 1);
    ed.act(Intent::Place { at: Point::new(500.0, 5.0), extend: false });
    assert_eq!(ed.head(), 2);
    ed.act(Intent::Place { at: Point::new(500.0, 500.0), extend: true });
    assert_eq!(ed.range(), 2..5);
    ed.act(Intent::Place { at: Point::new(-5.0, -5.0), extend: false });
    assert_eq!(ed.head(), 0);
}

/// `text` after deleting backward once from its end.
fn backspaced(text: &str) -> String {
    let mut ed = Ed::new(text);
    ed.at(text.len());
    ed.act(Intent::DeleteBackward(Unit::Character));
    ed.text
}

#[test]
fn backspace_takes_a_mark_alone_and_an_emoji_whole() {
    assert_eq!(backspaced("e\u{301}"), "e");
    assert_eq!(backspaced("कि"), "क");
    assert_eq!(backspaced("สี"), "ส");
    assert_eq!(backspaced("x\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}"), "x");
    assert_eq!(backspaced("\u{1f1eb}\u{1f1f7}\u{1f1ef}\u{1f1f5}"), "\u{1f1eb}\u{1f1f7}");
    assert_eq!(backspaced("\u{1f44d}\u{1f3fd}"), "");
    assert_eq!(backspaced("1\u{fe0f}\u{20e3}"), "");
    assert_eq!(backspaced("a\r\n"), "a");
    let mut ed = Ed::new("e\u{301}x");
    ed.act(Intent::DeleteForward(Unit::Character));
    assert_eq!(ed.text, "x", "Delete takes the character after the cursor whole");
}

#[test]
fn deleting_by_word_line_paragraph_and_document() {
    let mut ed = Ed::new("hello brave world");
    ed.at(17);
    ed.act(Intent::DeleteBackward(Unit::Word));
    assert_eq!(ed.text, "hello brave ");
    ed.at(0);
    ed.act(Intent::DeleteForward(Unit::Word));
    assert_eq!(ed.text, " brave ");
    let mut ed = Ed::wrapped("hello world", 40.0);
    ed.at(9);
    ed.act(Intent::DeleteBackward(Unit::Line));
    assert_eq!(ed.text, "hello ld");
    let mut ed = Ed::new("one\ntwo three");
    ed.at(7);
    ed.act(Intent::DeleteForward(Unit::Paragraph));
    assert_eq!(ed.text, "one\ntwo");
    ed.act(Intent::DeleteForward(Unit::Paragraph));
    assert_eq!(ed.text, "one\ntwo", "nothing follows to delete");
    ed.act(Intent::DeleteBackward(Unit::Paragraph));
    assert_eq!(ed.text, "one\n");
    ed.act(Intent::DeleteBackward(Unit::Paragraph));
    assert_eq!(ed.text, "one");
    ed.act(Intent::DeleteBackward(Unit::Document));
    assert_eq!(ed.text, "");
    assert_eq!(ed.act(Intent::DeleteBackward(Unit::Character)), None);
}

#[test]
fn typing_replaces_each_selection_in_one_change() {
    let mut ed = Ed::new("abcd");
    ed.editing.select(vec![Selection::caret(3), Selection::caret(1)], &ed.text);
    let changes = ed.type_text("XY").expect("typing changes the text");
    assert_eq!(ed.text, "aXYbcXYd");
    assert_eq!(changes.changes.len(), 2);
    assert_eq!(changes.kind, ChangeKind::Typing);
    let heads: Vec<usize> = ed.editing.selections().iter().map(|s| s.head).collect();
    assert_eq!(heads, [7, 3], "the primary stays first");
    ed.editing.select(vec![Selection::new(0, 2), Selection::new(1, 4)], &ed.text);
    assert_eq!(ed.editing.selections(), [Selection::new(0, 4)], "overlapping selections join");
    ed.act(Intent::Cut);
    assert_eq!(ed.text, "cXYd");
    assert_eq!(ed.made.last().map(|c| c.kind), Some(ChangeKind::Cut));
    assert_eq!(ed.act(Intent::Cut), None, "a caret cuts nothing");
}

#[test]
fn the_composition_shows_in_place_and_reaches_the_text_when_committed() {
    let mut ed = Ed::new("ab");
    ed.at(1);
    let before = ed.caret().origin.x;
    let composition = Composition { text: "ni".to_owned(), cursor: None };
    assert_eq!(ed.act(Intent::Compose(composition.clone())), None);
    assert_eq!(ed.text, "ab", "a composition is never in the text");
    assert_eq!(ed.editing.composition(), Some(&composition));
    let (shown, underline) = ed.editing.shown("ab", 0..2);
    assert_eq!((&*shown, underline), ("anib", Some(1..3)));
    let (shown, underline) = ed.editing.shown("cd", 3..5);
    assert_eq!((&*shown, underline), ("cd", None));
    let laid = ed.laid(0);
    assert_eq!(laid.text(), "anib");
    let after_ni = laid.range_rects(2..3)[0];
    assert_eq!(ed.caret().origin.x, after_ni.origin.x + after_ni.size.width);
    let cursor = Composition { text: "ni".to_owned(), cursor: Some(1..1) };
    ed.act(Intent::Compose(cursor));
    let after_n = ed.laid(0).range_rects(1..2)[0];
    assert_eq!(ed.caret().origin.x, after_n.origin.x + after_n.size.width);
    let commit = Intent::Commit { text: "你".to_owned(), kind: ChangeKind::InputMethod };
    let changes = ed.act(commit).expect("a commit changes the text");
    assert_eq!(changes.kind, ChangeKind::InputMethod);
    assert_eq!(ed.text, "a你b");
    assert_eq!((ed.head(), ed.editing.composition()), (4, None));
    ed.act(Intent::Compose(Composition { text: "x".to_owned(), cursor: None }));
    assert_eq!(ed.act(Intent::Compose(Composition::default())), None);
    assert_eq!((ed.text.as_str(), ed.editing.composition()), ("a你b", None));
    assert!(ed.caret().origin.x > before);
    ed.act(Intent::SelectAll);
    let changes = ed.act(Intent::Compose(composition)).expect("the selection goes");
    assert_eq!((ed.text.as_str(), changes.kind), ("", ChangeKind::InputMethod));
    assert_eq!(ed.laid(0).text(), "ni");
    ed.type_text("z");
    assert_eq!((ed.text.as_str(), ed.editing.composition()), ("z", None));
}

#[test]
fn an_input_method_deletes_characters_around_the_selection() {
    let mut ed = Ed::new("héllo wörld");
    ed.at(6);
    let changes = ed.act(Intent::DeleteAround { before: 2, after: 1 }).expect("a deletion");
    assert_eq!(ed.text, "hélwörld");
    assert_eq!(changes.kind, ChangeKind::InputMethod);
    assert_eq!(ed.head(), 4);
    ed.act(Intent::DeleteAround { before: 100, after: 0 });
    assert_eq!(ed.text, "wörld", "a deletion stays in the paragraph");
}

#[test]
fn replace_takes_the_control_s_own_changes() {
    let mut ed = Ed::new("teh cat");
    ed.at(3);
    let change = Change { range: 0..3, text: "the".to_owned() };
    let changes = ed.act(Intent::Replace(vec![change], ChangeKind::Completion));
    assert_eq!(ed.text, "the cat");
    assert!(changes.is_some_and(|changes| changes.starts_new_step));
    assert_eq!(ed.head(), 3);
    let insert = Change { range: 3..3, text: "re".to_owned() };
    ed.act(Intent::Replace(vec![insert], ChangeKind::Completion));
    assert_eq!(
        (ed.text.as_str(), ed.head()),
        ("there cat", 5),
        "the cursor follows text put in at it"
    );
    let inside = Change { range: 1..2, text: "x".to_owned() };
    let overlapping = Change { range: 1..3, text: "y".to_owned() };
    let out_of_range = Change { range: 50..90, text: "!".to_owned() };
    ed.act(Intent::Replace(vec![inside, overlapping, out_of_range], ChangeKind::Replace));
    assert_eq!(ed.text, "txere cat!");
}

/// Typing session steps: the milliseconds since the last, what the
/// person did, and whether it begins an undo step.
fn session() -> Vec<(u64, Intent, Option<bool>)> {
    let typed = |text: &str| Intent::Type(text.to_owned());
    let mut steps = Vec::new();
    for (pause, letter) in [(0, "h"), (100, "e"), (90, "l"), (120, "l"), (80, "o")] {
        steps.push((pause, typed(letter), Some(steps.is_empty())));
    }
    steps.extend([
        (600, typed(" "), Some(true)),
        (100, typed("w"), Some(false)),
        (800, typed("o"), Some(false)),
        (100, Intent::DeleteBackward(Unit::Character), Some(true)),
        (100, Intent::DeleteBackward(Unit::Character), Some(false)),
        (100, typed("a"), Some(true)),
        (100, Intent::Move { motion: Motion::Left, extend: false }, None),
        (100, typed("b"), Some(true)),
        (100, typed("\n"), Some(false)),
        (100, typed("c"), Some(true)),
        (100, Intent::Paste("xyz".to_owned()), Some(true)),
        (100, Intent::Paste("q".to_owned()), Some(true)),
        (100, typed("d"), Some(true)),
        (100, typed("e"), Some(false)),
        // An input method's or a dead key's commit is the person's typing
        // too, so a word typed with an accent in it stays one run.
        (100, Intent::Commit { text: "f".to_owned(), kind: ChangeKind::InputMethod }, Some(false)),
        (100, Intent::Commit { text: "g".to_owned(), kind: ChangeKind::InputMethod }, Some(false)),
        (100, Intent::Place { at: Point::new(0.0, 0.0), extend: false }, None),
        (100, typed("i"), Some(true)),
        (100, typed("j"), Some(false)),
        (700, typed("k"), Some(false)),
    ]);
    steps
}

#[test]
fn a_typing_session_ends_its_runs_where_the_person_would_undo() {
    let mut ed = Ed::new("");
    for (at, (pause, intent, wanted)) in session().into_iter().enumerate() {
        ed.later(pause);
        let changes = ed.act(intent.clone());
        let found = changes.map(|changes| changes.starts_new_step);
        assert_eq!(found, wanted, "step {at}: {intent:?}");
    }
    assert_eq!(ed.text, "ijkhello b\ncxyzqdefga");
    ed.editing.moved_by_person();
    assert_eq!(ed.type_text("l").map(|changes| changes.starts_new_step), Some(true));
}

#[test]
fn the_reader_steps_by_the_words_ctrl_arrows_stop_at() {
    for text in ["hello brave world", "ภาษาไทยง่าย", "日本語の文章です", "नमस्ते दुनिया"]
    {
        let mut ed = Ed::new(text);
        ed.at(text.len());
        let mut stops = Vec::new();
        while ed.head() > 0 {
            stops.push(ed.press(Motion::WordLeft));
        }
        stops.reverse();
        assert_eq!(word_starts(text), stops, "{text}");
    }
    assert_eq!(word_starts("ภาษาไทยง่าย").len(), 3, "Thai has its words");
    assert_eq!(word_starts("  , "), Vec::<usize>::new());
}

#[test]
fn a_key_in_a_paragraph_of_a_megabyte_segments_only_the_text_around_it() {
    use crate::edit::segment::SEGMENTED;

    let mut text = "word ".repeat(200_000);
    let middle = text.len() / 2;
    let blank = Shaper::new(Fonts::for_tests()).layout(
        "",
        &TextStyle::body(),
        &Options::default(),
        None,
        1.0,
    );
    let mut layouts = Blank(blank);
    let mut editing = Editing::default();
    editing.select(vec![Selection::caret(middle)], &text);
    let keys = [
        Intent::Type("x".to_owned()),
        Intent::Type(" ".to_owned()),
        Intent::DeleteBackward(Unit::Character),
        Intent::DeleteBackward(Unit::Word),
        Intent::DeleteForward(Unit::Word),
        Intent::Select(Unit::Word, middle + 2),
    ];
    let mut now = Duration::ZERO;
    for key in keys {
        now += Duration::from_millis(100);
        SEGMENTED.with(|count| count.set(0));
        if let Some(changes) = editing.act(key.clone(), &text, &mut layouts, now) {
            changes.apply(&mut text);
        }
        let segmented = SEGMENTED.with(std::cell::Cell::get);
        assert!(segmented <= 6 * 4096, "{key:?} segmented {segmented} bytes");
    }
    assert!(!text.contains('x'));
    assert_eq!(text.matches("word").count(), 199_999);
    assert_eq!(editing.selected_text(&text).as_deref(), Some("word"));
}

/// Layouts that give every paragraph the same blank layout, for intents
/// that need none.
struct Blank(Arc<Laid>);

impl Layouts for Blank {
    fn block(&mut self, _: usize, _: bool) -> Block {
        Block::whole(0..0, Arc::clone(&self.0), 0, 0.0)
    }

    fn block_at(&mut self, _: Point) -> Block {
        self.block(0, false)
    }

    fn beside(&mut self, _: &Block, _: bool, _: f64) -> Option<Block> {
        None
    }

    fn after(&mut self, _: &Block) -> Option<Block> {
        None
    }

    fn before(&mut self, _: &Block) -> Option<Block> {
        None
    }

    fn band(&mut self, _: Range<f64>, _: Range<f64>) -> Vec<Block> {
        vec![self.block(0, false)]
    }
}

#[test]
fn a_key_in_a_long_text_lays_out_only_the_paragraphs_it_reaches() {
    let line = "A line of a long text\n";
    let mut text = line.repeat(50_000);
    let shaper = Shaper::new(Fonts::for_tests());
    let mut layouts = Stacked::new(shaper, TextStyle::body(), Options::default(), None, 1.0);
    let mut editing = Editing::default();
    editing.select(vec![Selection::caret(25_000 * line.len() + 2)], &text);
    let keys = [
        Intent::Type("x".to_owned()),
        Intent::Type("\n".to_owned()),
        Intent::DeleteBackward(Unit::Character),
        Intent::Move { motion: Motion::Up, extend: false },
        Intent::Move { motion: Motion::Down, extend: true },
        Intent::Move { motion: Motion::PageDown(10.0 * LINE), extend: false },
        Intent::Move { motion: Motion::WordRight, extend: false },
    ];
    let mut now = Duration::ZERO;
    for key in keys {
        now += Duration::from_millis(100);
        let before = layouts.laid_out();
        let splice = editing.splice();
        let changes = editing.act(key.clone(), &text, &mut layouts.over(&text, &splice), now);
        if let Some(changes) = changes {
            changes.apply(&mut text);
            layouts.changed(&text, &changes);
        }
        let _ = editing.caret(&text, &mut layouts.over(&text, &editing.splice()));
        let laid = layouts.laid_out() - before;
        assert!(laid <= 6, "{key:?} laid out {laid} paragraphs");
    }
}

#[test]
fn a_key_in_a_box_as_tall_as_its_text_lays_out_only_the_paragraph_it_is_in() {
    let mut text = "A line of a long text\n".repeat(5_000);
    let shaper = Shaper::new(Fonts::for_tests());
    let mut layouts = Stacked::new(shaper, TextStyle::body(), Options::default(), None, 1.0);
    let splice = Editing::default().splice();
    assert_eq!(layouts.over(&text, &splice).band(0.0..f64::INFINITY, ACROSS).len(), 5_001);
    for _ in 0..3 {
        let before = layouts.laid_out();
        let changes = Changes {
            changes: vec![Change { range: 5..5, text: "x".to_owned() }],
            kind: ChangeKind::Replace,
            starts_new_step: true,
        };
        changes.apply(&mut text);
        layouts.changed(&text, &changes);
        assert_eq!(layouts.over(&text, &splice).band(0.0..f64::INFINITY, ACROSS).len(), 5_001);
        assert_eq!(layouts.laid_out() - before, 1);
    }
}

#[test]
fn many_cursors_follow_as_many_changes_made_elsewhere_at_once() {
    let count = 20_000;
    let text = "ab\n".repeat(count);
    let mut editing = Editing::default();
    editing.select((0..count).map(|at| Selection::caret(at * 3 + 1)).collect(), &text);
    let changes = Changes {
        changes: (0..count)
            .map(|at| Change { range: at * 3..at * 3, text: "x".to_owned() })
            .collect(),
        kind: ChangeKind::Replace,
        starts_new_step: true,
    };
    let started = std::time::Instant::now();
    editing.applied(&changes);
    let took = started.elapsed();
    assert!(took < Duration::from_millis(500), "{took:?}");
    let heads: Vec<usize> = editing.selections().iter().map(|selection| selection.head).collect();
    assert_eq!(heads, (0..count).map(|at| at * 4 + 2).collect::<Vec<_>>());
}

#[test]
fn changes_made_elsewhere_carry_the_selections() {
    let mut ed = Ed::new("one two three");
    ed.editing.select(vec![Selection::new(4, 7), Selection::caret(13)], &ed.text);
    let elsewhere = Changes {
        changes: vec![
            Change { range: 0..3, text: "1".to_owned() },
            Change { range: 4..4, text: "<".to_owned() },
            Change { range: 8..13, text: "3".to_owned() },
        ],
        kind: ChangeKind::Replace,
        starts_new_step: true,
    };
    elsewhere.apply(&mut ed.text);
    ed.editing.applied(&elsewhere);
    assert_eq!(ed.editing.selections(), [Selection::new(2, 6), Selection::caret(8)]);
    assert_eq!(ed.text, "1 <two 3");
    ed.layouts.changed(&ed.text, &elsewhere);
    let changes = ed.type_text("!").expect("typing");
    assert!(changes.starts_new_step, "a change made elsewhere ends the run");
}

#[test]
fn a_value_s_edits_pass_over_the_core_s_own() {
    let mut ed = Ed::new("abc");
    ed.at(3);
    let mine = ed.type_text("d").expect("typing");
    let theirs = Changes {
        changes: vec![Change { range: 0..0, text: "__".to_owned() }],
        kind: ChangeKind::Replace,
        starts_new_step: true,
    };
    theirs.apply(&mut ed.text);
    ed.editing.rebased(&[mine, theirs]);
    assert_eq!(ed.text, "__abcd");
    assert_eq!(ed.head(), 6);
}

#[test]
fn a_value_made_afresh_keeps_each_cursor_on_its_line_and_column() {
    let mut ed = Ed::new("first\nsecond line\nthird");
    ed.at(13);
    let fresh = "FIRST\nSécond line\nthird";
    ed.editing.reset(&ed.text, &fresh);
    assert_eq!(ed.head(), 14, "seven characters into the second line");
    ed.editing.reset(&fresh, &"one");
    assert_eq!(ed.head(), 3, "a line that is gone puts the cursor at the end");
}

#[test]
fn undo_selects_what_it_brought_back() {
    let mut ed = Ed::new("hello world");
    let undo = Changes {
        changes: vec![
            Change { range: 0..0, text: "oh ".to_owned() },
            Change { range: 6..11, text: String::new() },
        ],
        kind: ChangeKind::Delete,
        starts_new_step: true,
    };
    undo.apply(&mut ed.text);
    ed.editing.select_changed(&undo);
    assert_eq!(ed.text, "oh hello ");
    assert_eq!(ed.editing.selections(), [Selection::new(0, 3), Selection::caret(9)]);
}

#[test]
fn highlights_cover_the_selection_and_its_line_breaks() {
    let mut ed = Ed::new("ab\ncd\nef");
    ed.editing.select(vec![Selection::new(1, 4)], &ed.text);
    let rects = ed.highlights(0.0..100.0);
    assert_eq!(rects.len(), 3, "{rects:?}");
    let b = ed.laid(0).range_rects(1..2)[0];
    assert_eq!(rects[0], b);
    assert_eq!(rects[1].origin.x, b.origin.x + b.size.width);
    assert_eq!(rects[1].size.width, LINE * 0.25);
    assert_eq!(rects[2].origin.y, LINE);
    let in_view = ed.highlights(LINE * 1.5..LINE * 2.0);
    assert_eq!(in_view, [rects[2]], "only the paragraphs in view");
    ed.at(1);
    assert!(ed.highlights(0.0..100.0).is_empty());
}

#[test]
fn paragraphs_end_at_every_line_break() {
    let text = "a\r\nb\rc\u{2028}d\u{85}e\nf";
    let starts: Vec<usize> = (0..7).map_while(|index| text.paragraph_start(index)).collect();
    assert_eq!(starts, [0, 3, 5, 9, 12, 14]);
    for (index, &start) in starts.iter().enumerate() {
        assert_eq!(text.paragraph(start), start..start + 1);
        assert_eq!(text.paragraph_index(start), index);
        assert_eq!(text.paragraph_index(start + 1), index);
    }
    assert_eq!((text.break_at(1), text.break_before(3)), (2, 2));
    assert_eq!((text.break_at(6), text.break_before(9)), (3, 3));
    assert_eq!("".paragraph(0), 0..0);
    let mut ed = Ed::new(text);
    let walked = ed.walk(Motion::Right, 12);
    assert_eq!(walked, [1, 3, 4, 5, 6, 9, 10, 12, 13, 14, 15, 15]);
    ed.editing.select(vec![Selection::caret(2)], &ed.text);
    assert_eq!(ed.head(), 1, "no cursor sits inside a carriage return and a line feed");
}

#[test]
fn the_public_boundaries_are_those_of_a_persons_characters() {
    // A flag is two code points, and "e" with an accent two as well.
    let text = "a🇳🇴e\u{301}";
    assert_eq!(super::graphemes(text), [0, 1, 9, text.len()]);
    assert_eq!(super::graphemes(""), [0]);
}
