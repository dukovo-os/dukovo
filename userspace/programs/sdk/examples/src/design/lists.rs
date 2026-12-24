// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Lists: rows that are read, and rows that are full of buttons.

use dukui::command_bar;
use dukui::prelude::*;

#[derive(Clone, PartialEq)]
struct Recipe {
    id: u32,
    name: &'static str,
    about: &'static str,
}

struct Cookbook {
    recipes: [Recipe; 4],
    selected: Selection<u32>,
    wrong: bool,
}

#[derive(Commands)]
enum LarderCommand {
    /// Takes a change of the selection.
    #[command(internal)]
    Select(SelectionChange<u32>),
    /// Opens a recipe.
    Open,
    /// Shares a recipe.
    Share,
    /// Moves a recipe to the trash.
    #[command(destructive)]
    Trash,
}

impl Cookbook {
    fn new(wrong: bool) -> Cookbook {
        let recipes = [
            Recipe { id: 1, name: "Lentil soup", about: "40 minutes, serves 4" },
            Recipe { id: 2, name: "Flatbread", about: "25 minutes, serves 6" },
            Recipe { id: 3, name: "Lemon tart", about: "1 hour, serves 8" },
            Recipe { id: 4, name: "Green curry", about: "35 minutes, serves 2" },
        ];
        let mut selected = Selection::default();
        if !wrong {
            selected.select(2);
        }
        Cookbook { recipes, selected, wrong }
    }

    fn recipes(&self) -> &[Recipe] {
        &self.recipes
    }

    fn row(&self, recipe: &Recipe) -> Element<LarderCommand> {
        let words = col![text(Text::data(recipe.name)), text(Text::data(recipe.about)).caption(),];
        let buttons = self.wrong.then(|| {
            row![
                button(LarderCommand::Open),
                button(LarderCommand::Share),
                button(LarderCommand::Trash),
            ]
            .spacing(Space::Tight)
        });
        row![words, spacer(), buttons].align(Align::Center).padding(Space::Related)
    }
}

impl Cookbook {
    fn page(&self) -> Element<LarderCommand> {
        let bar = (!self.wrong).then(|| {
            command_bar![
                item(LarderCommand::Open).keep_visible(),
                item(LarderCommand::Share),
                item(LarderCommand::Trash),
            ]
        });
        col![
            bar,
            list(Self::recipes, Self::row)
                .key_by(|recipe: &Recipe| recipe.id)
                .selection(&self.selected, LarderCommand::Select)
                .accessible_name(t!("larder-recipes"))
                .height(Length::Fill),
        ]
        .height(Length::Fill)
    }
}

impl Component for Cookbook {
    type Command = LarderCommand;

    fn view(&self) -> Element<LarderCommand> {
        self.page().window_title(t!("larder-window"))
    }

    fn run(&mut self, command: LarderCommand, _cx: &mut Cx<Self>) {
        if let LarderCommand::Select(change) = command {
            self.selected.apply(change);
        }
    }
}

fn picture(wrong: bool) -> App {
    App::new("org.example.lists")
        .window(move || Window::new(Cookbook::new(wrong)).size(380.0, 300.0))
}

#[dukui::preview]
pub(super) fn lists_right() -> App {
    picture(false)
}

#[dukui::preview]
fn lists_wrong() -> App {
    picture(true)
}
