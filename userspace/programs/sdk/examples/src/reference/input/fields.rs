// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a field tells the on-screen keyboard, by the address of a trip.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;
use dukui::{Capitalize, SubmitLabel, col, text_field};

use crate::shown;

#[derive(Default)]
struct Address {
    city: String,
    code: String,
}

#[derive(Commands)]
enum AddressCommand {
    /// Sets the city.
    City(String),
    /// Sets the postal code.
    PostalCode(String),
    /// Looks the address up.
    Find,
}

impl Component for Address {
    type Command = AddressCommand;

    fn view(&self) -> Element<AddressCommand> {
        col![
            // ANCHOR: Capitalize
            text_field(&self.city, AddressCommand::City).capitalize(Capitalize::Words),
            // ANCHOR_END: Capitalize
            // ANCHOR: Content
            // ANCHOR: SubmitLabel
            text_field(&self.code, AddressCommand::PostalCode)
                .content(Content::PostalCode)
                // ANCHOR_END: Content
                .submit_label(SubmitLabel::Search)
                .on_submit(AddressCommand::Find),
            // ANCHOR_END: SubmitLabel
        ]
        .spacing(Space::Related)
        .padding(Space::Margin)
    }

    fn run(&mut self, command: AddressCommand, _cx: &mut Cx<Self>) {
        match command {
            AddressCommand::City(city) => self.city = city,
            AddressCommand::PostalCode(code) => self.code = code,
            AddressCommand::Find => {}
        }
    }
}

fn a_trip() -> Address {
    Address { city: "Porto".to_owned(), code: "4050-253".to_owned() }
}

#[dukui::preview]
fn capitalize_picture() -> App {
    shown(a_trip, 240.0, 120.0)
}

#[dukui::preview]
fn content_picture() -> App {
    capitalize_picture()
}

#[dukui::preview]
fn submit_label_picture() -> App {
    capitalize_picture()
}

#[test]
fn a_city_can_be_typed() {
    let mut app = TestApp::showing(Address::default());
    app.click(Role::TextField, "City");
    app.type_text("Porto");
    assert_eq!(app.find(Role::TextField, "City").value(), "Porto");
}
