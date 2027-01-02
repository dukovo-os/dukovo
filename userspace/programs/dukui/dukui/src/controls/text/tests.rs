// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A text that is cut and can be opened, as a person uses it, and what a
//! message is filled in with.

use dukui_text::Weight;

use super::{Words, WordsWidget};
use crate::access::{Action, Role};
use crate::controls::golden::sheets;
use crate::element::{Element, IntoElement};
use crate::layout::Size;
use crate::testing::TestApp;
use crate::window_tree::env::{Direction, Env};
use crate::{Attributes, Commands, Component, Cx, Text, col, text};

const LONG: &str = "The library opens at nine and closes at six, but on Fridays it stays \
                    open until eight for the reading circle, which meets in the small room \
                    upstairs and welcomes anyone who has read the book, or only some of it.";

#[derive(Clone, Debug, PartialEq)]
enum Nothing {}

impl Commands for Nothing {
    fn id(&self) -> &'static str {
        match *self {}
    }

    fn attributes(&self) -> Attributes {
        match *self {}
    }

    fn message(&self) -> Option<Text> {
        match *self {}
    }
}

struct Notice {
    words: &'static str,
}

impl Component for Notice {
    type Command = Nothing;

    fn view(&self) -> Element<Nothing> {
        col![text(Text::verbatim(self.words)).max_lines(2).more()]
    }

    fn run(&mut self, command: Nothing, _cx: &mut Cx<Notice>) {
        match command {}
    }
}

fn notice(words: &'static str) -> TestApp {
    let mut app = TestApp::showing(Notice { words });
    app.resize(260, 400);
    app
}

fn height(app: &mut TestApp) -> i32 {
    app.find(Role::Label, LONG).place().expect("a place")[3]
}

#[test]
fn a_press_on_show_more_shows_all_of_it_and_show_less_closes_it() {
    let mut app = notice(LONG);
    let closed = height(&mut app);
    app.click(Role::Button, "Show more");
    assert!(height(&mut app) > closed);
    assert!(app.find(Role::Button, "Show less").is_expanded());
    app.click(Role::Button, "Show less");
    assert_eq!(height(&mut app), closed);
}

#[test]
fn the_keys_and_the_reader_open_and_close_it() {
    let mut app = notice(LONG);
    app.press("Enter");
    app.expect(Role::Button, "Show less");
    app.press("Space");
    app.expect(Role::Button, "Show more");
    app.find(Role::Button, "Show more").perform(Action::Default);
    app.expect(Role::Button, "Show less");
    app.check_accessibility();
}

#[test]
fn a_text_that_fits_has_no_link_and_is_no_stop() {
    let mut app = notice("Open today.");
    app.expect_none(Role::Button, "Show more");
    app.press("Tab");
    assert!(app.focused().is_none_or(|found| found.value() != "Open today."));
}

#[test]
fn the_reader_gets_the_whole_text_while_it_is_cut_and_right_to_left_too() {
    let mut app = notice(LONG);
    app.expect(Role::Label, LONG);
    app.set_direction(Direction::RightToLeft);
    app.click(Role::Button, "Show more");
    app.expect(Role::Button, "Show less");
}

#[test]
fn cut_texts_in_their_variants() {
    let view: Element<Nothing> = col![
        text(Text::verbatim(LONG)).max_lines(2).more(),
        text(Text::verbatim("Open today.")).max_lines(2).more(),
        text(Text::verbatim(LONG)).caption().max_lines(1).more(),
    ]
    .padding(8.0)
    .spacing(8.0);
    sheets("text_more", Size::new(250.0, 190.0), &view);
}

#[test]
fn what_a_message_is_filled_in_with_can_be_bold() {
    let words = Text::message_in("test-on", "test-on = { $folder } on { $computer }\n");
    let words = words.arg("folder", "family").arg("computer", "nas");
    let bold = |words: Words| {
        let env = Env::for_tests();
        let widget = WordsWidget::new(words.0, &env);
        let options = widget.options(&env, Direction::LeftToRight, &widget.said);
        let bold = options.weights.into_iter().map(|(range, weight)| {
            assert_eq!(weight, Weight::Bold);
            widget.said.string[range].to_owned()
        });
        bold.collect::<Vec<String>>()
    };
    assert_eq!(bold(text(words.clone()).filled_in_strong()), ["family", "nas"]);
    assert!(bold(text(words)).is_empty());
}
