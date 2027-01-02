// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Whose typed letters are.

use super::super::Origin;
use super::*;

/// Each region's text, for those that are not as at first.
fn changed(draft: &MergeDraft, before: &MergeDraft) -> Vec<(usize, String)> {
    let of =
        |draft: &MergeDraft, region| draft.text_so_far().slice(draft.bytes(region)).into_owned();
    (0..draft.regions().len())
        .filter(|region| of(draft, *region) != of(before, *region))
        .map(|region| (region, of(draft, region)))
        .collect()
}

#[test]
fn typing_in_a_place_answers_it() {
    let mut draft = lake();
    let start = draft.bytes(FIFTH).start;
    apply(&mut draft, replace(start..start + 4, "lake"));
    let place = draft.here().unwrap();
    assert_eq!((place.region, place.typed, place.state), (FIFTH, true, &State::Open));
    assert_eq!((place.standing(), draft.open()), (Standing::Settled, 1));
    assert_eq!(draft.to_merge().state(1), &State::Answered(Answer::Typed(b"lake 5\n".to_vec())));
}

#[test]
fn what_was_typed_stays_when_another_place_is_answered_and_goes_when_its_own_is() {
    let mut draft = lake();
    let first = text(&draft);
    apply(&mut draft, MergeEdit::answer(FIFTH, Answer::One));
    let at = draft.bytes(FIFTH).end - 1;
    apply(&mut draft, replace(at..at, " and more"));
    apply(&mut draft, replace(0..0, "a line that nobody changed, "));
    apply(&mut draft, MergeEdit::answer(SECOND, Answer::Neither));
    assert!(
        text(&draft)
            .starts_with("a line that nobody changed, line 1\nline 3\nline 4\nmoon 5 and more\n")
    );
    assert!(draft.is_typed(0) && draft.is_typed(FIFTH) && !draft.is_typed(SECOND));
    assert_eq!(draft.places().count(), 2, "a line that nobody changed is no place");
    // What was there before the letters is still known.
    assert_eq!(draft.place_at(FIFTH).unwrap().answer(), Some(&Answer::One));
    apply(&mut draft, MergeEdit::answer(FIFTH, Answer::One));
    assert!(text(&draft).contains("\nmoon 5\n") && first.contains("line 2"));
}

#[test]
fn an_edit_over_several_regions_keeps_what_it_leaves_of_each() {
    let mut draft = lake();
    let before = draft.clone();
    let all = text(&draft);
    let (from, to) = (all.find("4\n").unwrap(), all.find("6\n").unwrap());
    apply(&mut draft, replace(from..to, "X"));
    assert_eq!(
        changed(&draft, &before),
        [(2, "line 3\nline X".to_owned()), (FIFTH, String::new()), (4, "6\n".to_owned())]
    );
    assert_eq!(draft.open(), 1, "a place whose lines were all taken out is answered");
    // An answer there brings lines again, each on its own.
    apply(&mut draft, MergeEdit::answer(FIFTH, Answer::One));
    assert!(text(&draft).contains("line 3\nline X\nmoon 5\n6\nmoon 7\n"));
}

/// Both sides added a line between `a` and `b`, where nothing was.
fn added() -> MergeDraft {
    draft("a\nb\n", "a\none\nb\n", "a\nother\nb\n")
}

#[test]
fn lines_put_in_where_a_place_has_none_are_the_places() {
    for (at, put) in [(1, "\nmine"), (2, "mine\n")] {
        let mut draft = added();
        // The person is somewhere else.
        draft.at = None;
        apply(&mut draft, replace(at..at, put));
        assert_eq!((text(&draft), draft.open()), ("a\nmine\nb\n".to_owned(), 0));
        let place = draft.here().unwrap();
        assert_eq!(draft.text_so_far().slice(draft.bytes(place.region)), "mine\n");
        // So an answer puts something else in their place.
        let region = place.region;
        apply(&mut draft, MergeEdit::answer(region, Answer::Other));
        assert_eq!(text(&draft), "a\nother\nb\n");
    }
    let mut windows = draft("a\r\nb\r\n", "a\r\none\r\nb\r\n", "a\r\nother\r\nb\r\n");
    apply(&mut windows, replace(1..1, "\r\nmine"));
    assert_eq!((windows.open(), text(&windows)), (0, "a\r\nmine\r\nb\r\n".to_owned()));
}

#[test]
fn a_letter_goes_to_the_line_it_stands_in_or_to_the_place_that_the_person_is_at() {
    let mut elsewhere = added();
    elsewhere.at = None;
    apply(&mut elsewhere, replace(2..2, "x"));
    assert_eq!((elsewhere.open(), text(&elsewhere)), (1, "a\nxb\n".to_owned()));
    assert!(elsewhere.is_typed(2));

    // Letter by letter, and then the end of the line.
    let mut here = added();
    for (at, letter) in [(2, "m"), (3, "e"), (4, "\n")] {
        apply(&mut here, replace(at..at, letter));
    }
    assert_eq!((here.open(), text(&here)), (0, "a\nme\nb\n".to_owned()));
    assert!(here.is_typed(1) && !here.is_typed(2));
}

#[test]
fn typing_at_the_end_goes_on_with_the_last_line() {
    let mut draft = draft("a\n", "a\n", "a\nb");
    apply(&mut draft, replace(3..3, "c"));
    assert_eq!(text(&draft), "a\nbc");
    assert_eq!(changed(&draft, &super::draft("a\n", "a\n", "a\nb")), [(1, "bc".to_owned())]);
}

#[test]
fn a_paste_of_a_megabyte_is_kept_and_an_undo_brings_it_back_after_an_answer() {
    let mut draft = lake();
    let pasted = (0..60_000).map(|at| format!("pasted line {at}\n")).collect::<Vec<_>>().concat();
    assert!(pasted.len() > 1_000_000);
    let at = draft.bytes(FIFTH).start;
    let edit = Edit::new(vec![(at..at, pasted.clone())], crate::document::EditKind::Paste, true);
    apply(&mut draft, MergeEdit::typed(edit));
    assert_eq!(draft.text_so_far().slice(draft.bytes(FIFTH)), format!("{pasted}line 5\n"));
    for line in 30_000..30_040 {
        assert_eq!(draft.line(line).origin, Some(Origin::Typed));
    }
    let with = text(&draft);
    let back = apply(&mut draft, MergeEdit::answer(FIFTH, Answer::One));
    assert!(!text(&draft).contains("pasted"));
    draft.apply(back).unwrap();
    assert_eq!(text(&draft), with);
}
