// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The row of answers: what a press, a key and the reader make of a place, and
//! that none of them gets past the app's refusal.

use super::*;
use crate::controls::merging::offers_change;
use crate::merging::Rule;
use crate::merging::tests::moved;

/// What a person does to an app.
type Way<'a> = &'a dyn Fn(&mut TestApp);

const BOTH: Answer = Answer::Both { one_first: true };

#[test]
fn a_press_on_an_answer_gives_it_to_the_place_and_marks_it() {
    let (mut app, seen) = Joining::new(harbor()).shown(900);
    assert_eq!(seen.at(), Some(TIDE), "the first place that needs the person");
    app.click(Role::Button, "Both");
    assert_eq!(seen.answer(TIDE), Some(BOTH));
    let text = seen.text();
    assert!(text.contains("moon.phase());\n    let tide = Tide::of(&harbors[0]);\n"), "{text}");
    app.expect(Role::Button, "Both, taken");
    app.click(Role::Button, "harbor-search");
    assert_eq!(seen.answer(TIDE), Some(Answer::Other));
    app.expect(Role::Button, "harbor-search, taken");
    app.expect(Role::Button, "Both");
}

#[test]
fn what_was_answered_is_told_once_with_what_the_result_is() {
    let (mut app, _) = Joining::new(harbor()).shown(900);
    let before = app.announcements().len();
    app.click(Role::Button, "moon-phases");
    assert_eq!(said(&mut app, before), ["Place 1: moon-phases. 1 place needs you."]);
}

#[test]
fn a_rule_says_what_it_did_and_is_accepted_alone_with_all_like_it_or_not() {
    let base = "one\ntwo\nthree\nfour\nfive\nsix\n";
    let (one, other) = ("One\ntwo\nthree\nfour\nFive\nsix\n", "one\nTwo\nthree\nfour\nfive\nSix\n");
    let filled = || draft_by(base, one, other, Rules::ALL);
    assert_eq!(filled().to_look_over(), 2);
    let (mut app, seen) = Joining::new(filled()).shown(900);
    app.within(Role::Group, "Answers").expect(Role::Heading, "Look over place 1 of 2");
    app.within(Role::Group, "Answers")
        .expect(Role::Label, "The sides changed lines beside each other");
    let places: Vec<usize> = filled().places().map(|place| place.region).collect();
    let offers = |seen: &Seen| offers_change(&seen.draft.borrow(), places[0]);
    assert!(!offers(&seen), "the buttons beside it offer more");
    app.click(Role::Button, "Accept");
    assert!(offers(&seen), "what was accepted can still be another");
    assert_eq!(seen.draft.borrow().to_look_over(), 1);
    assert_eq!(seen.told(), [Do::Merge(MergeEdit::accept(places[0]))]);

    drop(app);
    let (mut app, seen) = Joining::new(filled()).shown(900);
    app.click(Role::Button, "Accept All Like This");
    assert_eq!(seen.told(), [Do::Merge(MergeEdit::accept_all(Rule::Neighbors))]);
    assert_eq!(seen.draft.borrow().to_look_over(), 0);

    drop(app);
    let (mut app, seen) = Joining::new(filled()).shown(900);
    app.click(Role::Button, "Solve It Myself");
    assert_eq!(standing(&seen, places[0]), Standing::Open);
    app.expect(Role::Button, "Both");
}

#[test]
fn one_rule_alone_offers_to_accept_no_others() {
    let (mut app, _) = Joining::new(moved()).shown(900);
    app.expect(Role::Button, "Accept");
    app.expect_none(Role::Button, "Accept All Like This");
}

#[test]
fn what_it_was_before_opens_over_the_lines_and_closes() {
    let (mut app, seen) = Joining::new(harbor()).shown(900);
    let line = "Before, line 5,     let tide = Tide::now();";
    app.expect_none(Role::ListItem, line);
    app.click(Role::Button, "Show What It Was Before");
    assert!(seen.draft.borrow().shows_before());
    app.expect(Role::ListItem, line);
    app.click(Role::Button, "Hide What It Was Before");
    app.expect_none(Role::ListItem, line);
}

#[test]
fn operators_that_meet_are_told_by_name_beside_the_answers() {
    let base = "if ready {\n";
    let (one, other) = ("if calm && ready {\n", "if ready || late {\n");
    let (mut app, seen) = Joining::new(draft_by(base, one, other, Rules::ALL)).shown(900);
    let region = seen.at().expect("a place");
    let warns = seen.draft.borrow().warning(region).is_some();
    assert!(warns, "{:?}", seen.text());
    let words = "“||” and “&&” come together here. Parentheses may be needed to mean what each \
                 side meant.";
    app.expect(Role::Label, words);
}

#[test]
fn what_cannot_be_done_is_dim_and_says_why_on_every_way() {
    let (mut app, seen) = Joining::new(harbor()).locked().shown(900);
    let why = "The merge is over";
    assert_eq!(app.find(Role::Button, "Both").reason(), why);
    assert_eq!(app.find(Role::ListItem, MOON).reason(), why);
    let at = box_of(&mut app, MOON);
    app.find(Role::List, "moon-phases and harbor-search").perform(Action::Focus);
    let ways: [(&str, Way<'_>); 4] = [
        ("Ctrl+3", &|app| app.press("Ctrl+3")),
        ("Space", &|app| app.press("Space")),
        ("F7", &|app| app.press("F7")),
        ("a press on a box", &|app| click_at(app, at)),
    ];
    for (way, act) in ways {
        let before = app.announcements().len();
        act(&mut app);
        assert_eq!(seen.told(), [], "{way}");
        assert_eq!(said(&mut app, before), [why], "{way}");
    }
}
