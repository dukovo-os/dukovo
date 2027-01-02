// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A teaching tip, as a person meets and answers it.

use dukui_render::color::Color;
use dukui_tokens::Token;

use super::TINT;
use crate::access::Role;
use crate::controls::golden::tokens;
use crate::element::{Element, IntoElement};
use crate::style::Scheme;
use crate::testing::{TestApp, Variants};
use crate::{Attributes, Commands, Component, Cx, Text, button, col, teaching_tip};

#[derive(Clone, Debug, PartialEq)]
enum Hint {
    Record,
    Play,
    Good,
    Never,
}

impl Commands for Hint {
    fn id(&self) -> &'static str {
        match self {
            Hint::Record => "hint.record",
            Hint::Play => "hint.play",
            Hint::Good => "hint.good",
            Hint::Never => "hint.never",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(match self {
            Hint::Record => "Record",
            Hint::Play => "Play",
            Hint::Good => "Good",
            Hint::Never => "No more hints",
        }))
    }
}

#[derive(Default)]
struct Studio {
    record_known: bool,
    play_known: bool,
    never: bool,
}

impl Component for Studio {
    type Command = Hint;

    fn view(&self) -> Element<Hint> {
        let tip = |title: &str| {
            teaching_tip(Text::data(title), Text::verbatim("Do it next time."))
                .dismiss(Hint::Good)
                .no_more(Hint::Never)
        };
        col![
            button(Hint::Record)
                .teaching_tip(!self.record_known && !self.never, tip("Record what you do")),
            button(Hint::Play).teaching_tip(!self.play_known && !self.never, tip("Play it back")),
        ]
        .padding(20.0)
    }

    fn run(&mut self, command: Hint, _cx: &mut Cx<Studio>) {
        match command {
            Hint::Good if self.record_known => self.play_known = true,
            Hint::Good => self.record_known = true,
            Hint::Never => self.never = true,
            Hint::Record | Hint::Play => {}
        }
    }
}

fn studio() -> TestApp {
    TestApp::showing(Studio::default())
}

fn said(app: &mut TestApp) -> Vec<String> {
    app.announcements().into_iter().map(|said| said.text).collect()
}

#[test]
fn a_tip_takes_no_focus_and_the_reader_hears_it_with_its_element() {
    let mut app = studio();
    assert!(app.find(Role::Button, "Record").has_focus());
    app.expect(Role::Label, "Do it next time.");
    assert_eq!(said(&mut app), ["Hint for Record: Record what you do. Do it next time."]);
}

#[test]
fn a_window_shows_one_tip_at_a_time_the_first_in_the_view() {
    let mut app = studio();
    app.expect_none(Role::Label, "Play it back");
    app.click(Role::Button, "Good");
    app.expect_none(Role::Label, "Record what you do");
    app.expect(Role::Label, "Play it back");
    app.click(Role::Button, "Good");
    app.expect_none(Role::Button, "Good");
}

#[test]
fn the_link_asks_for_no_more_hints() {
    let mut app = studio();
    app.click(Role::Link, "No more hints");
    app.expect_none(Role::Button, "Good");
}

#[test]
fn f6_reaches_it_and_back_and_escape_answers_it() {
    let mut app = studio();
    app.press("F6");
    assert!(app.find(Role::Link, "No more hints").has_focus());
    app.press("F6");
    assert!(app.find(Role::Button, "Record").has_focus());
    app.press("F6 Escape");
    app.expect_none(Role::Label, "Record what you do");
}

#[test]
fn tab_goes_into_it_after_its_element() {
    let mut app = studio();
    app.press("Tab");
    assert!(app.find(Role::Link, "No more hints").has_focus());
}

#[test]
fn escape_outside_it_leaves_it() {
    let mut app = studio();
    app.press("Escape");
    app.expect(Role::Button, "Good");
}

#[test]
fn a_tip_gives_way_to_the_open_popover_of_its_element() {
    let tip = || {
        teaching_tip::<Hint>(Text::verbatim("Record"), Text::verbatim("Do it next time."))
            .dismiss(Hint::Good)
    };
    let hinted = |element: Element<Hint>| {
        element.node.modifiers.popover.as_ref().is_some_and(|popover| popover.hint.is_some())
    };
    for open in [true, false] {
        let record = || button(Hint::Record);
        let popover_first =
            record().popover(open, |_| Hint::Play, Element::empty).teaching_tip(true, tip());
        let tip_first =
            record().teaching_tip(true, tip()).popover(open, |_| Hint::Play, Element::empty);
        assert_eq!((hinted(popover_first), hinted(tip_first)), (!open, !open), "open: {open}");
    }
}

#[test]
fn every_part_has_room_and_a_name() {
    studio().check_accessibility();
}

/// The words and the link on the tinted ground keep 4.5:1.
#[test]
fn the_words_on_the_tinted_ground_stay_readable() {
    for scheme in [Scheme::Dark, Scheme::Light, Scheme::HighContrast] {
        let tokens = tokens(scheme);
        let solid = |token| {
            let color = tokens.color(token);
            Color::rgb8(color.red, color.green, color.blue)
        };
        let ground = Color::mix(solid(Token::Pane), solid(Token::Accent), TINT);
        for token in [Token::Text, Token::Link] {
            let ratio = solid(token).contrast(ground);
            assert!(ratio >= 4.5, "{scheme:?} {token:?}: {ratio}");
        }
    }
}

#[test]
fn a_teaching_tip_in_its_variants() {
    let mut app = studio();
    app.resize(300, 190);
    app.snapshot_in("teaching_tip", Variants::SCHEMES);
}

#[test]
fn a_teaching_tip_right_to_left_with_large_text() {
    let mut app = studio();
    app.resize(420, 320);
    let rtl = crate::window_tree::env::Direction::RightToLeft;
    app.snapshot_in("teaching_tip", Variants::one(Scheme::Dark, 200, rtl));
}
