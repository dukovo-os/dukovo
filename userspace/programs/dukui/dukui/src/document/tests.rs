// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::sync::Arc;

use super::{Edit, EditError, EditKind, TextDocument};

fn doc(text: &str) -> TextDocument {
    TextDocument::from(text)
}

fn replace(document: &mut TextDocument, range: std::ops::Range<usize>, text: &str) -> Edit {
    document.apply(Edit::replace(range, text)).unwrap()
}

/// A range that ends before it starts, which a range literal cannot be.
const REVERSED: std::ops::Range<usize> = std::ops::Range { start: 3, end: 2 };

fn edit(ranges: &[(std::ops::Range<usize>, &str)]) -> Edit {
    let ranges = ranges.iter().map(|(range, text)| (range.clone(), (*text).to_owned())).collect();
    Edit::new(ranges, EditKind::Typing, false)
}

#[test]
fn a_document_reads_back_the_text_it_was_made_from() {
    let document = TextDocument::from(String::from("héllo\nworld"));
    assert_eq!(document.len(), 12);
    assert!(!document.is_empty());
    assert_eq!(document.to_string(), "héllo\nworld");
    assert_eq!(document.slice(0..6), "héllo");
}

#[test]
fn a_new_document_is_empty() {
    for document in [TextDocument::new(), TextDocument::default()] {
        assert!(document.is_empty());
        assert_eq!(document.to_string(), "");
        assert_eq!(document.paragraph(0), 0..0);
        assert_eq!(document.lines().collect::<Vec<_>>(), [""]);
    }
}

#[test]
fn lines_end_at_every_break_unicode_names_and_hold_none_of_them() {
    let document = doc("one\r\ntwo\rthree\nfour\u{2028}five\u{85}six\u{b}seven\u{c}eight\u{2029}");
    let lines: Vec<_> = document.lines().collect();
    assert_eq!(lines, ["one", "two", "three", "four", "five", "six", "seven", "eight", ""]);
    assert_eq!(document.lines().len(), 9);
}

#[test]
fn a_line_is_read_by_its_number() {
    let document = doc("a\r\nb");
    assert_eq!(document.line(0).unwrap(), "a");
    assert_eq!(document.line(1).unwrap(), "b");
    assert!(document.line(2).is_none());
}

#[test]
fn a_slice_across_many_pieces_of_a_long_document_reads_whole() {
    let text = "0123456789".repeat(10_000);
    let document = doc(&text);
    assert_eq!(document.slice(5..99_995), &text[5..99_995]);
}

#[test]
#[should_panic(expected = "inside a character")]
fn slicing_inside_a_character_panics() {
    let _ = doc("é").slice(0..1);
}

#[test]
#[should_panic(expected = "past the document's 2 bytes")]
fn slicing_past_the_end_panics() {
    let _ = doc("é").slice(0..3);
}

#[test]
fn a_paragraph_is_its_line_without_the_break() {
    let document = doc("ab\r\ncd\n\nef");
    assert_eq!(document.paragraph(0), 0..2);
    assert_eq!(document.paragraph(2), 0..2, "the end of a line's text belongs to it");
    assert_eq!(document.paragraph(4), 4..6);
    assert_eq!(document.paragraph(7), 7..7, "an empty line is a paragraph");
    assert_eq!(document.paragraph(8), 8..10);
    assert_eq!(document.paragraph(10), 8..10, "the end of the document belongs to the last line");
}

#[test]
#[should_panic(expected = "out of bounds")]
fn a_paragraph_past_the_end_panics() {
    let _ = doc("ab").paragraph(3);
}

#[test]
fn find_gives_the_first_place_a_pattern_occurs() {
    let document = doc("one two one");
    assert_eq!(document.find("one"), Some(0));
    assert_eq!(document.find("two"), Some(4));
    assert_eq!(document.find("one t"), Some(0));
    assert_eq!(document.find("three"), None);
    assert_eq!(document.find(""), Some(0));
    assert_eq!(TextDocument::new().find("a"), None);
}

