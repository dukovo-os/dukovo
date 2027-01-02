// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A draft and its edits, one rule in each test.

mod origin;
mod plain;
mod random;
pub(crate) mod speed;
mod typing;

use super::{
    Answer, Kind, Merge, MergeDraft, MergeEdit, NotText, Rule, Rules, Side, Standing, State,
    Structure, Structures, Warning,
};
use crate::document::Edit;

pub(crate) fn draft_by(base: &str, one: &str, other: &str, rules: Rules) -> MergeDraft {
    let merge = Merge::new(base.as_bytes(), one.as_bytes(), other.as_bytes(), &rules);
    MergeDraft::new(merge).expect("the texts are text")
}

/// A draft without a rule, so that every place is open.
fn draft(base: &str, one: &str, other: &str) -> MergeDraft {
    draft_by(base, one, other, Rules::NONE)
}

fn text(draft: &MergeDraft) -> String {
    draft.text_so_far().to_string()
}

/// Ten lines, of which both sides changed line 2 and line 5, the one side
/// alone line 7 and the other side alone line 9.
fn lake() -> MergeDraft {
    let base: Vec<String> = (1..=10).map(|line| format!("line {line}\n")).collect();
    let with = |changed: &[(usize, &str)]| {
        let mut lines = base.clone();
        for (line, text) in changed {
            lines[line - 1] = format!("{text}\n");
        }
        lines.concat()
    };
    let one = with(&[(2, "moon 2"), (5, "moon 5"), (7, "moon 7")]);
    let other = with(&[(2, "tide 2"), (5, "tide 5"), (9, "tide 9")]);
    draft(&base.concat(), &one, &other)
}

/// The regions of the places of `lake`, and of what one side changed.
const SECOND: usize = 1;
const FIFTH: usize = 3;
const SEVENTH: usize = 5;
const NINTH: usize = 7;

/// A draft whose first place a rule filled in with a change that follows
/// lines the one side moved.
pub(crate) fn moved() -> MergeDraft {
    let near = "fn near(a: Place) {\n    let all = list(a);\n    sort(all);\n    first(all)\n}\n";
    let rest = "\nfn main() {\n    run();\n}\n\nfn ship() {\n    sail();\n}\n";
    let (base, one) = (format!("{near}{rest}"), format!("{}\n{near}", &rest[1..]));
    let other = format!("{}{rest}", near.replace("sort(all)", "sort(all, a)"));
    let mut merge = Merge::new(base.as_bytes(), one.as_bytes(), other.as_bytes(), &Rules::ALL);
    let none = || Structure { lists: Vec::new(), errors: 0 };
    let structures = Structures { base: none(), one: none(), other: none() };
    merge.use_structure(&structures, &Rules::ALL, |_| 0);
    MergeDraft::new(merge).expect("the texts are text")
}

/// Applies `edit`, checks that what comes back undoes it and that undoing that
/// makes it again, and gives the undo.
fn apply(draft: &mut MergeDraft, edit: MergeEdit) -> MergeEdit {
    let before = draft.clone();
    let back = draft.apply(edit).expect("the edit changes something");
    let after = draft.clone();
    let mut again = draft.clone();
    let forward = again.apply(back.clone()).expect("the undo fits");
    assert_eq!(text(&again), text(&before));
    assert_eq!(again.regions(), before.regions());
    assert_eq!(states(&again), states(&before));
    again.apply(forward).expect("the redo fits");
    assert_eq!((text(&again), states(&again)), (text(&after), states(&after)));
    back
}

fn states(draft: &MergeDraft) -> Vec<(usize, State, bool)> {
    draft.places().map(|place| (place.region, place.state.clone(), place.typed)).collect()
}

fn replace(range: std::ops::Range<usize>, text: &str) -> MergeEdit {
    MergeEdit::typed(Edit::replace(range, text))
}

