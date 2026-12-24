// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What `main` does, by a box of recipes.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;

use crate::shown;

#[derive(Default)]
struct RecipeBox {
    recipes: u32,
}

#[derive(Commands)]
enum RecipeCommand {
    /// Adds a recipe.
    Add,
}

impl Component for RecipeBox {
    type Command = RecipeCommand;

    fn view(&self) -> Element<RecipeCommand> {
        col![text(t!("recipe-count", count = self.recipes)), button(RecipeCommand::Add)]
            .spacing(Space::Related)
            .padding(Space::Margin)
    }

    fn run(&mut self, command: RecipeCommand, _cx: &mut Cx<Self>) {
        match command {
            RecipeCommand::Add => self.recipes += 1,
        }
    }
}

// ANCHOR: App
fn app() -> App {
    App::new("org.example.recipes")
        .window(|| Window::new(RecipeBox::default()).min_size(320.0, 240.0))
        .single_window()
}
// ANCHOR_END: App

#[expect(dead_code, reason = "a test launches no app")]
mod main_of_the_app {
    use super::app;

    // ANCHOR: Result
    fn main() -> dukui::Result {
        app().launch()
    }
    // ANCHOR_END: Result

    // ANCHOR: Error
    fn run() {
        if let Err(error) = app().launch() {
            eprintln!("{}", error.message());
            eprintln!("{}", error.cause());
        }
    }
    // ANCHOR_END: Error
}

#[dukui::preview]
fn app_picture() -> App {
    shown(RecipeBox::default, 320.0, 160.0)
}

#[test]
fn a_recipe_is_counted() {
    let mut app = TestApp::new(app());
    app.click(Role::Button, "Add recipe");
    app.expect(Role::Label, "1 recipe");
}