#[test]
fn find_sees_a_match_wherever_it_lies_in_the_pieces_of_a_long_document() {
    let pattern = "né€é";
    for at in 0..2_500 {
        let mut text = "aé".repeat(1_250);
        text.truncate(text.len() - text.len() % 3);
        let at = (0..=at).rev().find(|&at| text.is_char_boundary(at)).unwrap();
        text.insert_str(at, pattern);
        let document = doc(&text);
        assert_eq!(document.find(pattern), text.find(pattern), "at {at}");
    }
}

#[test]
fn an_edit_replaces_a_range_and_gives_the_edit_that_undoes_it() {
    let mut document = doc("hello world");
    let inverse = replace(&mut document, 6..11, "there");
    assert_eq!(document.to_string(), "hello there");
    assert_eq!(inverse.ranges(), [(6..11, "world".to_owned())]);
    document.apply(inverse).unwrap();
    assert_eq!(document.to_string(), "hello world");
}

#[test]
fn every_range_of_an_edit_is_in_the_offsets_of_the_document_before_it() {
    let mut document = doc("a b c d");
    let inverse = document.apply(edit(&[(0..1, "alpha"), (2..3, ""), (6..7, "delta!")])).unwrap();
    assert_eq!(document.to_string(), "alpha  c delta!");
    assert_eq!(
        inverse.ranges(),
        [(0..5, "a".to_owned()), (6..6, "b".to_owned()), (9..15, "d".to_owned())]
    );
    document.apply(inverse).unwrap();
    assert_eq!(document.to_string(), "a b c d");
}

#[test]
fn the_ranges_of_an_edit_may_come_in_any_order() {
    let mut document = doc("a b c");
    document.apply(edit(&[(4..5, "C"), (0..1, "A"), (2..3, "B")])).unwrap();
    assert_eq!(document.to_string(), "A B C");
}

#[test]
fn ranges_that_touch_and_insertions_at_one_place_are_apart() {
    let mut document = doc("abcd");
    document.apply(edit(&[(0..2, "x"), (2..4, "y")])).unwrap();
    assert_eq!(document.to_string(), "xy");
    document.apply(edit(&[(1..1, "1"), (1..1, "2")])).unwrap();
    assert_eq!(document.to_string(), "x12y");
}

#[test]
fn an_edit_with_no_ranges_changes_no_text() {
    let mut document = doc("abc");
    let inverse = document.apply(edit(&[])).unwrap();
    assert!(inverse.ranges().is_empty());
    assert_eq!(document.to_string(), "abc");
}

#[test]
fn the_inverse_of_an_edit_has_its_kind_and_is_a_step_of_its_own() {
    let mut document = doc("abc");
    let typing = Edit::new(vec![(3..3, "d".into())], EditKind::Typing, false);
    let inverse = document.apply(typing).unwrap();
    assert_eq!(inverse.kind(), EditKind::Typing);
    assert!(inverse.starts_new_step());
}

#[test]
fn an_edit_an_app_makes_is_a_replace_that_starts_a_step() {
    let edit = Edit::replace(1..2, "x");
    assert_eq!(edit.kind(), EditKind::Replace);
    assert!(edit.starts_new_step());
    assert_eq!(edit.ranges(), [(1..2, "x".to_owned())]);
}

#[test]
fn an_edit_that_does_not_fit_is_refused_and_the_document_stays_as_it_was() {
    let mut document = doc("aé b");
    let before = document.clone();
    let refused = [
        (edit(&[(0..3, "x"), (1..4, "y")]), EditError::Overlap { earlier: 0..3, later: 1..4 }),
        (edit(&[(2..9, "x")]), EditError::Outside { range: 2..9, len: 5 }),
        (edit(&[(REVERSED, "x")]), EditError::Reversed(REVERSED)),
        (edit(&[(0..1, "ok"), (2..3, "x")]), EditError::NotOnBoundary { offset: 2 }),
        (edit(&[(0..2, "x")]), EditError::NotOnBoundary { offset: 2 }),
    ];
    for (bad, error) in refused {
        assert_eq!(document.apply(bad), Err(error));
        assert_eq!(document.to_string(), "aé b");
        assert_eq!(document.revision(), before.revision());
    }
}