#[test]
fn a_draft_begins_at_its_first_open_place_with_the_text_from_before_in_it() {
    let draft = lake();
    assert_eq!((draft.open(), draft.to_look_over(), draft.places().count()), (2, 0, 2));
    assert_eq!(draft.here().map(|place| (place.region, place.number)), Some((SECOND, 1)));
    assert_eq!(draft.result().unwrap_err().places, 2);
    let expected =
        "line 1\nline 2\nline 3\nline 4\nline 5\nline 6\nmoon 7\nline 8\ntide 9\nline 10\n";
    assert_eq!(text(&draft), expected);
    assert_eq!(draft.text_so_far().slice(draft.bytes(SEVENTH)), "moon 7\n");
}

#[test]
fn an_answer_changes_its_place_alone_and_can_be_taken_back() {
    let mut draft = lake();
    let untouched = draft.clone();
    apply(&mut draft, MergeEdit::answer(FIFTH, Answer::Other));
    assert_eq!((draft.open(), draft.here().unwrap().region), (1, FIFTH));
    let back = apply(&mut draft, MergeEdit::answer(SECOND, Answer::Both { one_first: true }));
    assert!(text(&draft).starts_with("line 1\nmoon 2\ntide 2\nline 3\nline 4\ntide 5\n"));
    assert_eq!(draft.result().map(ToString::to_string), Ok(text(&draft)));
    // An undo leads back to what it changed.
    draft.apply(MergeEdit::go_to(FIFTH));
    draft.apply(back).unwrap();
    assert_eq!(draft.here().unwrap().region, SECOND);
    apply(&mut draft, MergeEdit::reopen(FIFTH));
    assert_eq!((text(&draft), draft.open()), (text(&untouched), 2));
}

#[test]
fn what_changes_nothing_is_nothing_to_undo() {
    let mut draft = lake();
    for edit in [
        MergeEdit::go_to(0),
        MergeEdit::go_to(FIFTH),
        MergeEdit::show_before(true),
        MergeEdit::reopen(FIFTH),
        MergeEdit::accept(FIFTH),
        MergeEdit::accept_all(Rule::Words),
        MergeEdit::answer(SEVENTH, Answer::Neither),
        MergeEdit::answer(99, Answer::Neither),
        MergeEdit::make_place(99),
        MergeEdit::make_place(FIFTH),
        replace(5..1000, "no such bytes"),
    ] {
        let before = text(&draft);
        assert_eq!(draft.apply(edit.clone()), None, "{edit:?}");
        assert_eq!(text(&draft), before);
    }
    assert!(draft.shows_before());
    apply(&mut draft, MergeEdit::answer(FIFTH, Answer::One));
    assert_eq!(draft.apply(MergeEdit::answer(FIFTH, Answer::One)), None);
}

#[test]
fn an_undo_for_another_text_changes_nothing() {
    let mut draft = lake();
    let back = apply(&mut draft, MergeEdit::answer(NINTH - 4, Answer::Both { one_first: true }));
    let mut another = lake();
    let before = another.clone();
    assert_eq!(another.apply(back), None);
    assert_eq!(another, before);
}

#[test]
fn a_rule_waits_for_a_look_and_can_be_accepted_by_one_press_for_all_like_it() {
    let (base, one, other) = (
        "near(1, 2)\n\n\n\na\nb\n\n\n\nfar(1, 2)\n",
        "near(3, 2)\n\n\n\na 1\nb\n\n\n\nfar(3, 2)\n",
        "near(1, 4)\n\n\n\na\nb 1\n\n\n\nfar(1, 4)\n",
    );
    let mut draft = draft_by(base, one, other, Rules::ALL);
    let rules: Vec<Option<Rule>> = draft.places().map(|place| place.rule()).collect();
    assert_eq!(rules, [Some(Rule::Words), Some(Rule::Neighbors), Some(Rule::Words)]);
    assert_eq!((draft.open(), draft.to_look_over()), (0, 3));
    assert_eq!(draft.here().unwrap().standing(), Standing::LookOver);

    apply(&mut draft, MergeEdit::accept_all(Rule::Words));
    assert_eq!(draft.to_look_over(), 1);
    let neighbors = draft.next_place(true).unwrap();
    apply(&mut draft, MergeEdit::accept(neighbors));
    assert_eq!((draft.to_look_over(), draft.next_place(true)), (0, None));
    // "Solve it myself" is for what was accepted too.
    apply(&mut draft, MergeEdit::reopen(neighbors));
    assert_eq!(
        (draft.open(), draft.text_so_far().slice(draft.bytes(neighbors))),
        (1, "a\nb\n".into())
    );
}

