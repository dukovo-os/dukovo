// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Text controls, by the screens of a mail program and a trip planner.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;
use dukui::{Edit, TextDocument};

use crate::reference::roles;
use crate::shown;

#[derive(Default)]
struct SignIn {
    address: String,
    password: Secret,
    search: String,
    note: String,
}

#[derive(Commands)]
enum SignInCommand {
    /// Sets the mail address.
    Address(String),
    /// Sets the password.
    #[command(internal)]
    Password(Secret),
    /// Searches the mail.
    Search(String),
    /// Sets the signature.
    Signature(String),
    /// Signs in to the account.
    SignIn,
}

impl Component for SignIn {
    type Command = SignInCommand;

    fn view(&self) -> Element<SignInCommand> {
        form![
            // ANCHOR: text_field
            text_field(&self.address, SignInCommand::Address)
                .placeholder(t!("signin-hint"))
                .content(Content::Email)
                .on_submit(SignInCommand::SignIn),
            // ANCHOR_END: text_field
            // ANCHOR: password_field
            password_field(&self.password, SignInCommand::Password)
                .accessible_name(t!("signin-password")),
            // ANCHOR_END: password_field
            // ANCHOR: search_field
            search_field(&self.search, SignInCommand::Search),
            // ANCHOR_END: search_field
            // ANCHOR: text_area
            text_area(&self.note, SignInCommand::Signature).max_length(200),
            // ANCHOR_END: text_area
        ]
        .padding(Space::Margin)
    }

    fn run(&mut self, command: SignInCommand, _cx: &mut Cx<Self>) {
        match command {
            SignInCommand::Address(address) => self.address = address,
            SignInCommand::Password(password) => self.password = password,
            SignInCommand::Search(search) => self.search = search,
            SignInCommand::Signature(note) => self.note = note,
            SignInCommand::SignIn => {}
        }
    }
}

fn filled_sign_in() -> SignIn {
    SignIn {
        address: "ada@example.org".to_owned(),
        password: Secret::new("analytical"),
        note: "Sent from the train".to_owned(),
        ..SignIn::default()
    }
}

#[dukui::preview]
fn text_field_picture() -> App {
    shown(filled_sign_in, 400.0, 230.0)
}

#[dukui::preview]
fn password_field_picture() -> App {
    text_field_picture()
}

#[dukui::preview]
fn search_field_picture() -> App {
    text_field_picture()
}

#[dukui::preview]
fn text_area_picture() -> App {
    text_field_picture()
}

struct Booking {
    city: String,
    nights: u32,
    budget: f64,
    guests: Vec<String>,
    notes: TextDocument,
}

impl Default for Booking {
    fn default() -> Booking {
        Booking {
            city: "Lisbon".to_owned(),
            nights: 3,
            budget: 450.0,
            guests: vec!["Ada".to_owned(), "Grace".to_owned()],
            notes: TextDocument::from("Arrive by the evening train."),
        }
    }
}

#[derive(Commands)]
enum BookingCommand {
    /// Sets the city.
    City(String),
    /// Sets how many nights to stay.
    Nights(u32),
    /// Sets the most to spend.
    Budget(f64),
    /// Sets who comes along.
    Guests(Vec<String>),
    /// Edits the notes.
    #[command(internal)]
    Notes(Edit),
}

impl Booking {
    // ANCHOR: Suggestion
    fn cities(&self, typed: &str) -> Vec<Suggestion<BookingCommand>> {
        ["Lisbon", "Ljubljana", "London"]
            .into_iter()
            .filter(|city| dukui::text::contains(city, typed))
            .map(|city| Suggestion::new(city).icon("pin"))
            .collect()
    }
    // ANCHOR_END: Suggestion

    // ANCHOR: TokenLook
    fn guest(&self, name: &String) -> TokenLook {
        TokenLook::new(name.clone())
    }
    // ANCHOR_END: TokenLook
}

