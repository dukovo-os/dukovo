// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The booking form of the guide to forms.

use std::mem::replace;

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;

use crate::shown;

// ANCHOR: state
#[derive(CommandArg, Clone, Copy, Debug, Default, PartialEq)]
enum Seating {
    #[default]
    Anywhere,
    Indoors,
    Terrace,
}

struct Booking {
    name: String,
    guests: u32,
    seating: Seating,
    remind: bool,
    code: Secret,
}

#[derive(Commands)]
#[commands(prefix = "booking-form")]
enum BookingCommand {
    /// Sets the name.
    SetName(String),
    /// Sets how many people come.
    SetGuests(#[command(range = 1..=8)] u32),
    /// Sets the seating.
    SetSeating(Seating),
    /// Asks for a reminder.
    SetRemind(bool),
    /// Takes the code of the invitation as it is typed.
    #[command(internal)]
    SetCode(Secret),
    /// Books the table.
    Book,
}
// ANCHOR_END: state

impl Component for Booking {
    type Command = BookingCommand;

    // ANCHOR: form
    fn view(&self) -> Element<BookingCommand> {
        form![
            section!(
                t!("booking-form-who"),
                text_field(&self.name, BookingCommand::SetName)
                    .error(self.name_error())
                    .max_length(40),
                stepper(self.guests, BookingCommand::SetGuests),
            ),
            section!(
                t!("booking-form-wishes"),
                choice(self.seating, BookingCommand::SetSeating),
                toggle(self.remind, BookingCommand::SetRemind),
                password_field(&self.code, BookingCommand::SetCode)
                    .accessible_name(t!("booking-form-code")),
            ),
            button(BookingCommand::Book).primary(),
        ]
        .padding(Space::Margin)
    }
    // ANCHOR_END: form

    // ANCHOR: undo
    fn run(&mut self, command: BookingCommand, cx: &mut Cx<Self>) {
        match command {
            BookingCommand::SetName(name) => {
                cx.undo(BookingCommand::SetName(replace(&mut self.name, name)));
            }
            BookingCommand::SetGuests(guests) => {
                cx.undo(BookingCommand::SetGuests(replace(&mut self.guests, guests)));
            }
            BookingCommand::SetSeating(seating) => {
                cx.undo(BookingCommand::SetSeating(replace(&mut self.seating, seating)));
            }
            BookingCommand::SetRemind(remind) => {
                cx.undo(BookingCommand::SetRemind(replace(&mut self.remind, remind)));
            }
            BookingCommand::SetCode(code) => self.code = code,
            BookingCommand::Book => cx.announce(t!("booking-form-booked")),
        }
    }
    // ANCHOR_END: undo

    // ANCHOR: check
    fn command_state(&self, command: &BookingCommand) -> CommandState {
        match command {
            BookingCommand::Book if self.name.is_empty() => {
                CommandState::unavailable(t!("booking-form-no-name"))
            }
            BookingCommand::Book => match self.name_error() {
                Some(reason) => CommandState::unavailable(reason),
                None => CommandState::available(),
            },
            _ => CommandState::available(),
        }
    }
    // ANCHOR_END: check
}

impl Booking {
    // ANCHOR: error
    fn name_error(&self) -> Option<Text> {
        let digits = self.name.chars().any(|c| c.is_ascii_digit());
        digits.then(|| t!("booking-form-no-digits"))
    }
    // ANCHOR_END: error
}

fn booking() -> Booking {
    Booking {
        name: String::new(),
        guests: 2,
        seating: Seating::Anywhere,
        remind: true,
        code: Secret::new(""),
    }
}

#[dukui::preview]
fn form_picture() -> App {
    shown(booking, 420.0, 340.0)
}

#[dukui::preview]
fn error_picture() -> App {
    shown(|| Booking { name: "Ada 2".into(), ..booking() }, 420.0, 370.0)
}

// ANCHOR: test
#[test]
fn a_table_is_booked_only_under_a_good_name() {
    let mut app = TestApp::showing(booking());
    assert!(!app.find(Role::Button, "Book table").is_enabled());
    app.click(Role::TextField, "Name");
    app.type_text("Ada 2");
    assert!(!app.find(Role::Button, "Book table").is_enabled());
    app.press("Backspace");
    app.press("Backspace");
    assert!(app.find(Role::Button, "Book table").is_enabled());
}
// ANCHOR_END: test
