// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Words looked for in a text.

use super::super::{Find, RichText};

fn ranges(find: &Find) -> Vec<(usize, usize, usize)> {
    find.places().iter().map(|place| (place.block, place.cell, place.range.start)).collect()
}

#[test]
fn words_are_found_in_every_block_and_across_styles_in_either_case() {
    let text = RichText::from_markdown(
        "# Ob\n\nThe **O**b, the ob.\n\n```\nlet ob = 1;\n```\n\n| a | b |\n|---|---|\n| 1 | OB |",
    );
    let find = Find::new(&text, "ob");
    assert_eq!(ranges(&find), [(0, 0, 0), (1, 0, 4), (1, 0, 12), (2, 0, 4), (3, 3, 0)]);
    let in_case = Find::in_case(&text, "ob");
    assert_eq!(ranges(&in_case), [(1, 0, 12), (2, 0, 4)]);
}

#[test]
fn going_on_from_the_last_place_comes_to_the_first() {
    let text = RichText::from_markdown("one two one");
    let mut find = Find::new(&text, "one");
    find.go_on();
    assert_eq!(find.chosen(), Some(1));
    find.go_on();
    assert_eq!(find.chosen(), Some(0));
    find.go_back();
    assert_eq!(find.chosen(), Some(1));
}

#[test]
fn in_a_text_that_changed_the_place_is_the_same_or_the_next_one() {
    let mut before = Find::new(&RichText::from_markdown("a\n\na\n\na"), "a");
    before.go_on();
    for (markdown, chosen) in [
        ("b a\n\n**a**\n\na", Some(1)),
        ("a\n\nb\n\na", Some(1)),
        ("a\n\na a\n\na\n\na", Some(1)),
        ("a\n\nb", Some(0)),
        ("b", None),
    ] {
        let mut find = Find::new(&RichText::from_markdown(markdown), "a");
        find.stay_at(&before);
        assert_eq!(find.chosen(), chosen, "{markdown:?}");
    }
    let mut find = Find::new(&RichText::from_markdown("a a"), "a");
    find.stay_at(&Find::default());
    assert_eq!(find.chosen(), Some(0));
}

#[test]
fn the_places_in_a_stretch_or_a_row_are_those_that_touch_it() {
    let text = RichText::from_markdown("aa aa aa\n\n| aa | b |\n|---|---|\n| b | aa |\n\naa");
    let find = Find::new(&text, "aa");
    let at = |block, cells, bytes| {
        let places = find.within(block, cells, bytes);
        places.map(|(place, is_chosen)| (place.range.start, is_chosen)).collect::<Vec<_>>()
    };
    assert_eq!(at(0, 0..1, 0..8), [(0, true), (3, false), (6, false)]);
    assert_eq!(at(0, 0..1, 2..4), [(3, false)]);
    assert_eq!(at(0, 0..1, 4..7), [(3, false), (6, false)]);
    assert_eq!(at(1, 0..2, 0..usize::MAX).len(), 1);
    assert_eq!(at(1, 2..4, 0..usize::MAX).len(), 1);
    assert_eq!(at(2, 0..1, 0..2).len(), 1);
    assert_eq!(at(3, 0..1, 0..2).len(), 0);
}

#[test]
fn no_words_and_words_that_are_nowhere_have_no_place() {
    let text = RichText::from_markdown("one");
    for words in ["", "two"] {
        let mut find = Find::new(&text, words);
        find.go_on();
        find.go_back();
        assert_eq!((find.chosen(), find.count()), (None, 0));
    }
}