#[test]
fn what_one_side_changed_becomes_a_place_with_what_it_has() {
    let mut draft = lake();
    let before = text(&draft);
    let back = apply(&mut draft, MergeEdit::make_place(SEVENTH));
    assert_eq!((text(&draft), draft.places().count(), draft.open()), (before, 3, 2));
    let place = draft.here().unwrap();
    assert_eq!((place.region, place.number, place.answer()), (SEVENTH, 3, Some(&Answer::One)));
    // The places are still named by the same regions.
    apply(&mut draft, MergeEdit::answer(SEVENTH, Answer::Other));
    assert!(text(&draft).contains("line 6\nline 7\nline 8\n"));
    draft.apply(MergeEdit::answer(SEVENTH, Answer::One));
    draft.apply(back).unwrap();
    assert_eq!(draft.regions()[SEVENTH].kind, Kind::One);
    assert_eq!((draft.places().count(), draft.here()), (2, None));
}

#[test]
fn a_change_that_followed_moved_lines_goes_back_with_its_answer() {
    let mut draft = moved();
    let (place, filled) = (draft.here().unwrap().region, text(&draft));
    assert!(filled.contains("sort(all, a)"));
    apply(&mut draft, MergeEdit::answer(place, Answer::One));
    assert!(text(&draft).contains("sort(all);"), "the lines are as they were moved");

    // What was typed there stays.
    let mut draft = moved();
    let at = filled.find("sort(all, a)").unwrap();
    apply(&mut draft, replace(at..at, "quick_"));
    apply(&mut draft, MergeEdit::answer(place, Answer::One));
    assert!(text(&draft).contains("quick_sort(all, a)"));

    let mut draft = moved();
    apply(&mut draft, MergeEdit::make_place(place));
    assert_eq!((text(&draft), draft.to_look_over()), (filled, 0));
    assert_eq!(draft.places().count(), 2, "the lines that it was carried to are one as well");
}

#[test]
fn a_last_line_gets_its_end_only_while_something_is_below() {
    let mut draft = draft("a", "a\none", "a\nother");
    let place = draft.here().unwrap().region;
    assert_eq!(text(&draft), "a");
    apply(&mut draft, MergeEdit::answer(place, Answer::Both { one_first: true }));
    assert_eq!(text(&draft), "a\none\nother");
    apply(&mut draft, MergeEdit::answer(place, Answer::One));
    assert_eq!(text(&draft), "a\none");

    // A region above whose last line has no end of its own.
    let mut draft = self::draft("x\na\n\n\nb\n", "x\nA\n\n\nb\n", "x\na\n\n\nb");
    assert_eq!(text(&draft), "x\nA\n\n\nb");
    let last = draft.regions().len() - 1;
    apply(&mut draft, MergeEdit::make_place(last));
    apply(&mut draft, MergeEdit::answer(last, Answer::Typed(b"b\nc\n".to_vec())));
    assert_eq!(text(&draft), "x\nA\n\n\nb\nc\n");
}