#[test]
fn a_range_nested_in_another_overlaps_it() {
    let mut document = doc("abcdef");
    assert_eq!(
        document.apply(edit(&[(3..4, "x"), (1..5, "y")])),
        Err(EditError::Overlap { earlier: 1..5, later: 3..4 })
    );
}

#[test]
fn an_edit_error_says_what_is_wrong() {
    assert_eq!(
        EditError::Overlap { earlier: 0..2, later: 1..3 }.to_string(),
        "the ranges 0..2 and 1..3 overlap"
    );
    assert_eq!(
        EditError::Outside { range: 2..9, len: 5 }.to_string(),
        "the range 2..9 reaches past the document's 5 bytes"
    );
    assert_eq!(EditError::Reversed(REVERSED).to_string(), "the range 3..2 ends before it starts");
    assert_eq!(
        EditError::NotOnBoundary { offset: 2 }.to_string(),
        "offset 2 is inside a character"
    );
}

#[test]
fn an_edit_may_join_a_carriage_return_to_a_line_feed() {
    let mut document = doc("a\rb");
    document.apply(edit(&[(2..2, "\n")])).unwrap();
    assert_eq!(document.to_string(), "a\r\nb");
    assert_eq!(document.lines().collect::<Vec<_>>(), ["a", "b"]);
}

#[test]
fn every_edit_moves_the_revision_on() {
    let mut document = doc("a");
    let first = document.revision();
    replace(&mut document, 1..1, "b");
    let second = document.revision();
    replace(&mut document, 2..2, "c");
    assert!(first < second && second < document.revision());
}

#[test]
fn two_documents_never_share_a_revision() {
    assert_ne!(doc("a").revision(), doc("a").revision());
    assert_ne!(TextDocument::new().revision(), TextDocument::new().revision());
}

#[test]
fn clones_that_go_their_own_ways_never_share_a_revision() {
    let mut left = doc("a");
    let mut right = left.clone();
    assert_eq!(left.revision(), right.revision());
    replace(&mut left, 1..1, "b");
    replace(&mut right, 1..1, "c");
    assert_ne!(left.revision(), right.revision());
    assert_eq!(left.to_string(), "ab");
    assert_eq!(right.to_string(), "ac");
}

#[test]
fn a_clone_is_the_same_document_until_one_of_them_changes() {
    let mut document = doc("shared");
    let clone = document.clone();
    assert_eq!(document, clone);
    replace(&mut document, 0..0, "un");
    assert_ne!(document, clone);
    assert_eq!(clone.to_string(), "shared");
}

#[test]
fn documents_with_the_same_text_are_equal() {
    assert_eq!(doc("same"), doc("same"));
    assert_ne!(doc("same"), doc("other"));
    assert_ne!(doc("same"), doc("sam"));
}

#[test]
fn edits_since_a_revision_are_the_edits_that_followed_it() {
    let mut document = doc("abc");
    let start = document.revision();
    assert_eq!(document.edits_since(start), Some(Vec::new()));
    replace(&mut document, 0..0, "1");
    let middle = document.revision();
    replace(&mut document, 4..4, "2");
    let since_start = document.edits_since(start).unwrap();
    assert_eq!(since_start.len(), 2);
    assert_eq!(since_start[0].ranges(), [(0..0, "1".to_owned())]);
    assert_eq!(since_start[1].ranges(), [(4..4, "2".to_owned())]);
    assert_eq!(document.edits_since(middle).unwrap().len(), 1);
    assert_eq!(document.edits_since(document.revision()), Some(Vec::new()));
}

#[test]
fn edits_since_a_revision_the_document_never_had_are_unknown() {
    let mut document = doc("abc");
    replace(&mut document, 0..0, "1");
    assert!(document.edits_since(doc("abc").revision()).is_none());
    assert!(document.edits_since(document.revision() + 1_000_000).is_none());
}

