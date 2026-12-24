// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Rows, columns and what is between them, by the form of a recipe.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;
use dukui::{button_row, col, row, stack, text, wrap};

use crate::shown;

#[derive(Default)]
struct Recipe;

#[derive(Commands)]
enum CardCommand {
    /// Saves the recipe.
    Save,
    /// Leaves without saving.
    Discard,
}

impl Component for Recipe {
    type Command = CardCommand;

    fn view(&self) -> Element<CardCommand> {
        // ANCHOR: col
        col![
            // ANCHOR: row
            // ANCHOR: spacer
            row![text(t!("card-title")), spacer(), text(t!("card-time")).caption()],
            // ANCHOR_END: spacer
            // ANCHOR_END: row
            // ANCHOR: wrap
            wrap![
                text(t!("card-lemon")),
                text(t!("card-flour")),
                text(t!("card-eggs")),
                text(t!("card-sugar")),
                text(t!("card-butter")),
            ]
            // ANCHOR: Gap
            .spacing(12.0),
            // ANCHOR_END: Gap
            // ANCHOR_END: wrap
            // ANCHOR: button_row
            button_row![button(CardCommand::Discard), button(CardCommand::Save).primary()],
            // ANCHOR_END: button_row
        ]
        // ANCHOR: Space
        .spacing(Space::Related)
        .padding(Space::Margin)
        // ANCHOR_END: Space
        // ANCHOR_END: col
    }

    fn run(&mut self, command: CardCommand, _cx: &mut Cx<Self>) {
        match command {
            CardCommand::Save | CardCommand::Discard => {}
        }
    }
}

#[dukui::preview]
fn col_picture() -> App {
    shown(Recipe::default, 260.0, 150.0)
}

#[dukui::preview]
fn row_picture() -> App {
    col_picture()
}

#[dukui::preview]
fn spacer_picture() -> App {
    col_picture()
}

#[dukui::preview]
fn wrap_picture() -> App {
    col_picture()
}

#[dukui::preview]
fn button_row_picture() -> App {
    col_picture()
}

#[derive(Default)]
struct Cover;

#[derive(Commands)]
enum CoverCommand {}

impl Component for Cover {
    type Command = CoverCommand;

    fn view(&self) -> Element<CoverCommand> {
        col![
            // ANCHOR: stack
            stack![
                // ANCHOR: Anchor
                card(text(t!("cover-album")).display()).into_element().overlay(
                    text(t!("cover-count")).caption().padding(Space::Label),
                    Anchor::BottomEnd,
                ),
                // ANCHOR_END: Anchor
                // ANCHOR: Align
                text(t!("cover-new")).caption().padding(Space::Label).align_self(Align::Start),
                // ANCHOR_END: Align
            ],
            // ANCHOR_END: stack
            // ANCHOR: Length
            card(text(t!("cover-artist"))).width(Length::Fill),
            // ANCHOR_END: Length
        ]
        .spacing(Space::Related)
        .padding(Space::Margin)
    }

    fn run(&mut self, command: CoverCommand, _cx: &mut Cx<Self>) {
        match command {}
    }
}

#[dukui::preview]
fn stack_picture() -> App {
    shown(Cover::default, 260.0, 160.0)
}

#[dukui::preview]
fn anchor_picture() -> App {
    stack_picture()
}

#[dukui::preview]
fn length_picture() -> App {
    stack_picture()
}

#[test]
fn the_recipe_can_be_saved() {
    let mut app = TestApp::showing(Recipe);
    app.click(Role::Button, "Save");
}
