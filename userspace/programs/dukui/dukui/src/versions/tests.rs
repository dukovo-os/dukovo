// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::ops::Range;

use dukui_text::edit::Source as _;

use super::{LineBreak, Side, SideText, Spaces, VersionLines, VersionOptions, Versions};
use crate::TickState;
use crate::document::TextDocument;
use crate::recording::kept::Own as _;
use crate::rng::Rng;

fn compared(old: &str, new: &str) -> Versions {
    Versions::new(&TextDocument::from(old), &TextDocument::from(new), &VersionOptions::new())
}

/// `count` lines that say their numbers, those in `other` in another way.
fn numbered(count: usize, other: &[usize]) -> String {
    (0..count)
        .map(|n| if other.contains(&n) { format!("other {n}\n") } else { format!("{n}\n") })
        .collect()
}

#[test]
fn lines_end_at_feeds_and_a_text_that_ends_in_one_has_no_empty_line() {
    let text = SideText::of(&TextDocument::from("a\u{2028}b\r\n\nlast"));
    assert_eq!(text.lines(), 3);
    assert_eq!((text.line(0), text.line(1), text.line(2)), ("a\u{2028}b", "", "last"));
    assert_eq!(text.break_of(0), LineBreak::ReturnFeed);
    assert_eq!(text.break_of(1), LineBreak::Feed);
    assert_eq!(text.break_of(2), LineBreak::None);
    assert_eq!(SideText::of(&TextDocument::from("a\n")).lines(), 1);
    assert_eq!(SideText::of(&TextDocument::from("")).lines(), 0);
}

/// An editor moves through a side by its paragraphs, which are its lines.
#[test]
fn the_lines_are_the_paragraphs_of_an_editor() {
    let text = SideText::of(&TextDocument::from("ab\r\n\ncd\n"));
    assert_eq!(text.len(), 7);
    for (offset, line) in [(0, 0), (2, 0), (4, 1), (5, 2), (7, 2)] {
        assert_eq!(text.paragraph_index(offset), line, "{offset}");
        assert_eq!(text.paragraph(offset), text.range(line), "{offset}");
    }
    assert_eq!((text.break_at(2), text.break_at(4), text.break_at(7)), (2, 1, 0));
    assert_eq!((text.break_before(4), text.break_before(5), text.break_before(0)), (2, 1, 0));
    assert_eq!((text.paragraph_start(2), text.paragraph_start(3)), (Some(5), None));
}

/// Who chooses all of a side and copies it has the file, its last end too.
#[test]
fn all_of_a_side_is_copied_with_its_last_end() {
    let text = SideText::of(&TextDocument::from("ab\ncd\n"));
    assert_eq!(text.copied(0..text.len()), "ab\ncd\n");
    assert_eq!(text.copied(3..text.len()), "cd");
}

#[test]
fn close_changes_are_one_part_and_far_ones_are_two() {
    let parts =
        |changed: &[usize]| compared(&numbered(40, &[]), &numbered(40, changed)).parts().to_vec();
    let near = parts(&[10, 17]);
    assert_eq!(near.len(), 1);
    assert_eq!((near[0].old.clone(), near[0].changes.clone()), (7..21, 0..2));
    let far = parts(&[10, 18]);
    assert_eq!((far[0].old.clone(), far[1].old.clone()), (7..14, 15..22));
    let ends = parts(&[0, 39]);
    assert_eq!((ends[0].old.clone(), ends[1].old.clone()), (0..4, 36..40));
}

#[test]
fn lines_that_came_and_went_are_counted() {
    let versions = compared("a\nb\nc\n", "a\nc\nd\ne\n");
    assert_eq!((versions.added(), versions.removed()), (2, 1));
    let same = compared("a\n", "a\n");
    assert_eq!((same.added(), same.removed(), same.parts().len()), (0, 0, 0));
}

#[test]
fn the_same_texts_compared_the_same_way_are_equal() {
    let (old, new) = (TextDocument::from("a\n"), TextDocument::from("a \n"));
    let versions = Versions::new(&old, &new, &VersionOptions::new());
    assert_eq!(versions, versions.clone());
    assert_eq!(versions, compared("a\n", "a \n"));
    let blind = VersionOptions::new().spaces(Spaces::Ignored);
    let without = Versions::new(&old, &new, &blind);
    assert_ne!(versions, without);
    assert!(without.changes().is_empty());
}