#[test]
fn a_clone_keeps_the_history_it_had_and_grows_its_own() {
    let mut document = doc("abc");
    let start = document.revision();
    replace(&mut document, 0..0, "1");
    let mut clone = document.clone();
    replace(&mut clone, 0..0, "2");
    assert_eq!(document.edits_since(start).unwrap().len(), 1);
    assert_eq!(clone.edits_since(start).unwrap().len(), 2);
    assert!(document.edits_since(clone.revision()).is_none());
}

#[test]
fn an_edit_after_a_clone_shares_the_history_it_had_instead_of_copying_it() {
    let mut document = TextDocument::new();
    for _ in 0..500 {
        let end = document.len();
        replace(&mut document, end..end, "a");
    }
    let mut clone = document.clone();
    replace(&mut clone, 0..0, "b");
    let (older, newer) = (&document.history.pieces, &clone.history.pieces);
    assert!(
        older.iter().zip(newer).take(older.len() - 1).all(|(one, other)| Arc::ptr_eq(one, other)),
        "the whole pieces are the same ones"
    );
    assert!(
        Arc::ptr_eq(&older[0].last().unwrap().1, &newer[0].last().unwrap().1),
        "the edits are shared too"
    );
}

#[test]
fn a_document_keeps_the_last_thousand_edits() {
    let mut document = TextDocument::new();
    let mut revisions = vec![document.revision()];
    for _ in 0..1_500 {
        let end = document.len();
        replace(&mut document, end..end, "a");
        revisions.push(document.revision());
    }
    assert!(document.edits_since(revisions[499]).is_none());
    assert_eq!(document.edits_since(revisions[500]).unwrap().len(), 1_000);
    assert_eq!(document.edits_since(revisions[1_499]).unwrap().len(), 1);
}

#[test]
fn a_document_keeps_the_last_megabyte_of_edit_text() {
    let big = "a".repeat(400 * 1024);
    let mut document = TextDocument::new();
    let mut revisions = vec![document.revision()];
    for _ in 0..4 {
        replace(&mut document, 0..0, &big);
        revisions.push(document.revision());
    }
    assert!(document.edits_since(revisions[0]).is_none());
    assert!(document.edits_since(revisions[1]).is_none());
    assert_eq!(document.edits_since(revisions[2]).unwrap().len(), 2);
    assert_eq!(document.edits_since(revisions[3]).unwrap().len(), 1);
}

#[test]
fn an_edit_bigger_than_the_history_leaves_no_edits_to_replay() {
    let mut document = doc("abc");
    let start = document.revision();
    replace(&mut document, 0..0, &"a".repeat(2 << 20));
    assert!(document.edits_since(start).is_none());
    assert_eq!(document.edits_since(document.revision()), Some(Vec::new()));
}

#[test]
fn debug_shows_the_length_and_none_of_the_text() {
    let shown = format!("{:?}", doc("secret text"));
    assert!(shown.contains("len: 11"), "{shown}");
    assert!(!shown.contains("secret"), "{shown}");
}

#[test]
fn a_document_is_saved_as_its_text_and_read_as_a_fresh_value() {
    let document = doc("one\ntwo");
    let saved = toml::Value::try_from(&document).unwrap();
    assert_eq!(saved, toml::Value::String("one\ntwo".into()));
    let read: TextDocument = saved.try_into().unwrap();
    assert_eq!(read, document);
    assert_ne!(read.revision(), document.revision());
    assert!(read.edits_since(document.revision()).is_none());
}

#[test]
fn a_document_can_move_between_threads() {
    fn send<T: Send>() {}
    send::<TextDocument>();
    send::<Edit>();
}

#[test]
fn a_line_is_found_by_an_offset_and_its_start_by_its_number() {
    let document = TextDocument::from("one\nd\u{fc}o\n");
    assert_eq!([0, 3, 4, 9].map(|offset| document.line_of(offset)), [0, 0, 1, 2]);
    assert_eq!([0, 1, 2, 3, 900].map(|line| document.line_start(line)), [0, 4, 9, 9, 9]);
}
