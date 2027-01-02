// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Fields of a known form in a window: what shows as the person types,
//! pastes, deletes and moves, what the command gets, what the reader reads
//! and a field that cannot run.

use std::cell::RefCell;

use crate::access::Role;
use crate::clipboard::ClipboardData;
use crate::controls::golden::sheets;
use crate::layout::Size;
use crate::rng::Rng;
use crate::testing::TestApp;
use crate::{
    Attributes, CommandState, Commands, Component, Cx, Element, InputPattern, IntoElement,
    SetsValue, Text, col, text_field,
};

thread_local! {
    static RAN: RefCell<Vec<Command>> = const { RefCell::new(Vec::new()) };
}

fn ran() -> Vec<Command> {
    RAN.with_borrow_mut(std::mem::take)
}

#[derive(Clone, Debug, PartialEq)]
enum Command {
    Card(String),
    Code(String),
    Port(String),
    Locked(String),
}

impl Commands for Command {
    fn id(&self) -> &'static str {
        match self {
            Command::Card(_) => "pay.card",
            Command::Code(_) => "pay.code",
            Command::Port(_) => "pay.port",
            Command::Locked(_) => "pay.locked",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(Text::verbatim(match self {
            Command::Card(_) => "Card",
            Command::Code(_) => "Code",
            Command::Port(_) => "Port",
            Command::Locked(_) => "Locked",
        }))
    }
}

impl SetsValue<String> for Command {
    fn with_value(self, value: String) -> Command {
        match self {
            Command::Card(_) => Command::Card(value),
            Command::Code(_) => Command::Code(value),
            Command::Port(_) => Command::Port(value),
            Command::Locked(_) => Command::Locked(value),
        }
    }
}

#[derive(Default)]
struct Pay {
    card: String,
    code: String,
    port: String,
}

impl Component for Pay {
    type Command = Command;

    fn view(&self) -> Element<Command> {
        let port = InputPattern::Port;
        let error = (!self.port.is_empty()).then(|| port.check(&self.port).err()).flatten();
        col![
            text_field(&self.card, Command::Card).pattern(InputPattern::CardNumber),
            text_field(&self.code, Command::Code).pattern(InputPattern::code(&[4, 4])),
            text_field(&self.port, Command::Port).pattern(port).error(error),
            text_field("4111", Command::Locked).pattern(InputPattern::CardNumber),
        ]
        .into_element()
    }

    fn command_state(&self, command: &Command) -> CommandState {
        match command {
            Command::Locked(_) => CommandState::unavailable(Text::verbatim("Paid already.")),
            _ => CommandState::available(),
        }
    }

    fn run(&mut self, command: Command, _cx: &mut Cx<Pay>) {
        RAN.with_borrow_mut(|ran| ran.push(command.clone()));
        match command {
            Command::Card(card) => self.card = card,
            Command::Code(code) => self.code = code,
            Command::Port(port) => self.port = port,
            Command::Locked(_) => {}
        }
    }
}

fn pay() -> TestApp {
    ran();
    let mut app = TestApp::showing(Pay::default());
    app.settle();
    app
}

fn shown(app: &mut TestApp, name: &str) -> String {
    app.find(Role::TextField, name).value()
}

fn last_card() -> String {
    match ran().pop() {
        Some(Command::Card(card)) => card,
        other => panic!("no card was sent: {other:?}"),
    }
}

#[test]
fn separators_show_as_the_person_types_and_the_command_gets_none() {
    let mut app = pay();
    app.click(Role::TextField, "Card");
    app.type_text("41111x111");
    assert_eq!(shown(&mut app, "Card"), "4111 1111");
    assert_eq!(last_card(), "41111111");
}

#[test]
fn backspace_and_the_arrows_step_over_a_separator() {
    let mut app = pay();
    app.click(Role::TextField, "Card");
    app.type_text("123456");
    app.press("Left Left");
    app.press("Backspace");
    assert_eq!(shown(&mut app, "Card"), "1235 6", "the 4 before the space went");
    assert_eq!(last_card(), "12356");
    app.press("End Left Left");
    app.type_text("9");
    assert_eq!(shown(&mut app, "Card"), "1239 56");
    app.press("Home Right Right Right Right");
    app.press("Delete");
    assert_eq!(last_card(), "12396");
}

#[test]
fn a_paste_is_shaped_and_what_cannot_fit_is_left_out() {
    let mut app = pay();
    app.set_clipboard(&ClipboardData::text("4111-1111 1111-1111 99999"));
    app.click(Role::TextField, "Card");
    app.paste();
    assert_eq!(shown(&mut app, "Card"), "4111 1111 1111 1111 999");
    assert_eq!(last_card(), "4111111111111111999");
}

#[test]
fn a_code_shows_in_capitals_in_its_groups() {
    let mut app = pay();
    app.click(Role::TextField, "Code");
    app.type_text("k7qm4x");
    assert_eq!(shown(&mut app, "Code"), "K7QM   4X");
    assert_eq!(ran().pop(), Some(Command::Code("K7QM4X".to_owned())));
}

#[test]
fn a_port_too_high_is_shown_with_why() {
    let mut app = pay();
    app.click(Role::TextField, "Port");
    app.type_text("70000");
    assert_eq!(app.find(Role::TextField, "Port").description(), "Ports go up to 65535");
}

#[test]
fn a_field_of_a_form_that_cannot_run_takes_nothing_and_says_why() {
    let mut app = pay();
    let found = app.find(Role::TextField, "Locked");
    assert!(!found.is_enabled());
    assert_eq!(found.reason(), "Paid already.");
    app.click(Role::TextField, "Locked");
    app.type_text("5");
    assert!(!ran().iter().any(|command| matches!(command, Command::Locked(_))));
    assert_eq!(shown(&mut app, "Locked"), "4111");
}

#[test]
fn whatever_the_person_does_the_command_got_what_shows() {
    let keys = [
        "1",
        "2",
        "3",
        "x",
        "Backspace",
        "Delete",
        "Left",
        "Right",
        "Home",
        "End",
        "Ctrl+a",
        "Ctrl+Backspace",
        "Shift+Left",
    ];
    let mut app = pay();
    app.click(Role::TextField, "Card");
    let mut rng = Rng::seeded(3);
    let mut sent = String::new();
    for step in 0..500 {
        let key = keys[(rng.next_u64() % keys.len() as u64) as usize];
        app.press(key);
        if let Some(Command::Card(card)) = ran().pop() {
            sent = card;
        }
        let text = shown(&mut app, "Card");
        assert_eq!(text.replace(' ', ""), sent, "after step {step}, {key}");
    }
}

#[test]
fn fields_of_a_known_form_in_their_variants() {
    let view: Element<Command> = col![
        text_field("192.168.1.24/24", Command::Card).pattern(InputPattern::IpAddressPrefix),
        text_field("K7QM4X", Command::Code).pattern(InputPattern::code(&[4, 4])),
        text_field("70000", Command::Port)
            .pattern(InputPattern::Port)
            .error(InputPattern::Port.check("70000").err()),
        text_field("4111111111111111", Command::Card).pattern(InputPattern::CardNumber),
    ]
    .padding(8.0)
    .spacing(8.0)
    .into_element();
    sheets("pattern_fields", Size::new(260.0, 170.0), &view);
}
