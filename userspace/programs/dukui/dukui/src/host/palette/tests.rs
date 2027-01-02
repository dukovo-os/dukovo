// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The palette and the shortcuts window, driven as a person drives them:
//! Ctrl+Shift+P opens the palette over a pad of buttons, typing filters
//! it, Up, Down and Enter run an entry as its control would, Escape
//! closes it, and Ctrl+? lists the keys.

use std::cell::RefCell;

use crate::access::Role;
use crate::command::{Keyed, KeyedMake, SetsValue};
use crate::element::{Element, IntoElement};
use crate::testing::TestApp;
use crate::{Attributes, CommandState, Commands, Component, Cx, Origin, Text, button, col, slider};

thread_local! {
    /// The commands the pad ran, each with its origin.
    static RAN: RefCell<Vec<(Pad, Origin)>> = const { RefCell::new(Vec::new()) };
}

fn ran() -> Vec<(Pad, Origin)> {
    RAN.with_borrow_mut(std::mem::take)
}

#[derive(Clone, Debug, PartialEq)]
enum Pad {
    Clear,
    Note(u8),
    Fold,
}

impl Commands for Pad {
    fn id(&self) -> &'static str {
        match self {
            Pad::Clear => "pad.clear",
            Pad::Note(_) => "pad.note",
            Pad::Fold => "pad.fold",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            Pad::Clear => Attributes::new().shortcuts(&["Ctrl+L"]).gamepad(&["South"]),
            Pad::Note(_) => Attributes::new(),
            Pad::Fold => Attributes::new().shortcuts(&["Ctrl+K Ctrl+F"]),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(match self {
            Pad::Clear => {
                Text::message_in("pad-clear", "pad-clear = Clear\n    .keywords = erase, wipe\n")
            }
            Pad::Note(1) => Text::verbatim("Note 1"),
            Pad::Note(_) => Text::verbatim("Note 2"),
            Pad::Fold => Text::verbatim("Fold"),
        })
    }

    fn keyed() -> Vec<Keyed<Pad>> {
        vec![Keyed { keys: &["Ctrl+K Ctrl+F"], make: KeyedMake::Whole(Pad::Fold) }]
    }
}

/// Clear and Note 1 as buttons, and Note 2, which cannot run, offered.
#[derive(Default)]
struct PadView;

impl Component for PadView {
    type Command = Pad;

    fn view(&self) -> Element<Pad> {
        col![button(Pad::Clear), button(Pad::Note(1)).offer(Pad::Note(2))].into_element()
    }

    fn run(&mut self, command: Pad, cx: &mut Cx<PadView>) {
        let origin = cx.origin().clone();
        RAN.with_borrow_mut(|ran| ran.push((command, origin)));
    }

    fn command_state(&self, command: &Pad) -> CommandState {
        match command {
            Pad::Note(2) => CommandState::unavailable(Text::verbatim("Page 2 is locked.")),
            _ => CommandState::available(),
        }
    }
}

fn focused(app: &mut TestApp) -> Option<String> {
    app.focused().map(|found| found.text())
}

fn type_in(app: &mut TestApp, words: &str) {
    for letter in words.chars() {
        match letter {
            ' ' => app.press("Space"),
            _ => app.press(&letter.to_string()),
        }
    }
}

fn open(app: &mut TestApp) {
    app.press("Ctrl+Shift+P");
    app.expect(Role::Dialog, "Command Palette");
}

#[test]
fn ctrl_shift_p_opens_the_palette_with_the_search_field_focused() {
    let mut app = TestApp::showing(PadView);
    app.expect_none(Role::Dialog, "Command Palette");
    open(&mut app);
    app.expect(Role::SearchField, "Search commands");
    assert_eq!(focused(&mut app).as_deref(), Some("Search commands"));
    for label in ["Clear", "Note 1", "Note 2", "Fold", "Undo", "Show Keyboard Shortcuts", "Quit"] {
        app.expect(Role::ListItem, label);
    }
}

#[test]
fn typing_filters_by_label_and_by_keywords_in_english() {
    let mut app = TestApp::showing(PadView);
    open(&mut app);
    type_in(&mut app, "note");
    app.expect(Role::ListItem, "Note 1");
    app.expect(Role::ListItem, "Note 2");
    app.expect_none(Role::ListItem, "Clear");
    assert_eq!(app.find(Role::SearchField, "Search commands").value(), "note");
    app.press("Backspace");
    app.press("Backspace");
    app.press("Backspace");
    app.press("Backspace");
    app.expect(Role::ListItem, "Clear");
    type_in(&mut app, "wipe");
    app.expect(Role::ListItem, "Clear");
    app.expect_none(Role::ListItem, "Note 1");
    type_in(&mut app, "zzz");
    app.expect_none(Role::ListItem, "Clear");
    app.expect(Role::Label, "No command matches.");
}

