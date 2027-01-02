// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The result: typing in it, the bars between its lines, and what stands over
//! it.

use super::super::words::Names;
use super::*;
use crate::standard::Standard;
use crate::window_tree::env::Env;
use crate::{Diagnostic, Diagnostics, Edit, Severity};

fn result(app: &mut TestApp) -> String {
    app.find(Role::TextField, "Result").value()
}

#[test]
fn what_is_typed_at_a_place_is_its_answer_and_one_undo_takes_the_run_back() {
    let (mut app, seen) = Joining::new(harbor()).shown(900);
    app.click(Role::Button, "moon-phases");
    app.find(Role::TextField, "Result").perform(Action::Focus);
    let before = seen.text();
    // The cursor goes to the place, whose first line it starts.
    app.press("End");
    app.type_text(" // low");
    let typed = seen.text();
    assert!(typed.contains("let moon = Moon::tonight(); // low\n"), "{typed}");
    assert!(seen.draft.borrow().is_typed(TIDE));
    app.expect(Role::Label, "moon-phases, and you typed");
    app.press("Ctrl+Z");
    assert_eq!(seen.text(), before);
    app.expect_none(Role::Label, "moon-phases, and you typed");
    app.press("Ctrl+Z");
    assert_eq!(standing(&seen, TIDE), Standing::Open);
    app.press("Ctrl+Shift+Z Ctrl+Shift+Z");
    assert_eq!(seen.text(), typed);
}

#[test]
fn an_answer_changes_the_text_that_the_result_shows() {
    let (mut app, seen) = Joining::new(harbor()).shown(900);
    app.click(Role::Button, "harbor-search");
    assert_eq!(result(&mut app), seen.text());
    assert!(result(&mut app).contains("Tide::of(&harbors[0])"));
}

#[test]
fn a_bar_says_who_settled_lines_and_change_it_makes_them_a_place() {
    let (mut app, seen) = Joining::new(harbor()).shown(900);
    app.expect(Role::Button, "Place 1 of 2 needs you");
    let bar = "Settled already: only harbor-search changed it. Change it";
    app.find(Role::Button, bar).perform(Action::Default);
    assert_eq!(seen.draft.borrow().places().count(), 3);
    assert_eq!(seen.at(), Some(HOURS));
    assert_eq!(seen.answer(HOURS), Some(Answer::Other), "what was there is its answer");
    app.expect(Role::Button, "Place 2 of 3: harbor-search");
    app.press("Ctrl+Z");
    assert_eq!(seen.draft.borrow().places().count(), 2);
    // With the pointer, on the words at the end of the bar.
    let [x, y, width, height] =
        app.find(Role::Button, bar).place().expect("in view").map(f64::from);
    click_at(&mut app, (x + width - 20.0, y + height / 2.0));
    assert_eq!(seen.draft.borrow().places().count(), 3);
}

#[test]
fn a_press_on_a_bar_goes_to_its_place() {
    let (mut app, seen) = Joining::new(harbor()).shown(900);
    app.press("F7");
    let name = "Place 2 of 2 needs you";
    let [x, y, _, height] = app.find(Role::Button, name).place().expect("in view").map(f64::from);
    app.click(Role::Link, "Previous");
    assert_eq!(seen.at(), Some(TIDE));
    click_at(&mut app, (x + 40.0, y + height / 2.0));
    assert_eq!(seen.at(), Some(LIMIT));
}

#[test]
fn over_the_result_stand_what_was_before_and_the_ways_on() {
    let (mut app, seen) = Joining::new(harbor()).dressed(|view| view.past_end(Do::GoOn)).shown(900);
    app.expect(Role::Label, "let tide = Tide::now();");
    app.click(Role::Link, "Next");
    assert_eq!(seen.at(), Some(LIMIT));
    app.expect(Role::Label, "const LIMIT: usize = 20;");
    seen.told();
    app.click(Role::Link, "Next");
    assert_eq!(seen.told(), [Do::GoOn(PastEnd::Next)]);
}

#[test]
fn lines_that_nobody_is_said_to_have_settled_say_which_side_changed_them() {
    let draft = harbor();
    let names = Names {
        one: Text::verbatim("moon-phases"),
        other: Text::verbatim("harbor-search"),
        settled_by: None,
    };
    let words = |names: &Names, draft: &MergeDraft| {
        let env = Env::for_tests();
        env.text(&names.over(draft, HOURS)).replace(['\u{2068}', '\u{2069}'], "")
    };
    assert_eq!(words(&names, &draft), "Only harbor-search changed it");
    let mut typed = draft.clone();
    let at = typed.text_so_far().to_string().find("MOORING").expect("the other side's word");
    typed.apply(MergeEdit::typed(Edit::replace(at..at, "HARBOR + ")));
    assert_eq!(words(&names, &typed), "Only harbor-search changed it, and you typed");
    let by = Names { settled_by: Some(Text::verbatim("Settled already")), ..names };
    assert_eq!(words(&by, &draft), "Settled already: only harbor-search changed it");
}

/// Marks the word of the other side's that a checker does not know, wherever it
/// is in the result.
fn checked(view: MergeEditor<Do, Do>) -> MergeEditor<Do, Do> {
    let document = view.draft.text_so_far();
    let text = document.to_string();
    let found = text.match_indices("MOORING").map(|(at, word)| {
        let words = Text::verbatim("Nothing has this name.");
        Diagnostic::new(at..at + word.len(), Severity::Mistake, words)
    });
    let found = Diagnostics::new(document, found.collect::<Vec<_>>());
    view.result(move |editor| editor.diagnostics(&found))
}

