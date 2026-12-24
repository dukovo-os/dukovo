// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Borders, shadows, outlines and sizes, by the card of a recipe.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::style::{Border, ControlSize, Corner, Elevation};
use dukui::testing::TestApp;
use dukui::{button, card, col, row, text};

use crate::shown;

#[derive(Default)]
struct Recipe;

#[derive(Commands)]
enum DishCommand {
    /// Starts cooking.
    Cook,
}

impl Component for Recipe {
    type Command = DishCommand;

    fn view(&self) -> Element<DishCommand> {
        col![
            text(t!("dish-title"))
                .into_element()
                .padding(Space::Margin)
                // ANCHOR: Border
                .border(Border::Strong)
                // ANCHOR_END: Border
                // ANCHOR: Elevation
                .shadow(Elevation::Floating),
            // ANCHOR_END: Elevation
            row![
                text(t!("dish-tag"))
                    .into_element()
                    .padding(Space::Related)
                    .border(Border::Normal)
                    // ANCHOR: Outline
                    // ANCHOR: Corner
                    .clip(Outline::Rounded(Corner::Button)),
                // ANCHOR_END: Corner
                // ANCHOR_END: Outline
                // ANCHOR: ControlSize
                button(DishCommand::Cook).into_element().control_size(ControlSize::Large),
                // ANCHOR_END: ControlSize
            ]
            .spacing(Space::Related)
            .align(Align::Center),
            // ANCHOR: Scheme
            // A part that stays dark in every scheme, as around a video.
            card(text(t!("dish-timer")).display()).into_element().scheme(Scheme::Dark),
            // ANCHOR_END: Scheme
        ]
        .spacing(Space::Unrelated)
        .padding(Space::Margin)
    }

    fn run(&mut self, command: DishCommand, _cx: &mut Cx<Self>) {
        match command {
            DishCommand::Cook => {}
        }
    }
}

#[dukui::preview]
fn border_picture() -> App {
    shown(Recipe::default, 260.0, 180.0)
}

#[dukui::preview]
fn elevation_picture() -> App {
    border_picture()
}

#[dukui::preview]
fn outline_picture() -> App {
    border_picture()
}

#[dukui::preview]
fn corner_picture() -> App {
    border_picture()
}

#[dukui::preview]
fn control_size_picture() -> App {
    border_picture()
}

#[dukui::preview]
fn scheme_picture() -> App {
    border_picture()
}

#[test]
fn the_recipe_can_be_cooked() {
    let mut app = TestApp::showing(Recipe);
    app.click(Role::Button, "Cook");
}