#[test]
fn enter_runs_the_choice_with_the_person_as_origin() {
    let mut app = TestApp::showing(PadView);
    open(&mut app);
    assert!(app.find(Role::ListItem, "Clear").description().is_empty());
    app.press("Down");
    app.press("Enter");
    app.expect_none(Role::Dialog, "Command Palette");
    assert_eq!(ran(), [(Pad::Note(1), Origin::Person)]);
}

#[test]
fn an_entry_with_no_offer_runs_through_the_command_that_answers_its_key() {
    let mut app = TestApp::showing(PadView);
    open(&mut app);
    type_in(&mut app, "fold");
    app.press("Enter");
    assert_eq!(ran(), [(Pad::Fold, Origin::Person)]);
}

#[test]
fn an_unavailable_command_is_dim_with_its_reason_and_runs_nothing() {
    let mut app = TestApp::showing(PadView);
    open(&mut app);
    type_in(&mut app, "note 2");
    let entry = app.find(Role::ListItem, "Note 2");
    assert_eq!(entry.description(), "Page 2 is locked.");
    assert!(!entry.is_enabled());
    app.press("Enter");
    assert!(ran().is_empty());
    app.expect_none(Role::Dialog, "Command Palette");
}

#[test]
fn escape_closes_the_palette_and_the_focus_goes_back() {
    let mut app = TestApp::showing(PadView);
    app.press("Tab");
    assert_eq!(focused(&mut app).as_deref(), Some("Note 1"));
    open(&mut app);
    app.press("Escape");
    app.expect_none(Role::Dialog, "Command Palette");
    assert_eq!(focused(&mut app).as_deref(), Some("Note 1"));
    assert!(ran().is_empty());
}

#[test]
fn a_click_on_an_entry_runs_it_and_one_outside_the_dialog_only_closes_it() {
    let mut app = TestApp::showing(PadView);
    open(&mut app);
    app.click(Role::SearchField, "Search commands");
    app.expect(Role::Dialog, "Command Palette");
    // The pad's buttons sit above the dialog, under the scrim.
    app.click(Role::Button, "Clear");
    app.expect_none(Role::Dialog, "Command Palette");
    assert!(ran().is_empty());
    open(&mut app);
    app.click(Role::ListItem, "Note 1");
    app.expect_none(Role::Dialog, "Command Palette");
    assert_eq!(ran(), [(Pad::Note(1), Origin::Person)]);
}

#[test]
fn the_palette_keeps_the_keys_the_window_would_have_run() {
    let mut app = TestApp::showing(PadView);
    open(&mut app);
    app.press("Ctrl+L");
    app.press("Tab");
    assert!(ran().is_empty());
    assert_eq!(focused(&mut app).as_deref(), Some("Search commands"));
    app.press("Ctrl+Shift+P");
    app.expect_none(Role::Dialog, "Command Palette");
}

#[test]
fn the_command_run_last_comes_first() {
    let mut app = TestApp::showing(PadView);
    open(&mut app);
    type_in(&mut app, "note 1");
    app.press("Enter");
    assert_eq!(ran().len(), 1);
    open(&mut app);
    assert_eq!(focused(&mut app).as_deref(), Some("Search commands"));
    app.press("Enter");
    assert_eq!(ran(), [(Pad::Note(1), Origin::Person)]);
}

