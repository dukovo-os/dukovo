// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Access keys: the assignment (a translator's key wins, then the first
//! free letter, never two the same), and buttons that show them while Alt
//! is held and are pressed by Alt with the letter.

use std::cell::RefCell;

use super::{AccessKey, Label, assign};
use crate::access::Role;
use crate::element::{Element, IntoElement};
use crate::testing::TestApp;
use crate::{Attributes, CommandState, Commands, Component, Cx, Text, button, col};

fn label(words: &str) -> Label<'_> {
    Label { words, written: None }
}

fn key(letter: char, underline: Option<std::ops::Range<usize>>) -> Option<AccessKey> {
    Some(AccessKey { key: letter, underline })
}

#[test]
fn each_label_takes_its_first_free_letter() {
    let keys = assign(&[label("Save"), label("Share"), label("Open"), label("Show")]);
    assert_eq!(
        keys,
        [key('s', Some(0..1)), key('h', Some(1..2)), key('o', Some(0..1)), key('w', Some(3..4))]
    );
}

#[test]
fn the_letters_of_a_label_are_found_past_spaces_and_marks() {
    let keys = assign(&[label("Save as"), label("Save"), label("... Add")]);
    assert_eq!(keys, [key('s', Some(0..1)), key('a', Some(1..2)), key('d', Some(5..6))]);
}

#[test]
fn a_label_with_no_free_letter_has_no_key() {
    let keys = assign(&[label("Go"), label("G"), label("o"), label("")]);
    assert_eq!(keys, [key('g', Some(0..1)), None, key('o', Some(0..1)), None]);
}

#[test]
fn a_translator_s_key_wins_over_a_first_letter() {
    let written = Label { words: "Schließen", written: Some("l") };
    let keys = assign(&[label("Sichern"), written, label("Löschen")]);
    assert_eq!(keys, [key('s', Some(0..1)), key('l', Some(3..4)), key('ö', Some(1..3))]);
}

#[test]
fn a_translator_s_key_the_label_does_not_spell_underlines_nothing() {
    let written = Label { words: "Cerrar", written: Some("x") };
    assert_eq!(assign(&[written]), [key('x', None)]);
}

#[test]
fn the_first_translator_s_key_wins_over_a_later_one_for_the_same_letter() {
    let first = Label { words: "Open", written: Some("p") };
    let second = Label { words: "Print", written: Some("P") };
    assert_eq!(assign(&[first, second]), [key('p', Some(1..2)), key('r', Some(1..2))]);
}

thread_local! {
    static RAN: RefCell<Vec<Pad>> = const { RefCell::new(Vec::new()) };
}

fn ran() -> Vec<Pad> {
    RAN.with_borrow_mut(std::mem::take)
}

#[derive(Clone, Debug, PartialEq)]
enum Pad {
    Save,
    Share,
    Send,
    Locked,
}

impl Commands for Pad {
    fn id(&self) -> &'static str {
        match self {
            Pad::Save => "pad.save",
            Pad::Share => "pad.share",
            Pad::Send => "pad.send",
            Pad::Locked => "pad.locked",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(match self {
            Pad::Save => Text::message_in("pad-save", "pad-save = Save\n"),
            Pad::Share => Text::message_in("pad-share", "pad-share = Share\n"),
            Pad::Send => Text::message_in("pad-send", "pad-send = Send\n    .access-key = n\n"),
            Pad::Locked => Text::message_in("pad-locked", "pad-locked = Lock\n"),
        })
    }
}

#[derive(Default)]
struct PadView;

impl Component for PadView {
    type Command = Pad;

    fn view(&self) -> Element<Pad> {
        col![button(Pad::Save), button(Pad::Share), button(Pad::Send), button(Pad::Locked)]
            .into_element()
    }

    fn run(&mut self, command: Pad, _: &mut Cx<PadView>) {
        RAN.with_borrow_mut(|ran| ran.push(command));
    }

    fn command_state(&self, command: &Pad) -> CommandState {
        match command {
            Pad::Locked => CommandState::unavailable(Text::verbatim("It is locked.")),
            _ => CommandState::available(),
        }
    }
}

#[test]
fn alt_and_a_buttons_key_presses_it() {
    let mut app = TestApp::showing(PadView);
    app.press("Alt+H");
    assert_eq!(ran(), [Pad::Share]);
    app.press("Alt+S");
    assert_eq!(ran(), [Pad::Save]);
    // Send's own letter, S, is taken by Save; the translator's N wins.
    app.press("Alt+N");
    assert_eq!(ran(), [Pad::Send]);
}

#[test]
fn alt_and_a_letter_no_button_has_runs_nothing() {
    let mut app = TestApp::showing(PadView);
    app.press("Alt+Z");
    app.press("S");
    assert!(ran().is_empty());
}

#[test]
fn alt_and_the_key_of_a_button_that_cannot_run_says_why() {
    let mut app = TestApp::showing(PadView);
    app.press("Alt+L");
    assert!(ran().is_empty());
    let said: Vec<String> = app.announcements().into_iter().map(|said| said.text).collect();
    assert_eq!(said, ["It is locked."]);
}

#[test]
fn a_shortcut_with_alt_before_an_access_key_still_wins() {
    // No command here has a shortcut, so the access key answers; with Ctrl
    // held it is not an access key.
    let mut app = TestApp::showing(PadView);
    app.press("Ctrl+Alt+H");
    assert!(ran().is_empty());
}

#[test]
fn buttons_underline_their_keys_only_while_alt_is_held() {
    let mut app = TestApp::showing(PadView);
    app.expect(Role::Button, "Save");
    let plain = app.drawn();
    app.hold_alt(true);
    let held = app.drawn();
    assert!(plain != held, "the letters are underlined while Alt is down");
    app.hold_alt(false);
    assert!(app.drawn() == plain, "they are drawn plain again once it is up");
}
