// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Paragraphs laid out in parts and paragraphs hidden in folds: the
//! layouts kept across random edits are those a fresh layout gives, the
//! cursor walks through the parts as through one line, and a key costs a
//! part and not the paragraph.

use std::time::Duration;

use dukui_render::geometry::Point;

use super::{ACROSS, LINE};
use crate::edit::{
    Block, Change, ChangeKind, Changes, Editing, Intent, Layouts, Motion, Selection, Source,
    Stacked, Unit,
};
use crate::{Fonts, Options, Shaper, TextStyle};

fn stacked(width: Option<f64>) -> Stacked {
    let shaper = Shaper::new(Fonts::for_tests());
    Stacked::new(shaper, TextStyle::mono(), Options::default(), width, 1.0).in_parts()
}

/// A line of code about `len` bytes long, with words and long runs without
/// a space.
fn code(len: usize) -> String {
    let mut line = String::with_capacity(len + 32);
    let mut number = 0;
    while line.len() < len {
        number += 1;
        line.push_str(&format!("{{\"né{number}\":[{number},2] ,"));
        if number % 40 == 0 {
            line.push_str(&"x".repeat(300));
        }
    }
    line
}

/// Everything a view shows of the text between two heights.
fn seen(layouts: &mut Stacked, text: &str, down: f64) -> Vec<(String, Point, usize)> {
    let splice = Editing::default().splice();
    let band = layouts.over(&text, &splice).band(down..down + 400.0, 3000.0..5000.0);
    let of = |block: Block| (block.laid.text().to_owned(), block.at, block.paragraph);
    band.into_iter().map(of).collect()
}

#[test]
fn layouts_kept_through_edits_and_folds_are_those_made_afresh() {
    for width in [None, Some(500.0)] {
        let mut text = format!("one\n{}\ntwo\nthree\nfour\n{}\nend", code(30_000), code(12_000));
        let mut kept = stacked(width);
        for round in 0..20_usize {
            let at = text.floor_char_boundary(round * 7_919 % text.len());
            let to = text.floor_char_boundary((at + round % 3 * 5).min(text.len()));
            let new = ["x", "", "\n", "a longer piece ", "é"][round % 5];
            if at == to && new.is_empty() {
                continue;
            }
            let changes = Changes {
                changes: vec![Change { range: at..to, text: new.to_owned() }],
                kind: ChangeKind::Replace,
                starts_new_step: true,
            };
            changes.apply(&mut text);
            kept.changed(&text, &changes);
            let lines = text.paragraph_index(text.len()) + 1;
            let hidden = if round % 4 == 0 { vec![2..4, 5..lines] } else { Vec::new() };
            kept.hide(hidden.clone());
            for down in [0.0, 1_000.0] {
                // Both measure what they show in the same order, so what
                // they take the rest to be is the same.
                let mut fresh = stacked(width);
                fresh.hide(hidden.clone());
                for block in kept.known_parts() {
                    fresh.over(&text, &Editing::default().splice()).block(block, false);
                }
                assert_eq!(
                    seen(&mut kept, &text, down),
                    seen(&mut fresh, &text, down),
                    "round {round} at {down}, width {width:?}"
                );
            }
        }
    }
}

#[test]
fn the_parts_of_a_line_lie_side_by_side_and_hold_all_of_it() {
    let text = code(30_000);
    let mut layouts = stacked(None);
    let splice = Editing::default().splice();
    let band = layouts.over(&text, &splice).band(0.0..100.0, ACROSS);
    assert!(band.len() > 10);
    let mut at = 0;
    let mut x = 0.0;
    for block in &band {
        assert_eq!((block.range.start, block.at), (at, Point::new(x, 0.0)));
        at = block.range.end;
        x += block.laid.size().width;
    }
    assert_eq!(at, text.len());
    let size = layouts.over(&text, &splice).size();
    assert_eq!((size.width.round(), size.height), (x.round(), 18.0));
}

#[test]
fn a_cursor_walks_through_the_parts_as_through_one_line() {
    let text = code(30_000);
    for width in [None, Some(500.0)] {
        let mut layouts = stacked(width);
        let mut editing = Editing::default();
        let middle = text.floor_char_boundary(6 * 2_048);
        editing.select(vec![Selection::caret(middle - 40)], &text);
        let mut press = |editing: &mut Editing, motion| {
            let splice = editing.splice();
            let intent = Intent::Move { motion, extend: false };
            editing.act(intent, &text, &mut layouts.over(&text, &splice), Duration::ZERO);
            editing.selections()[0].head
        };
        let mut before = middle - 40;
        for _ in 0..80 {
            let head = press(&mut editing, Motion::Right);
            assert_eq!(text[before..head].chars().count(), 1, "at {before} of {width:?}");
            before = head;
        }
        for _ in 0..80 {
            let head = press(&mut editing, Motion::Left);
            assert_eq!(text[head..before].chars().count(), 1, "at {before} of {width:?}");
            before = head;
        }
        if width.is_none() {
            assert_eq!(press(&mut editing, Motion::LineEnd), text.len());
            assert_eq!(press(&mut editing, Motion::LineStart), 0);
        } else {
            let down = press(&mut editing, Motion::Down);
            assert!((1..90).contains(&(down - before)), "a line down is {}", down - before);
            assert_eq!(press(&mut editing, Motion::Up), before);
        }
    }
}

