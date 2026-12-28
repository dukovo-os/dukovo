// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Cards, empty pages, swatches and popovers, by a trip planner.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::style::{Corner, NamedColor};
use dukui::testing::TestApp;

use crate::reference::roles;
use crate::shown;

#[derive(Default)]
struct Trips {
    filters: bool,
}

#[derive(Commands)]
enum JourneyCommand {
    /// Opens the trip.
    Open,
    /// Plans a trip.
    Plan,
    /// Shows or hides the filters.
    Filters(bool),
}

impl Trips {
    fn filter_list(&self) -> Element<JourneyCommand> {
        col![text(t!("trips-filter-note"))].padding(Space::Margin)
    }
}

impl Component for Trips {
    type Command = JourneyCommand;

    fn view(&self) -> Element<JourneyCommand> {
        col![
            // ANCHOR: card
            card(col![text(t!("trips-porto")).group_header(), text(t!("trips-dates")).caption(),])
                .on_activate(JourneyCommand::Open),
            // ANCHOR_END: card
            row![
                // ANCHOR: swatch
                swatch(NamedColor::Blue, t!("trips-work")),
                swatch(NamedColor::Green, t!("trips-holiday"))
                    .shape(Outline::Rounded(Corner::Button)),
                // ANCHOR_END: swatch
                // ANCHOR: keys_label
                keys_label("Ctrl+N"),
                // ANCHOR_END: keys_label
                // ANCHOR: popover_button
                popover_button(self.filters, JourneyCommand::Filters, || self.filter_list()),
                // ANCHOR_END: popover_button
            ],
        ]
        .padding(Space::Margin)
    }

    fn run(&mut self, command: JourneyCommand, _cx: &mut Cx<Self>) {
        match command {
            JourneyCommand::Open | JourneyCommand::Plan => {}
            JourneyCommand::Filters(shown) => self.filters = shown,
        }
    }
}

#[dukui::preview]
fn card_picture() -> App {
    shown(Trips::default, 260.0, 130.0)
}

#[dukui::preview]
fn swatch_picture() -> App {
    card_picture()
}

#[dukui::preview]
fn keys_label_picture() -> App {
    card_picture()
}

#[dukui::preview]
fn popover_button_picture() -> App {
    shown(|| Trips { filters: true }, 260.0, 200.0)
}

#[derive(Default)]
struct NoTrips;

impl Component for NoTrips {
    type Command = JourneyCommand;

    fn view(&self) -> Element<JourneyCommand> {
        // ANCHOR: status_page
        status_page("pin", t!("trips-none"))
            .description(t!("trips-none-note"))
            .command(JourneyCommand::Plan)
            // ANCHOR_END: status_page
            .into_element()
    }

    fn run(&mut self, _command: JourneyCommand, _cx: &mut Cx<Self>) {}
}

#[dukui::preview]
fn status_page_picture() -> App {
    shown(NoTrips::default, 320.0, 240.0)
}

#[test]
fn the_filters_open_from_their_button() {
    let mut app = TestApp::showing(Trips::default());
    app.click(Role::PopupButton, "Filters");
    app.expect(Role::Label, "Only trips that are not over");
}

#[test]
fn the_filters_are_read_as_a_button_that_opens() {
    let mut app = TestApp::new(popover_button_picture());
    let elements =
        [("popover_button", Role::PopupButton, "Filters"), ("swatch", Role::Image, "Work")];
    roles::hold(&mut app, &elements);
}
