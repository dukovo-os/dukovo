// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the screen reader hears of live words.

use std::time::Duration;

use crate::access::Politeness;
use crate::controls::tests::Cmd;
use crate::element::{Element, IntoElement};
use crate::testing::TestApp;
use crate::{Component, Cx, Text, button, col, text};

/// A status line that shows the next of its words at each Save.
struct Line {
    words: &'static [&'static str],
    at: usize,
    politeness: Politeness,
}

fn line(words: &'static [&'static str], politeness: Politeness) -> TestApp {
    let mut app = TestApp::showing(Line { words, at: 0, politeness });
    app.settle();
    app
}

impl Component for Line {
    type Command = Cmd;

    fn view(&self) -> Element<Cmd> {
        col![text(Text::verbatim(self.words[self.at])).live(self.politeness), button(Cmd::Save),]
            .into_element()
    }

    fn run(&mut self, _command: Cmd, _cx: &mut Cx<Line>) {
        self.at += 1;
    }
}

/// What the reader was given to say after the first `before`.
fn heard(app: &mut TestApp, before: usize) -> Vec<(String, Politeness)> {
    let said = app.announcements().into_iter().skip(before);
    said.map(|said| (said.text, said.politeness)).collect()
}

fn said(words: &str, politeness: Politeness) -> (String, Politeness) {
    (words.to_owned(), politeness)
}

#[test]
fn polite_words_are_heard_as_they_change_and_not_as_they_first_show() {
    let mut app = line(&["Ready", "Copying", "Copying"], Politeness::Polite);
    assert_eq!(heard(&mut app, 0), []);
    app.run(Cmd::Save);
    assert_eq!(heard(&mut app, 0), [said("Copying", Politeness::Polite)]);
    app.advance(Duration::from_secs(2));
    app.run(Cmd::Save);
    assert_eq!(heard(&mut app, 1), []);
}

#[test]
fn assertive_words_are_heard_as_they_first_show() {
    let mut app = line(&["Disk full", "No disk"], Politeness::Assertive);
    assert_eq!(heard(&mut app, 0), [said("Disk full", Politeness::Assertive)]);
    app.advance(Duration::from_secs(2));
    app.run(Cmd::Save);
    assert_eq!(heard(&mut app, 1), [said("No disk", Politeness::Assertive)]);
}

#[test]
fn words_that_change_a_hundred_times_a_second_are_heard_once_a_second_the_newest() {
    const WORDS: [&str; 201] = {
        let mut words = ["even"; 201];
        let mut at = 1;
        while at < 201 {
            words[at] = "odd";
            at += 2;
        }
        words[200] = "the last";
        words
    };
    for politeness in [Politeness::Polite, Politeness::Assertive] {
        let mut app = line(&WORDS, politeness);
        for _ in 0..200 {
            app.run(Cmd::Save);
            app.advance(Duration::from_millis(10));
        }
        app.advance(Duration::from_secs(1));
        let heard = heard(&mut app, 0);
        assert!((2..=4).contains(&heard.len()), "{heard:?}");
        assert_eq!(heard.last(), Some(&said("the last", politeness)));
    }
}

#[test]
fn polite_words_that_change_fast_are_heard_once_a_second_the_newest() {
    let mut app = line(&["Ready", "One", "Two", "Three"], Politeness::Polite);
    for _ in 0..3 {
        app.run(Cmd::Save);
    }
    assert_eq!(heard(&mut app, 0), [said("One", Politeness::Polite)]);
    app.advance(Duration::from_millis(500));
    assert_eq!(heard(&mut app, 1), []);
    app.advance(Duration::from_millis(600));
    assert_eq!(heard(&mut app, 1), [said("Three", Politeness::Polite)]);
}