impl Component for Booking {
    type Command = BookingCommand;

    fn view(&self) -> Element<BookingCommand> {
        form![
            // ANCHOR: combo_field
            combo_field(&self.city, BookingCommand::City, Self::cities),
            // ANCHOR_END: combo_field
            // ANCHOR: stepper
            stepper(self.nights, BookingCommand::Nights)
                .format(NumberFormat::integer().range(1..=30)),
            // ANCHOR_END: stepper
            // ANCHOR: number_field
            number_field(self.budget, BookingCommand::Budget)
                .format(NumberFormat::decimal(2).range(0.0..=10_000.0)),
            // ANCHOR_END: number_field
            // ANCHOR: token_field
            token_field(&self.guests, BookingCommand::Guests, Self::guest)
                .placeholder(t!("booking-guest")),
            // ANCHOR_END: token_field
            // ANCHOR: text_editor
            text_editor(&self.notes, BookingCommand::Notes)
                .accessible_name(t!("booking-notes-name"))
                .height(Length::Fixed(64.0)),
            // ANCHOR_END: text_editor
        ]
        .padding(Space::Margin)
    }

    fn run(&mut self, command: BookingCommand, cx: &mut Cx<Self>) {
        match command {
            BookingCommand::City(city) => self.city = city,
            BookingCommand::Nights(nights) => self.nights = nights,
            BookingCommand::Budget(budget) => self.budget = budget,
            BookingCommand::Guests(guests) => self.guests = guests,
            BookingCommand::Notes(edit) => match self.notes.apply(edit) {
                Ok(undo) => cx.undo(BookingCommand::Notes(undo)),
                Err(error) => eprintln!("the notes were not changed: {error}"),
            },
        }
    }
}

#[dukui::preview]
fn combo_field_picture() -> App {
    shown(Booking::default, 300.0, 350.0)
}

#[dukui::preview]
fn suggestion_picture() -> App {
    combo_field_picture()
}

#[dukui::preview]
fn stepper_picture() -> App {
    combo_field_picture()
}

#[dukui::preview]
fn number_field_picture() -> App {
    combo_field_picture()
}

#[dukui::preview]
fn token_field_picture() -> App {
    combo_field_picture()
}

#[dukui::preview]
fn token_look_picture() -> App {
    combo_field_picture()
}

#[dukui::preview]
fn text_editor_picture() -> App {
    combo_field_picture()
}

#[test]
fn an_address_can_be_typed() {
    let mut app = TestApp::showing(SignIn::default());
    app.click(Role::TextField, "Address");
    app.type_text("ada@example.org");
    assert_eq!(app.find(Role::TextField, "Address").value(), "ada@example.org");
}

#[test]
fn a_guest_is_added_by_name_and_enter() {
    let mut app = TestApp::showing(Booking::default());
    app.click(Role::TextField, "Guests");
    app.type_text("Alan");
    app.press("Enter");
    app.expect(Role::ListItem, "Alan");
}

#[test]
fn the_fields_of_a_sign_in_are_read_as_what_they_take() {
    let mut app = TestApp::new(text_field_picture());
    let elements = [
        ("text_field", Role::TextField, "Address"),
        ("password_field", Role::PasswordField, "Password"),
        ("search_field", Role::SearchField, "Search"),
        ("text_area", Role::TextField, "Signature"),
    ];
    roles::hold(&mut app, &elements);
}

#[test]
fn the_fields_of_a_booking_are_read_as_what_they_take() {
    let mut app = TestApp::new(combo_field_picture());
    let elements = [
        ("combo_field", Role::ComboBox, "City"),
        ("stepper", Role::SpinButton, "Nights"),
        ("number_field", Role::SpinButton, "Budget"),
        ("token_field", Role::TextField, "Guests"),
        ("text_editor", Role::TextField, "Notes"),
    ];
    roles::hold(&mut app, &elements);
}
