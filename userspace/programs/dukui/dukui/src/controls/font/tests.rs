// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the font field and its list do. A test has three families: Noto
//! Sans and JetBrains Mono, which write English, and Noto Sans Arabic.

use std::cell::RefCell;

use super::field::entries;
use super::panel::{Line, Shows};
use super::{FontFamily, font_field};
use crate::access::{Action, Role};
use crate::controls::golden::sheets;
use crate::controls::own::Own;
use crate::layout::{Size, Vector};
use crate::testing::{Announcement, TestApp};
use crate::window_tree::env::Env;
use crate::{
    Attributes, CommandState, Commands, Component, Cx, Element, IntoElement, SetsValue, Text, col,
};

thread_local! {
    static RAN: RefCell<Vec<Command>> = const { RefCell::new(Vec::new()) };
}

fn ran() -> Vec<Command> {
    RAN.with_borrow_mut(std::mem::take)
}

#[derive(Clone, Debug, PartialEq)]
enum Command {
    Font(FontFamily),
    Size(u32),
}

impl Commands for Command {
    fn id(&self) -> &'static str {
        match self {
            Command::Font(_) => "terminal.font",
            Command::Size(_) => "terminal.size",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(match self {
            Command::Font(_) => "Font",
            Command::Size(_) => "Font size",
        }))
    }

    fn same_but_value(&self, other: &Command) -> bool {
        self.id() == other.id()
    }
}

impl SetsValue<FontFamily> for Command {
    fn with_value(self, value: FontFamily) -> Command {
        Command::Font(value)
    }
}

impl SetsValue<u32> for Command {
    fn with_value(self, value: u32) -> Command {
        Command::Size(value)
    }
}

/// A terminal whose font the person chooses.
struct Terminal {
    font: FontFamily,
    size: Option<u32>,
    is_managed: bool,
}

impl Default for Terminal {
    fn default() -> Terminal {
        Terminal { font: FontFamily::mono(), size: None, is_managed: false }
    }
}

impl Component for Terminal {
    type Command = Command;

    fn run(&mut self, command: Command, _cx: &mut Cx<Terminal>) {
        RAN.with_borrow_mut(|ran| ran.push(command.clone()));
        match command {
            Command::Font(font) => self.font = font,
            Command::Size(size) => self.size = Some(size),
        }
    }

    fn view(&self) -> Element<Command> {
        let field = font_field(&self.font, Command::Font);
        let field = match self.size {
            Some(size) => field.size(size, Command::Size),
            None => field,
        };
        col![field].padding(20.0)
    }

    fn command_state(&self, _command: &Command) -> CommandState {
        if self.is_managed {
            CommandState::unavailable(Text::verbatim("Set by your school"))
        } else {
            CommandState::available()
        }
    }
}

fn showing(terminal: Terminal) -> TestApp {
    ran();
    let mut app = TestApp::showing(terminal);
    app.settle();
    app
}

/// The terminal with its list of fonts open.
fn open() -> TestApp {
    let mut app = showing(Terminal::default());
    app.click(Role::ComboBox, "Font");
    app.settle();
    said(&mut app);
    app
}

fn said(app: &mut TestApp) -> Vec<String> {
    app.announcements().into_iter().map(|Announcement { text, .. }| text).collect()
}

fn font(name: &str) -> Command {
    Command::Font(FontFamily::new(name))
}

#[test]
fn a_field_says_the_family_it_holds() {
    let mut app = showing(Terminal::default());
    assert_eq!(app.find(Role::ComboBox, "Font").value(), "JetBrains Mono");
    assert!(!app.find(Role::ComboBox, "Font").is_expanded());
}

#[test]
fn a_press_opens_the_list_with_the_keyboard_in_its_search() {
    let mut app = open();
    assert!(app.find(Role::ComboBox, "Font").is_expanded());
    for family in ["JetBrains Mono", "Noto Sans", "Noto Sans Arabic"] {
        app.find(Role::ListItem, family);
    }
    assert!(app.find(Role::ListItem, "JetBrains Mono").is_selected());
    app.type_text("noto");
    assert_eq!(app.find(Role::SearchField, "Find a font").value(), "noto");
}

#[test]
fn a_press_on_a_family_takes_it_and_closes_the_list() {
    let mut app = open();
    app.click(Role::ListItem, "Noto Sans");
    assert_eq!(ran(), [font("Noto Sans")]);
    app.expect_none(Role::ListItem, "Noto Sans");
    assert_eq!(app.find(Role::ComboBox, "Font").value(), "Noto Sans");
}

#[test]
fn the_arrows_go_through_the_families_and_enter_takes_one() {
    let mut app = open();
    app.press("Down");
    app.press("Down");
    app.press("Down");
    assert_eq!(said(&mut app), ["Noto Sans", "Noto Sans Arabic"]);
    app.press("Up");
    assert!(ran().is_empty(), "the light alone changes nothing");
    app.press("Enter");
    assert_eq!(ran(), [font("Noto Sans")]);
}

#[test]
fn a_search_finds_a_family_by_its_name_and_by_its_script() {
    let mut app = open();
    app.type_text("jet");
    app.expect_none(Role::ListItem, "Noto Sans");
    app.press("Ctrl+A");
    app.type_text("arabic");
    app.expect_none(Role::ListItem, "JetBrains Mono");
    app.press("Enter");
    assert_eq!(ran(), [font("Noto Sans Arabic")]);
}