#[test]
fn the_shortcuts_window_lists_a_key_a_sequence_and_a_controller_button() {
    let mut app = TestApp::showing(PadView);
    app.press("Ctrl+?");
    app.expect(Role::Dialog, "Keyboard Shortcuts");
    app.expect(Role::SearchField, "Search shortcuts");
    app.expect(Role::Heading, "App");
    app.expect(Role::ListItem, "New Window");
    // The list shows eight lines; the search brings the pad's into them.
    type_in(&mut app, "clear");
    app.expect(Role::Heading, "Pad");
    let clear = app.find(Role::ListItem, "Clear");
    assert_eq!(clear.description(), "Controller: South");
    let id = app.find(Role::ListItem, "Clear").id();
    assert_eq!(app.tree().node(id).expect("the entry is read").hint, "Ctrl+L");
    for _ in 0.."clear".len() {
        app.press("Backspace");
    }
    type_in(&mut app, "fold");
    let fold = app.find(Role::ListItem, "Fold");
    assert!(fold.description().is_empty());
    let id = app.find(Role::ListItem, "Fold").id();
    assert_eq!(app.tree().node(id).expect("the entry is read").hint, "Ctrl+K Ctrl+F");
    app.expect_none(Role::ListItem, "Note 1");
    for _ in 0..4 {
        app.press("Backspace");
    }
    type_in(&mut app, "erase");
    app.expect(Role::ListItem, "Clear");
    app.expect_none(Role::ListItem, "Fold");
    app.press("Escape");
    app.expect_none(Role::Dialog, "Keyboard Shortcuts");
}

#[test]
fn enter_in_the_shortcuts_window_runs_nothing() {
    let mut app = TestApp::showing(PadView);
    app.press("Ctrl+?");
    app.press("Enter");
    app.expect(Role::Dialog, "Keyboard Shortcuts");
    assert!(ran().is_empty());
}

/// A window with nothing in it that takes the focus.
struct Reads;

impl Component for Reads {
    type Command = Pad;

    fn view(&self) -> Element<Pad> {
        crate::text(Text::verbatim("Only words")).into_element()
    }

    fn run(&mut self, _command: Pad, _cx: &mut Cx<Reads>) {}
}

/// The shortcuts window opens as the palette closes, and is not placed
/// against the surface that was the palette's.
#[test]
fn the_palette_opens_the_shortcuts_window_over_a_window_with_no_focus() {
    let mut app = TestApp::showing(Reads);
    open(&mut app);
    type_in(&mut app, "keyboard shortcuts");
    app.press("Enter");
    app.expect(Role::Dialog, "Keyboard Shortcuts");
    app.press("Escape");
    app.expect_none(Role::Dialog, "Keyboard Shortcuts");
}

/// A window whose one button opens the palette.
struct Asks;

#[derive(Clone, Debug, PartialEq)]
struct Find;

impl Commands for Find {
    fn id(&self) -> &'static str {
        "asks.find"
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim("Find a command"))
    }
}

impl Component for Asks {
    type Command = Find;

    fn view(&self) -> Element<Find> {
        button(Find).into_element()
    }

    fn run(&mut self, Find: Find, cx: &mut Cx<Asks>) {
        cx.show_palette();
    }
}

#[test]
fn an_app_opens_the_palette_for_a_line_of_a_menu() {
    let mut app = TestApp::showing(Asks);
    app.click(Role::Button, "Find a command");
    app.expect(Role::Dialog, "Command Palette");
    assert_eq!(focused(&mut app).as_deref(), Some("Search commands"));
    app.press("Escape");
    assert_eq!(focused(&mut app).as_deref(), Some("Find a command"));
}

#[derive(Clone, Debug, PartialEq)]
enum Shelf {
    Drop,
    Take,
}

impl Commands for Shelf {
    fn id(&self) -> &'static str {
        match self {
            Shelf::Drop => "shelf.drop",
            Shelf::Take => "shelf.take",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(match self {
            Shelf::Drop => "Drop",
            Shelf::Take => "Take",
        }))
    }
}

/// A Take button while the shelf holds something, and a Drop button.
struct ShelfView {
    held: bool,
    taken: u32,
}

impl Component for ShelfView {
    type Command = Shelf;

    fn view(&self) -> Element<Shelf> {
        let taken = crate::text(format!("Taken: {}", self.taken)).heading();
        if self.held {
            col![taken, button(Shelf::Drop), button(Shelf::Take)].into_element()
        } else {
            col![taken, button(Shelf::Drop)].into_element()
        }
    }

    fn run(&mut self, command: Shelf, _cx: &mut Cx<ShelfView>) {
        match command {
            Shelf::Drop => self.held = false,
            Shelf::Take => self.taken += 1,
        }
    }
}

#[test]
fn an_entry_whose_command_left_the_view_while_the_palette_was_open_runs_nothing() {
    let mut app = TestApp::showing(ShelfView { held: true, taken: 0 });
    open(&mut app);
    type_in(&mut app, "take");
    app.expect(Role::ListItem, "Take");
    // The app drops the shelf's thing while the palette is open.
    app.send_as(Shelf::Drop, Origin::App);
    app.press("Enter");
    app.expect(Role::Heading, "Taken: 0");
}

