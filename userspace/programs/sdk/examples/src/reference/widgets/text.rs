// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Text, by a recipe and the steps a search found.

use dukui::Mark;
use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;

use crate::reference::roles;
use crate::shown;

struct Recipe {
    search: &'static str,
}

impl Default for Recipe {
    fn default() -> Recipe {
        Recipe { search: "flour" }
    }
}

#[derive(Commands)]
enum CookbookCommand {}

impl Component for Recipe {
    type Command = CookbookCommand;

    fn view(&self) -> Element<CookbookCommand> {
        let step = "Sift the flour, then fold it into the eggs.";
        let found = step.match_indices(self.search).map(|(at, word)| at..at + word.len());
        col![
            // ANCHOR: text
            text(t!("cookbook-title")).heading(),
            text(t!("cookbook-time")).caption(),
            text(t!("cookbook-story")).max_lines(2),
            // ANCHOR_END: text
            // ANCHOR: Mark
            text(Text::data(step)).marked(found, Mark::Highlight),
            // ANCHOR_END: Mark
        ]
        .padding(Space::Margin)
    }

    fn run(&mut self, command: CookbookCommand, _cx: &mut Cx<Self>) {
        match command {}
    }
}

#[dukui::preview]
fn text_picture() -> App {
    shown(Recipe::default, 320.0, 160.0)
}

#[test]
fn the_recipe_is_under_its_heading() {
    let mut app = TestApp::showing(Recipe::default());
    app.expect(Role::Heading, "Lemon sponge");
}

#[test]
fn the_recipe_is_read_as_words() {
    let mut app = TestApp::new(text_picture());
    roles::hold(&mut app, &[("text", Role::Label, "Sift the flour, then fold it into the eggs.")]);
}