#[test]
fn a_search_says_how_many_it_found_and_that_there_are_none() {
    let mut app = open();
    app.type_text("s");
    assert_eq!(said(&mut app).last().map(String::as_str), Some("3 fonts"));
    app.type_text("zz");
    assert_eq!(said(&mut app).last().map(String::as_str), Some("No fonts"));
    app.find(Role::Label, "No font has this name.");
    app.press("Enter");
    assert!(ran().is_empty());
}

#[test]
fn escape_and_a_press_outside_change_nothing() {
    let mut app = open();
    app.press("Down");
    app.press("Escape");
    app.expect_none(Role::ListItem, "Noto Sans");
    app.click(Role::ComboBox, "Font");
    app.drag_by((5.0, 5.0), Vector::new(0.0, 0.0));
    app.settle();
    app.expect_none(Role::ListItem, "Noto Sans");
    assert!(ran().is_empty());
}

#[test]
fn the_family_that_is_held_is_not_sent_again() {
    let mut app = open();
    app.click(Role::ListItem, "JetBrains Mono");
    assert!(ran().is_empty());
}

#[test]
fn a_family_that_is_gone_is_said_and_kept() {
    let mut app =
        showing(Terminal { font: FontFamily::new("Garden Script"), ..Terminal::default() });
    let value = app.find(Role::ComboBox, "Font").value();
    let value: String = value.chars().filter(|c| !matches!(c, '\u{2068}' | '\u{2069}')).collect();
    assert_eq!(value, "Garden Script (missing)");
    app.click(Role::ComboBox, "Font");
    app.press("Escape");
    assert!(ran().is_empty());
}

#[test]
fn the_list_of_a_family_that_is_gone_begins_at_its_first() {
    let gone = FontFamily::new("Garden Script");
    let mut app = showing(Terminal { font: gone, ..Terminal::default() });
    app.click(Role::ComboBox, "Font");
    app.press("Enter");
    assert_eq!(ran(), [font("JetBrains Mono")]);
}

#[test]
fn a_narrow_field_cuts_the_name_and_keeps_the_size() {
    let view: Element<Command> =
        font_field(&FontFamily::mono(), Command::Font).size(13, Command::Size).into_element();
    sheets("font-field-narrow", Size::new(130.0, 60.0), &view);
}

#[test]
fn the_size_has_a_box_of_its_own() {
    let mut app = showing(Terminal { size: Some(13), ..Terminal::default() });
    app.find(Role::SpinButton, "Font size").perform(Action::Focus);
    app.press("Up");
    assert_eq!(ran(), [Command::Size(14)]);
}

#[test]
fn a_font_that_cannot_be_changed_does_not_open_its_list() {
    let mut app = showing(Terminal { is_managed: true, ..Terminal::default() });
    let field = app.find(Role::ComboBox, "Font");
    assert_eq!(field.reason(), "Set by your school");
    app.click(Role::ComboBox, "Font");
    app.expect_none(Role::ListItem, "Noto Sans");
}

#[test]
fn a_family_is_kept_by_its_name() {
    let family = FontFamily::new("Noto Sans Arabic");
    let written = serde_json::to_string(&family).expect("a name is written");
    assert_eq!(written, "\"Noto Sans Arabic\"");
    assert_eq!(serde_json::from_str::<FontFamily>(&written).expect("a name is read"), family);
}

#[test]
fn the_families_that_write_the_persons_language_come_first() {
    let entries = entries(&Env::for_tests());
    let names: Vec<(&str, &str)> =
        entries.iter().map(|entry| (&*entry.family.name, &*entry.group)).collect();
    let expected =
        [("JetBrains Mono", "Latin"), ("Noto Sans", "Latin"), ("Noto Sans Arabic", "Arabic")];
    assert_eq!(names, expected);
}

#[test]
fn lists_of_fonts_in_their_variants() {
    let sample = "The quick brown fox";
    let font = |family: &str, sample: &str, at| Line::Font {
        family: family.into(),
        sample: sample.into(),
        at,
    };
    let lines = [
        Line::Group("Latin".to_owned()),
        font("JetBrains Mono", sample, 0),
        font("Noto Sans", sample, 1),
        Line::Group("Arabic".to_owned()),
        font("Noto Sans Arabic", "ا ب ت ث ج ح خ", 2),
    ];
    let shows = Shows {
        name: Text::verbatim("Font"),
        query: "",
        lines: &lines,
        count: 3,
        lit: 1,
        chosen: "JetBrains Mono",
    };
    let view: Element<Own> = col![shows.view()].padding(16.0);
    sheets("font-list", Size::new(392.0, 200.0), &view);
}

#[test]
fn font_fields_in_their_variants() {
    let field = |family: &str| font_field::<Command, _>(&FontFamily::new(family), Command::Font);
    let view: Element<Command> = col![
        field("JetBrains Mono").size(13, Command::Size),
        field("Noto Sans"),
        field("Garden Script"),
    ]
    .spacing(8.0)
    .padding(12.0);
    sheets("font-field", Size::new(300.0, 120.0), &view);
}