#[derive(Clone, Debug, PartialEq)]
enum Set {
    Size(u8),
}

impl Commands for Set {
    fn id(&self) -> &'static str {
        "set.size"
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim("Size"))
    }
}

impl SetsValue<u8> for Set {
    fn with_value(self, size: u8) -> Set {
        Set::Size(size)
    }
}

/// A slider of three steps.
#[derive(Default)]
struct Sized(u8);

impl Component for Sized {
    type Command = Set;

    fn view(&self) -> Element<Set> {
        slider(self.0, Set::Size).range(0..=2).step(1).into_element()
    }

    fn run(&mut self, command: Set, _: &mut Cx<Sized>) {
        let Set::Size(size) = command;
        self.0 = size;
        SIZES.with_borrow_mut(|sizes| sizes.push(size));
    }
}

thread_local! {
    static SIZES: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

#[test]
fn a_value_of_a_control_is_an_entry_of_its_own_and_is_set_by_it() {
    let mut app = TestApp::showing(Sized::default());
    open(&mut app);
    app.expect(Role::ListItem, "Size: 0");
    app.expect(Role::ListItem, "Size: 1");
    type_in(&mut app, "size: 2");
    app.expect_none(Role::ListItem, "Size: 1");
    app.expect(Role::ListItem, "Size: 2");
    app.press("Enter");
    assert_eq!(SIZES.with_borrow_mut(std::mem::take), [2]);
}

/// A slider of a tenth a step, and a button whose label holds its name.
#[derive(Default)]
struct Speeds;

#[derive(Clone, Debug, PartialEq)]
enum Speed {
    Rate(f64),
    Reset,
}

impl Commands for Speed {
    fn id(&self) -> &'static str {
        match self {
            Speed::Rate(_) => "speed.rate",
            Speed::Reset => "speed.reset",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(match self {
            Speed::Rate(_) => "Speed",
            Speed::Reset => "Reset Speed",
        }))
    }
}

impl SetsValue<f64> for Speed {
    fn with_value(self, rate: f64) -> Speed {
        Speed::Rate(rate)
    }
}

thread_local! {
    static RATES: RefCell<Vec<Speed>> = const { RefCell::new(Vec::new()) };
}

impl Component for Speeds {
    type Command = Speed;

    fn view(&self) -> Element<Speed> {
        col![slider(1.0, Speed::Rate).range(0.0..=2.0).step(0.1), button(Speed::Reset)]
    }

    fn run(&mut self, command: Speed, _: &mut Cx<Speeds>) {
        RATES.with_borrow_mut(|rates| rates.push(command));
    }

    fn command_state(&self, command: &Speed) -> CommandState {
        if *command == Speed::Rate(0.0) {
            CommandState::unavailable(Text::verbatim("It has to go on"))
        } else {
            CommandState::available()
        }
    }
}

#[test]
fn many_values_wait_for_a_search_and_the_one_that_is_held_shows() {
    let mut app = TestApp::showing(Speeds);
    open(&mut app);
    app.expect(Role::ListItem, "Speed: 1");
    app.expect(Role::ListItem, "Reset Speed");
    app.expect_none(Role::ListItem, "Speed: 0.9");
    type_in(&mut app, "0.3");
    app.press("Enter");
    assert_eq!(RATES.with_borrow_mut(std::mem::take), [Speed::Rate(0.3)], "and not three tenths");
}

#[test]
fn what_begins_with_the_search_comes_first_and_a_command_before_the_values() {
    let mut app = TestApp::showing(Speeds);
    open(&mut app);
    type_in(&mut app, "reset");
    app.press("Enter");
    assert_eq!(RATES.with_borrow_mut(std::mem::take), [Speed::Reset]);
    assert_eq!(super::how_far("speed: 1 speed", "speed"), 0);
    assert_eq!(super::how_far("reset speed", "sp"), 1);
    assert_eq!(super::how_far("inspect", "sp"), 2);
}

#[test]
fn a_value_that_cannot_be_set_now_is_listed_with_its_reason_and_sets_nothing() {
    let mut app = TestApp::showing(Speeds);
    open(&mut app);
    type_in(&mut app, "speed: 0");
    let entry = app.find(Role::ListItem, "Speed: 0");
    assert_eq!(entry.reason(), "It has to go on");
    app.press("Enter");
    assert_eq!(RATES.with_borrow_mut(std::mem::take), []);
}