#[test]
fn a_line_is_paired_with_the_one_it_became() {
    let versions = compared("top\nlet tide = low(4);\nend\n", "top\n\nlet tide = high(4);\nend\n");
    assert_eq!(versions.pairs(0), [(1, 2)]);
}

/// A change with more lines than a frame has time for is paired beforehand,
/// and its pairs are the same.
#[test]
fn a_large_change_has_its_pairs_from_the_start() {
    let lines = |word: &str| {
        let lines: Vec<String> = (0..600).map(|n| format!("line {n} of {word}\n")).collect();
        lines.concat()
    };
    let versions = compared(&lines("old"), &lines("new"));
    assert_eq!(versions.0.paired.len(), 1);
    assert_eq!(versions.pairs(0).len(), 600);
}

#[test]
fn a_moved_line_knows_its_block_from_either_side() {
    let block = "fn harbor(near: &Place) {\n    tide.turn(near);\n    quay.open();\n}\n";
    let (above, below) = (numbered(9, &[]), numbered(20, &[]));
    let versions = compared(&format!("{block}{above}{below}"), &format!("{above}{block}{below}"));
    let moved = versions.moved(Side::Old, 1).expect("the block moved down");
    assert_eq!((moved.old.clone(), moved.new.clone()), (0..4, 9..13));
    assert_eq!(versions.moved(Side::New, 12), Some(moved));
    assert_eq!(versions.moved(Side::New, 13), None);
    assert_eq!(versions.moved(Side::Old, 4), None);
}

#[test]
fn ranges_that_touch_are_one() {
    let mut lines = VersionLines::new();
    lines.add(Side::New, 4..6);
    lines.add(Side::New, 8..9);
    lines.add(Side::New, 6..8);
    assert_eq!(lines.ranges(Side::New).len(), 1);
    assert_eq!(lines.ranges(Side::New)[0], 4..9);
    lines.remove(Side::New, 5..6);
    assert_eq!(lines.ranges(Side::New), [4..5, 6..9]);
    assert!(lines.contains(Side::New, 4) && !lines.contains(Side::New, 5));
    assert!(!lines.contains(Side::Old, 4));
    assert_eq!(lines.len(), 4);
}

/// Against a set that keeps each line by itself.
#[test]
fn a_set_of_ranges_holds_what_a_set_of_lines_does() {
    let mut rng = Rng::seeded(7);
    let (mut ranges, mut single) = (VersionLines::new(), [false; 60]);
    for _ in 0..2000 {
        let start = (rng.next_u64() % 60) as usize;
        let lines: Range<usize> = start..(start + (rng.next_u64() % 9) as usize).min(60);
        let on = rng.next_u64().is_multiple_of(2);
        single[lines.clone()].fill(on);
        if on {
            ranges.add(Side::Old, lines);
        } else {
            ranges.remove(Side::Old, lines);
        }
        let held: Vec<bool> = (0..60).map(|line| ranges.contains(Side::Old, line)).collect();
        assert_eq!(held, single);
        let apart = ranges.ranges(Side::Old).windows(2).all(|pair| pair[0].end < pair[1].start);
        assert!(apart, "{ranges:?}");
    }
}

#[test]
fn a_part_is_ticked_not_at_all_partly_or_whole() {
    let versions = compared("a\nb\nc\n", "a\nB\nc\n");
    let part = versions.parts()[0].clone();
    let mut ticked = VersionLines::new();
    assert_eq!(ticked.of_part(&versions, &part), TickState::Off);
    ticked.add(Side::Old, 1..2);
    assert_eq!(ticked.of_part(&versions, &part), TickState::Partly);
    ticked.set(&versions.changed_lines(&part), true);
    assert_eq!(ticked.of_part(&versions, &part), TickState::On);
    assert_eq!(ticked, VersionLines::all_changed(&versions));
    ticked.set(&versions.changed_lines(&part), false);
    assert!(ticked.is_empty());
}

#[test]
fn a_recording_holds_a_set_of_lines() {
    let mut lines = VersionLines::new();
    lines.add(Side::Old, 2..4);
    lines.add(Side::New, 9..10);
    let kept = lines.keep().expect("a set has a form");
    assert_eq!(VersionLines::back(&kept), Some(lines));
}
