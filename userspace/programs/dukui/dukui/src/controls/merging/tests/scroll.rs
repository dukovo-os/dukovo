// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! That the sides and the result show the same lines, and what a change of a
//! long merge costs: counted on every run, and measured in a release build and
//! when asked:
//!
//! ```text
//! cargo test --release -p dukui --features testing --lib -- --ignored --nocapture times_of_merging
//! ```

use std::time::Instant;

use super::super::Sends;
use super::super::link::Link;
use super::super::sides::{LAID_OUT, SidesKind};
use super::super::words::Names;
use super::*;
use crate::command::Uses;
use crate::controls::field::{CodeEditor, Merged};
use crate::controls::tests::{Cmd, E, shown_in};
use crate::element::{Act, Kind, MadeAt};
use crate::layout::Vector;
use crate::merging::tests::speed::long;
use crate::window_tree::env::Env;

const SIDES: &str = "moon-phases and harbor-search";

pub(super) fn long_draft() -> MergeDraft {
    let [base, one, other] = long();
    draft_by(&base, &one, &other, Rules::NONE)
}

/// Where the line with these words of a side is from the top of the sides, and
/// of the result.
fn tops(app: &mut TestApp, line: &str, place: &str) -> (i32, i32) {
    let top = |app: &mut TestApp, role, name: &str| app.find(role, name).place().expect("shown")[1];
    let sides = top(app, Role::ListItem, line) - top(app, Role::List, SIDES);
    let result = top(app, Role::Button, place) - top(app, Role::TextField, "Result");
    (sides, result)
}

#[test]
fn the_result_follows_the_sides_and_the_sides_the_result() {
    let (mut app, _) = Joining::new(long_draft()).shown(900);
    // Place 41 begins at line 1,004.
    let line = "moon-phases, line 1,004, changed,     let moon_1003 = harbor.find(1003, 20)?;";
    let place = "Place 41 of 200 needs you";
    let high = app.find(Role::ListItem, FIRST).place().expect("shown")[3];
    app.scroll(Role::List, SIDES, Vector::new(0.0, 1_000.0 * f64::from(high)));
    let (sides, result) = tops(&mut app, line, place);
    assert!(result >= 0, "{result}");
    app.scroll(Role::TextField, "Result", Vector::new(0.0, 40.0));
    let (after, moved) = tops(&mut app, line, place);
    assert!(after < sides && moved < result, "{sides} {after}, {result} {moved}");
}

const FIRST: &str = "moon-phases, line 4, changed,     let moon_3 = harbor.find(3, 20)?;";

#[test]
fn letters_leave_the_sides_where_they_are() {
    let (mut app, seen) = Joining::new(long_draft()).shown(900);
    app.find(Role::TextField, "Result").perform(Action::Focus);
    app.press("F7 F7 F7 F7 F7 F7 F7 F7 F7 F7");
    let place = |app: &mut TestApp| {
        let line = "moon-phases, line 254, changed,     let moon_253 = harbor.find(253, 20)?;";
        app.find(Role::ListItem, line).place().expect("in view")
    };
    let before = place(&mut app);
    for letter in ["x", "y", "z", "Enter", "Enter", "a"] {
        app.press(letter);
        assert_eq!(place(&mut app), before, "after {letter}");
    }
    assert!(seen.text().contains("xyz\n"));
}

#[test]
fn an_answer_in_a_long_merge_lays_out_what_is_in_view() {
    let (mut app, seen) = Joining::new(long_draft()).shown(900);
    app.find(Role::List, SIDES).perform(Action::Focus);
    app.press("F7 F7 F7");
    let first = LAID_OUT.get();
    assert!(first < 200, "{first} lines for the first views");
    app.press("Ctrl+1");
    assert_eq!(seen.draft.borrow().open(), 199);
    let more = LAID_OUT.get() - first;
    assert!(more < 20, "{more} lines for an answer");
}

/// The parts that draw lines, each alone: what is around them is laid out
/// again with each view.
#[test]
fn the_same_view_again_draws_no_line_anew() {
    let draft = harbor();
    let names = Names {
        one: Text::verbatim("moon-phases"),
        other: Text::verbatim("harbor-search"),
        settled_by: None,
    };
    let sends: Sends = Rc::new(|_| Act::new(Rc::new(Cmd::Save), <Cmd as Uses<Cmd>>::route()));
    let sides = || -> E {
        let kind = SidesKind {
            draft: draft.clone(),
            names: [names.one.clone(), names.other.clone()],
            colors: [None, None],
            sends: Rc::clone(&sends),
            link: Link::default(),
        };
        Element::new(Kind::Widget(Rc::new(kind)), Vec::new(), false)
    };
    let result = || -> E {
        let (draft, names) = (draft.clone(), names.clone());
        let merged = Merged { draft, names, sends: Rc::clone(&sends), link: Link::default() };
        CodeEditor::of_merge(merged, Cmd::Save, MadeAt::here())
            .accessible_name(Text::verbatim("Result"))
            .into_merge_element()
    };
    for view in [&sides as &dyn Fn() -> E, &result] {
        let mut window = shown_in(Env::for_tests(), &view(), 900.0, 600.0);
        window.paint();
        window.show(&view().node);
        assert!(!window.needs_layout() && !window.needs_paint());
    }
}

#[test]
#[ignore = "it measures times, which a release build alone has"]
fn times_of_merging() {
    let (mut app, _) = Joining::new(long_draft()).shown(900);
    app.find(Role::List, SIDES).perform(Action::Focus);
    for (what, keys) in [("an answer", "Ctrl+3"), ("the next place", "F7")] {
        let mut times: Vec<f64> = (0..30)
            .map(|_| {
                let start = Instant::now();
                app.press(keys);
                let took = start.elapsed().as_secs_f64() * 1e3;
                app.press(if what == "an answer" { "F7" } else { "Ctrl+1" });
                took
            })
            .collect();
        times.sort_by(f64::total_cmp);
        println!("{what}: {:.1} ms the usual, {:.1} ms the slowest", times[15], times[29]);
    }
}