#[test]
fn f7_goes_to_the_open_places_and_then_to_those_to_look_over() {
    let (base, one, other) = (
        "near(1, 2)\n\n\n\na\n\n\n\nfar(1, 2)\n\n\n\nb\n",
        "near(3, 2)\n\n\n\na 1\n\n\n\nfar(3, 2)\n\n\n\nb 1\n",
        "near(1, 4)\n\n\n\na 2\n\n\n\nfar(1, 4)\n\n\n\nb 2\n",
    );
    let mut draft = draft_by(base, one, other, Rules { words: true, ..Rules::NONE });
    let way = |draft: &mut MergeDraft, forward: bool| {
        let mut way = vec![draft.here().unwrap().number];
        while let Some(next) = draft.next_place(forward) {
            draft.apply(MergeEdit::go_to(next));
            way.push(draft.here().unwrap().number);
        }
        way
    };
    let (there, back) = (way(&mut draft, true), way(&mut draft, false));
    assert_eq!((there, back), (vec![2, 4, 1, 3], vec![3, 1, 4, 2]));
    // From one that was just answered it goes on below.
    let here = draft.here().unwrap().region;
    draft.apply(MergeEdit::answer(here, Answer::One));
    assert_eq!(way(&mut draft, true), [2, 4, 1, 3]);
    let here = draft.here().unwrap().region;
    draft.apply(MergeEdit::accept(here));
    assert_eq!(way(&mut draft, false), [3, 1, 4]);
}

#[test]
fn ticks_are_kept_in_their_order_and_are_a_side_where_they_are_all_of_it() {
    let mut draft = draft("a\n", "one 1\none 2\n", "other 1\nother 2\n");
    let place = draft.here().unwrap().region;
    assert_eq!(draft.ticked(place), []);
    let mut tick = |side, line, on| {
        let answer = draft.answer_with(place, &[(side, line)], on);
        draft.apply(MergeEdit::answer(place, answer.clone()));
        (answer, text(&draft))
    };
    let second = (Side::Other, 1);
    assert_eq!(tick(Side::Other, 1, true).1, "other 2\n");
    let (answer, text) = tick(Side::One, 0, true);
    assert_eq!(answer, Answer::Lines(vec![second, (Side::One, 0)]));
    assert_eq!(text, "other 2\none 1\n");
    assert_eq!(tick(Side::Other, 1, false).1, "one 1\n");
    assert_eq!(tick(Side::One, 1, true).0, Answer::One);
    assert_eq!(tick(Side::One, 0, false).1, "one 2\n");
    assert_eq!(tick(Side::One, 1, false).0, Answer::Neither);
}

#[test]
fn operators_of_different_rank_are_told_of_until_the_person_types() {
    let mut draft = draft_by("go(a)\n", "go(b || a)\n", "go(a && c)\n", Rules::ALL);
    let place = draft.here().unwrap().region;
    let mixed = Some(Warning::MixedOperators { looser: "||", tighter: "&&" });
    assert_eq!(draft.warning(place), mixed);
    apply(&mut draft, MergeEdit::answer(place, Answer::Both { one_first: true }));
    assert_eq!(text(&draft), "go(b || a && c)\n");
    let mixed = Some(Warning::MixedOperators { looser: "||", tighter: "&&" });
    assert_eq!(draft.warning(place), mixed);
    apply(
        &mut draft,
        MergeEdit::typed(Edit::new(
            vec![(3..3, "(".into()), (9..9, ")".into())],
            crate::document::EditKind::Typing,
            true,
        )),
    );
    assert_eq!((text(&draft), draft.warning(place)), ("go((b || a) && c)\n".into(), None));
}

#[test]
fn three_empty_texts_are_a_draft_that_can_be_typed_in() {
    let mut draft = draft("", "", "");
    assert_eq!((draft.open(), draft.here()), (0, None));
    apply(&mut draft, replace(0..0, "hello\n"));
    assert_eq!(draft.result().unwrap().to_string(), "hello\n");
    assert_eq!(draft.to_merge().result().unwrap(), b"hello\n");
}