#[test]
fn what_a_checker_found_in_the_result_moves_with_it_and_keeps_its_keys() {
    // The answer stands over the mistake, and has other lines each time.
    for answer in ["Ctrl+1", "Ctrl+3", "Ctrl+0"] {
        let (mut app, _) = Joining::new(harbor()).dressed(checked).shown(900);
        app.find(Role::TextField, "Result").perform(Action::Focus);
        app.press(answer);
        let before = app.announcements().len();
        app.run_standard(Standard::NextProblem);
        assert_eq!(said(&mut app, before), ["Mistake: Nothing has this name."], "{answer}");
        app.press("Ctrl+Shift+Right Ctrl+C");
        let data = app.clipboard().expect("the word was copied");
        assert_eq!(data.as_text(), Some("MOORING"), "{answer}");
    }
}

#[test]
fn the_result_has_the_find_bar_of_every_editor_and_the_answers_keep_their_keys() {
    let (mut app, seen) = Joining::new(harbor()).shown(900);
    app.find(Role::TextField, "Result").perform(Action::Focus);
    app.press("Ctrl+F");
    app.type_text("harbors");
    app.expect(Role::Label, "2 of 2");
    app.press("Ctrl+2");
    assert_eq!(seen.answer(TIDE), Some(Answer::Other));
    app.expect(Role::Label, "3 of 3");
}

/// An app that opens the next text in the same editor when the person goes past
/// the last place.
struct OneAfterAnother {
    draft: MergeDraft,
    next: Vec<MergeDraft>,
    seen: Seen,
}

impl Component for OneAfterAnother {
    type Command = Do;

    fn view(&self) -> Element<Do> {
        editor(&self.draft).past_end(Do::GoOn).into_element()
    }

    fn run(&mut self, command: Do, _: &mut Cx<OneAfterAnother>) {
        match command {
            Do::Merge(edit) => drop(self.draft.apply(edit)),
            Do::GoOn(_) => {
                if let Some(next) = self.next.pop() {
                    self.draft = next;
                }
            }
        }
        *self.seen.draft.borrow_mut() = self.draft.clone();
    }
}

#[test]
fn another_text_in_the_same_editor_begins_afresh_under_the_hands_of_the_person() {
    for part in ["Result", "moon-phases and harbor-search"] {
        let small = draft_by("a\nb\n", "a\nmoon\n", "a\ntide\n", Rules::NONE);
        let same = draft_by("a\n", "a\n", "a\n", Rules::NONE);
        let empty = draft_by("", "", "", Rules::NONE);
        let draft = super::scroll::long_draft();
        let seen = Seen { draft: Rc::new(RefCell::new(draft.clone())), told: Rc::default() };
        let next = vec![empty, same, small];
        let app = OneAfterAnother { draft, next, seen: seen.clone() };
        let mut app = TestApp::showing(app);
        app.resize(900, 900);
        app.settle();
        let role = if part == "Result" { Role::TextField } else { Role::List };
        app.find(role, part).perform(Action::Focus);
        app.press("Shift+F7");
        assert_eq!((seen.text(), seen.at()), ("a\nb\n".to_owned(), Some(1)));
        app.press("Ctrl+2 Down Up Space");
        app.press("Shift+F7");
        assert_eq!((seen.text(), seen.at()), ("a\n".to_owned(), None));
        app.press("Ctrl+1 Down Left Right End");
        assert_eq!(seen.text(), "a\n", "there is no place to answer");
        app.press("Shift+F7");
        app.press("Down Ctrl+C");
        app.find(Role::TextField, "Result").perform(Action::Focus);
        app.type_text("x");
        assert_eq!(seen.text(), "x", "from {part}");
    }
}

#[test]
fn the_reader_hears_a_place_once_and_its_answer_once() {
    let (mut app, _) = Joining::new(harbor())
        .dressed(|view| {
            view.side(Side::One, Text::verbatim("moon-phases"), text(Text::verbatim("Ana, today")))
        })
        .shown(900);
    let sides = "moon-phases and harbor-search";
    app.within(Role::List, sides).expect(Role::Label, "Ana, today");
    app.find(Role::List, sides).perform(Action::Focus);
    let mut heard = Vec::new();
    for keys in ["F7", "Right", "Ctrl+2", "Ctrl+2", "Shift+F7"] {
        let before = app.announcements().len();
        app.press(keys);
        heard.push((said(&mut app, before), app.focused().map_or_default(|found| found.text())));
    }
    let own = "harbor-search, line 16, changed, const LIMIT: usize = map::HARBORS;";
    let line = |words: &str| words.to_owned();
    assert_eq!(
        heard,
        [
            (
                vec![line("Place 2 of 2 needs you")],
                line("moon-phases, line 17, changed, const LIMIT: usize = 50;")
            ),
            (vec![], line(own)),
            (vec![line("Place 2: harbor-search. 1 place needs you.")], format!("{own}, taken")),
            (vec![], format!("{own}, taken")),
            (vec![line("Place 1 of 2 needs you")], line(OWN)),
        ]
    );
}
