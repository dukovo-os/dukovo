// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The keyboard: answers, the way from place to place, and the stops of F6 and
//! Tab.

use super::*;
use crate::testing::Modifiers;

const SIDES: &str = "moon-phases and harbor-search";

fn in_sides(app: &mut TestApp) {
    app.find(Role::List, SIDES).perform(Action::Focus);
}

fn focused(app: &mut TestApp) -> String {
    app.focused().map_or_default(|found| found.text())
}

#[test]
fn ctrl_with_a_digit_answers_from_the_sides_and_from_the_result() {
    for (role, part) in [(Role::List, SIDES), (Role::TextField, "Result")] {
        let (mut app, seen) = Joining::new(harbor()).shown(900);
        app.find(role, part).perform(Action::Focus);
        for (key, answer) in [
            ("Ctrl+1", Answer::One),
            ("Ctrl+2", Answer::Other),
            ("Ctrl+3", Answer::Both { one_first: true }),
            ("Ctrl+0", Answer::Neither),
        ] {
            app.press(key);
            assert_eq!(seen.answer(TIDE), Some(answer), "{key} in {part}");
        }
        app.press("Ctrl+Z");
        assert_eq!(seen.answer(TIDE), Some(Answer::Both { one_first: true }), "undo in {part}");
    }
}

#[test]
fn f7_goes_to_the_next_open_place_and_past_the_last_the_app_hears_of_it() {
    let (mut app, seen) = Joining::new(harbor()).dressed(|view| view.past_end(Do::GoOn)).shown(900);
    in_sides(&mut app);
    let before = app.announcements().len();
    app.press("F7");
    assert_eq!(seen.at(), Some(LIMIT));
    assert_eq!(said(&mut app, before), ["Place 2 of 2 needs you"]);
    app.press("Shift+F7");
    assert_eq!(seen.at(), Some(TIDE));
    seen.told();
    app.press("Shift+F7");
    assert_eq!(seen.told(), [Do::GoOn(PastEnd::Previous)]);
    app.press("F7 F7");
    assert_eq!(seen.told().last(), Some(&Do::GoOn(PastEnd::Next)));
}

#[test]
fn past_the_last_place_the_person_hears_that_it_is_the_last() {
    let (mut app, _) = Joining::new(harbor()).shown(900);
    in_sides(&mut app);
    app.press("F7");
    let before = app.announcements().len();
    app.press("F7");
    assert_eq!(said(&mut app, before), ["No other place below needs you."]);
}

#[test]
fn f6_goes_from_the_sides_to_the_answers_and_the_result_and_round() {
    let (mut app, _) = Joining::new(harbor()).shown(900);
    in_sides(&mut app);
    for (key, stop) in [
        ("F6", "moon-phases"),
        ("F6", "Result"),
        ("Shift+F6", "moon-phases"),
        ("Shift+F6", MOON),
        ("F6 F6 F6", MOON),
    ] {
        app.press(key);
        assert_eq!(focused(&mut app), stop, "{key}");
    }
}

#[test]
fn arrows_go_through_the_lines_of_a_side_and_space_ticks_them_in_order() {
    let (mut app, seen) = Joining::new(harbor()).shown(900);
    in_sides(&mut app);
    assert_eq!(focused(&mut app), MOON, "the first line of the place");
    app.press("Down");
    assert_eq!(focused(&mut app), PHASE);
    app.press("Right");
    assert_eq!(focused(&mut app), OWN);
    app.press("Space");
    assert_eq!(seen.answer(TIDE), Some(Answer::Other), "the lines of a side are that side");
    app.press("Left Space");
    assert_eq!(
        seen.answer(TIDE),
        Some(Answer::Lines(vec![(Side::Other, 0), (Side::One, 0)])),
        "in the order that they were ticked in"
    );
    app.expect(Role::ListItem, &format!("{OWN}, taken, number 1"));
    app.expect(Role::ListItem, &format!("{MOON}, taken, number 2"));
    app.press("Space");
    assert_eq!(seen.answer(TIDE), Some(Answer::Other));
}

#[test]
fn what_is_picked_is_copied_as_text() {
    let (mut app, _) = Joining::new(harbor()).shown(900);
    in_sides(&mut app);
    app.press("Shift+Down Ctrl+C");
    let data = app.clipboard().expect("something was copied");
    assert_eq!(
        data.as_text().expect("text was copied"),
        "    let moon = Moon::tonight();\n    let tide = Tide::at(moon.phase());\n"
    );
}

/// By F7 and the digits alone, whatever part the keyboard was in: a button that
/// is gone after its press included.
#[test]
fn a_person_works_through_all_places_with_f7_and_the_digits() {
    let start: [(&str, Way); 4] = [
        ("the sides", |app| in_sides(app)),
        ("the result", |app| app.find(Role::TextField, "Result").perform(Action::Focus)),
        ("an answer", |app| {
            app.find(Role::Button, "Both").perform(Action::Focus);
            app.press("Space");
        }),
        ("the way on", |app| {
            app.find(Role::Link, "Next").perform(Action::Focus);
            app.press("Enter Shift+F7");
        }),
    ];
    for (part, begin) in start {
        let side = |word: &str| -> String {
            (0..120)
                .map(|at| format!("{} {at}\n", if at % 10 == 5 { word } else { "a" }))
                .collect::<Vec<_>>()
                .concat()
        };
        let draft = draft_by(&side("b"), &side("moon"), &side("tide"), Rules::NONE);
        let (mut app, seen) = Joining::new(draft).shown(900);
        begin(&mut app);
        for at in 0..12 {
            app.press(["Ctrl+1", "Ctrl+2", "Ctrl+3"][at % 3]);
            assert_eq!(seen.draft.borrow().open(), 11 - at, "from {part}, at place {at}");
            app.press("F7");
        }
        assert!(seen.draft.borrow().result().is_ok());
    }
}