#[test]
fn bytes_that_are_no_text_are_refused_and_never_changed() {
    let text: &[u8] = b"a\nb\n";
    let bytes: &[u8] = b"a\n\xff\xfe\n";
    for (side, [base, one, other]) in [
        (Side::Base, [bytes, text, text]),
        (Side::One, [text, bytes, text]),
        (Side::Other, [text, text, bytes]),
    ] {
        let refused = MergeDraft::new(Merge::new(base, one, other, &Rules::ALL)).unwrap_err();
        assert_eq!(refused, NotText { side: Some(side) });
    }
    let mut merge = Merge::new(text, b"a\nc\n", b"a\nd\n", &Rules::ALL);
    merge.answer(0, Answer::Typed(bytes.to_vec()));
    assert_eq!(MergeDraft::new(merge).unwrap_err(), NotText { side: None });

    let mut draft = lake();
    let before = draft.clone();
    assert_eq!(draft.apply(MergeEdit::answer(FIFTH, Answer::Typed(bytes.to_vec()))), None);
    assert_eq!(draft, before);
}

#[test]
fn an_undo_leads_to_the_place_it_changed_and_not_to_the_one_above_it() {
    // Places that touch, as lines that both sides added alike part them.
    let shared = "use harbor;\nuse moon;\nuse ship;\nuse tide;\n";
    let (one, other) = (format!("{shared}let a = 1;\n"), format!("{shared}let a = 2;\n"));
    let rules = Rules { same_change: true, ..Rules::NONE };
    let mut draft = draft_by("let a = 0;\n", &one, &other, rules);
    let places: Vec<usize> = draft.places().map(|place| place.region).collect();
    assert_eq!(places, [0, 1]);
    let back = draft.apply(MergeEdit::answer(1, Answer::One)).unwrap();
    draft.apply(MergeEdit::go_to(0));
    let again = draft.apply(back).unwrap();
    assert_eq!(draft.here().unwrap().region, 1);
    draft.apply(MergeEdit::go_to(0));
    draft.apply(again).unwrap();
    assert_eq!(draft.here().unwrap().region, 1);
}

#[test]
fn a_draft_that_was_put_away_has_the_lines_that_the_person_joined() {
    let mut draft = lake();
    for place in [SECOND, FIFTH] {
        apply(&mut draft, MergeEdit::answer(place, Answer::One));
    }
    // The line of a place goes on with the one below it, which nobody changed.
    let end = draft.bytes(FIFTH).end;
    apply(&mut draft, replace(end - 1..end, ", "));
    assert!(text(&draft).contains("moon 5, line 6\n"));
    let put_away = draft.to_merge();
    assert_eq!(put_away.result().unwrap(), text(&draft).as_bytes());
    assert_eq!(text(&MergeDraft::new(put_away).unwrap()), text(&draft));
}

#[test]
fn a_recording_keeps_every_edit_and_its_undo() {
    use crate::recording::kept::Own;
    let mut draft = moved();
    let place = draft.here().unwrap().region;
    let lines = Answer::Lines(vec![(Side::Other, 2), (Side::One, 0)]);
    let edits = [
        MergeEdit::accept_all(Rule::Moved),
        MergeEdit::accept(place),
        MergeEdit::answer(place, lines),
        replace(0..2, "fun"),
        MergeEdit::answer(place, Answer::Typed(b"ours\n".to_vec())),
        MergeEdit::answer(place, Answer::Both { one_first: false }),
        MergeEdit::make_place(0),
        MergeEdit::reopen(place),
        MergeEdit::go_to(0),
        MergeEdit::show_before(true),
    ];
    for edit in edits {
        let undo = draft.apply(edit.clone());
        for edit in [Some(edit), undo].into_iter().flatten() {
            assert_eq!(MergeEdit::back(&edit.keep().unwrap()), Some(edit));
        }
    }
}