#[test]
fn a_key_in_a_line_of_a_megabyte_lays_out_only_the_parts_in_view() {
    let mut text = code(1 << 20);
    for width in [None, Some(700.0)] {
        let mut layouts = stacked(width);
        let mut editing = Editing::default();
        editing.select(vec![Selection::caret(text.floor_char_boundary(1 << 19))], &text);
        for key in [
            Intent::Type("x".to_owned()),
            Intent::DeleteBackward(Unit::Character),
            Intent::Move { motion: Motion::Down, extend: false },
            Intent::Move { motion: Motion::LineEnd, extend: false },
            Intent::Move { motion: Motion::Start, extend: false },
        ] {
            let before = layouts.laid_out();
            let splice = editing.splice();
            let changes =
                editing.act(key.clone(), &text, &mut layouts.over(&text, &splice), Duration::ZERO);
            if let Some(changes) = changes {
                changes.apply(&mut text);
                layouts.changed(&text, &changes);
            }
            let caret = editing.caret(&text, &mut layouts.over(&text, &splice));
            let (x, y) = (caret.left(), caret.top());
            layouts.over(&text, &splice).band(y - 900.0..y + 900.0, x - 900.0..x + 900.0);
            let laid = layouts.laid_out() - before;
            assert!(laid <= 12, "{key:?} laid out {laid} parts for {width:?}");
        }
    }
}

#[test]
fn hidden_paragraphs_have_no_height_and_down_passes_them() {
    let text = "a\nb\nc\nd\ne\nf";
    let mut layouts = super::Ed::new(text).layouts;
    layouts.hide(vec![1..3, 4..5]);
    let splice = Editing::default().splice();
    let mut over = layouts.over(&text, &splice);
    assert_eq!(over.size().height, 3.0 * LINE);
    let shown = |over: &mut super::super::Over<'_>, y: f64| over.block_at(Point::new(0.0, y)).range;
    assert_eq!(shown(&mut over, 0.0), 0..1);
    assert_eq!(shown(&mut over, 1.5 * LINE), 6..7);
    assert_eq!(shown(&mut over, 2.5 * LINE), 10..11);
    let lines: Vec<usize> =
        over.band(0.0..1000.0, ACROSS).iter().map(|block| block.paragraph).collect();
    assert_eq!(lines, [0, 3, 5]);
    let mut editing = Editing::default();
    let down = Intent::Move { motion: Motion::Down, extend: false };
    editing.act(down, &text, &mut over, Duration::ZERO);
    assert_eq!(editing.selections()[0].head, 6);
    let up = Intent::Move { motion: Motion::Up, extend: false };
    editing.act(up, &text, &mut over, Duration::ZERO);
    assert_eq!(editing.selections()[0].head, 0);
}

#[test]
fn room_left_between_lines_moves_those_below_and_down_passes_it() {
    let text = "a\nb\nc\nd";
    let mut layouts = super::Ed::new(text).layouts;
    // Two over b, one over d and one under the text, each half a line high.
    let room = LINE / 2.0;
    layouts.leave_room(vec![1, 1, 3, 4], room);
    let splice = Editing::default().splice();
    let mut over = layouts.over(&text, &splice);
    assert_eq!(over.size().height, 4.0 * LINE + 4.0 * room);
    let tops: Vec<f64> = over.band(0.0..1000.0, ACROSS).iter().map(|block| block.at.y).collect();
    let b = LINE + 2.0 * room;
    assert_eq!(tops, [0.0, b, b + LINE, b + 2.0 * LINE + room]);
    assert_eq!(over.top_of(1), b);
    assert_eq!(over.top_of(4), 4.0 * LINE + 4.0 * room);
    let at = |over: &mut super::super::Over<'_>, y: f64| over.block_at(Point::new(0.0, y)).range;
    assert_eq!(at(&mut over, LINE - 1.0), 0..1);
    assert_eq!(at(&mut over, LINE + room), 2..3, "the line under the room");
    assert_eq!(at(&mut over, b + LINE + 1.0), 4..5);
    assert_eq!(at(&mut over, 1000.0), 6..7);
    // What is in view begins with the line that the room in view is over.
    let low = b + 2.0 * LINE + 1.0;
    let shown = over.band(low..low + 1.0, ACROSS);
    assert_eq!(shown.first().map(|block| block.paragraph), Some(3));
    let mut editing = Editing::default();
    for expected in [2, 4, 6] {
        let down = Intent::Move { motion: Motion::Down, extend: false };
        editing.act(down, &text, &mut over, Duration::ZERO);
        assert_eq!(editing.selections()[0].head, expected);
    }
}