type Way = fn(&mut TestApp);

#[test]
fn after_accept_and_accept_all_the_keys_go_on() {
    let base = "one\ntwo\nthree\nfour\nfive\nsix\nseven\neight\nnine\n";
    let one = "One\ntwo\nthree\nfour\nFive\nsix\nseven\neight\nNINE\n";
    let other = "one\nTwo\nthree\nfour\nfive\nSix\nseven\neight\nninth\n";
    for button in ["Accept", "Accept All Like This", "Solve It Myself"] {
        let draft = draft_by(base, one, other, Rules::ALL);
        assert_eq!((draft.open(), draft.to_look_over()), (1, 2));
        let (mut app, seen) = Joining::new(draft).shown(900);
        in_sides(&mut app);
        app.press("F7");
        app.find(Role::Button, button).perform(Action::Focus);
        app.press("Space");
        assert_eq!(seen.told().last().map(|told| matches!(told, Do::Merge(_))), Some(true));
        let open = seen.draft.borrow().open();
        app.press("Shift+F7 Shift+F7 Ctrl+2");
        assert_eq!(seen.draft.borrow().open(), open - 1, "after {button}");
    }
}

#[test]
fn f7_takes_the_keyboard_along_to_the_lines_of_the_place() {
    let (mut app, seen) = Joining::new(harbor()).shown(900);
    in_sides(&mut app);
    app.press("F7");
    assert_eq!(focused(&mut app), "moon-phases, line 17, changed, const LIMIT: usize = 50;");
    app.press("Space");
    assert_eq!((seen.answer(LIMIT), seen.answer(TIDE)), (Some(Answer::One), None));
    // A press on a line that is no place's keeps the keyboard there.
    app.press("Down Down");
    assert!(focused(&mut app).starts_with("Line 19"), "{}", focused(&mut app));
}

#[test]
fn every_press_of_f6_moves_where_the_app_has_panes_of_its_own() {
    /// A list beside a merge, each in a pane.
    struct Panes(MergeDraft);

    impl Component for Panes {
        type Command = Do;

        fn view(&self) -> Element<Do> {
            let name = Text::verbatim("a file");
            let list = crate::button(Do::GoOn(PastEnd::Next))
                .content(text(name.clone()))
                .accessible_name(name);
            crate::split![crate::pane(list), crate::pane(editor(&self.0))].into_element()
        }

        fn run(&mut self, _: Do, _: &mut Cx<Panes>) {}
    }

    let mut app = TestApp::showing(Panes(harbor()));
    app.resize(1200, 900);
    app.settle();
    app.find(Role::Button, "a file").perform(Action::Focus);
    let round = ["a file", MOON, "moon-phases", "Result"];
    for stop in round.iter().chain(&round) {
        assert_eq!(focused(&mut app), *stop);
        app.press("F6");
    }
    for stop in ["a file", "Result", "moon-phases", MOON, "a file", "Result"] {
        assert_eq!(focused(&mut app), stop, "and back");
        app.press("Shift+F6");
    }
}

#[test]
fn a_press_with_shift_picks_all_lines_up_to_it() {
    let (mut app, _) = Joining::new(harbor()).shown(900);
    let second = "moon-phases, line 6, changed,     let tide = Tide::at(moon.phase());";
    app.click(Role::ListItem, MOON);
    app.click_with(Role::ListItem, second, Modifiers::SHIFT);
    app.press("Ctrl+C");
    let lines = "    let moon = Moon::tonight();\n    let tide = Tide::at(moon.phase());\n";
    assert_eq!(app.clipboard().unwrap().as_text().unwrap(), lines);
}

#[test]
fn f7_opens_the_folded_part_that_the_place_is_in() {
    let folding: Dress = |view| view.result(|text| text.folds(&crate::Folds::by_indentation()));
    let (mut app, seen) = Joining::new(harbor()).dressed(folding).shown(900);
    in_sides(&mut app);
    app.press("F7");
    app.click(Role::Button, "What is under line 4");
    assert!(!app.find(Role::Button, "What is under line 4").is_expanded());
    in_sides(&mut app);
    app.press("Shift+F7");
    assert_eq!(seen.at(), Some(TIDE));
    assert!(app.find(Role::Button, "What is under line 4").is_expanded());
}

#[test]
fn lines_are_the_merges_where_a_document_counts_more() {
    // A document breaks a line at a form feed, and a merge does not.
    let (base, one, other) = ("\u{c}a\nb\nc\n", "\u{c}a\nmoon\nc\n", "\u{c}a\ntide\nc\n");
    let (mut app, _) = Joining::new(draft_by(base, one, other, Rules::NONE)).shown(900);
    in_sides(&mut app);
    app.press("Ctrl+C");
    assert_eq!(app.clipboard().unwrap().as_text().unwrap(), "moon\n");
    app.expect(Role::Label, "b");
}
