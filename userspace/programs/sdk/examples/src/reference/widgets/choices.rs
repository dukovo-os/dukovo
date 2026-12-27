// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! One or several of a few, by the filters of a recipe box.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;

use crate::reference::roles;
use crate::shown;

#[derive(CommandArg, Clone, Copy, Debug, PartialEq, Eq)]
enum Meal {
    Breakfast,
    Lunch,
    Dinner,
}

#[derive(CommandArg, Clone, Copy, Debug, PartialEq, Eq)]
enum Diet {
    Vegetarian,
    Vegan,
}

struct Filters {
    meal: Meal,
    diets: Vec<Diet>,
    servings: u8,
}

impl Default for Filters {
    fn default() -> Filters {
        Filters { meal: Meal::Dinner, diets: vec![Diet::Vegetarian], servings: 4 }
    }
}

#[derive(Commands)]
enum FilterCommand {
    /// Shows the recipes of a meal.
    Meal(Meal),
    /// Shows the recipes that fit the diets.
    Diets(Vec<Diet>),
    /// Sets for how many people to cook.
    Servings(u8),
}

impl Component for Filters {
    type Command = FilterCommand;

    fn view(&self) -> Element<FilterCommand> {
        col![
            // ANCHOR: choice
            choice(self.meal, FilterCommand::Meal).segmented(),
            choice(self.servings, FilterCommand::Servings)
                .of([2, 4, 6])
                .label(|count| t!("filter-people", count = *count))
                .combo(),
            // ANCHOR_END: choice
            // ANCHOR: choices
            choices(self.diets.clone(), FilterCommand::Diets),
            // ANCHOR_END: choices
        ]
        .padding(Space::Margin)
    }

    fn run(&mut self, command: FilterCommand, _cx: &mut Cx<Self>) {
        match command {
            FilterCommand::Meal(meal) => self.meal = meal,
            FilterCommand::Diets(diets) => self.diets = diets,
            FilterCommand::Servings(servings) => self.servings = servings,
        }
    }
}

#[dukui::preview]
fn choice_picture() -> App {
    shown(Filters::default, 300.0, 180.0)
}

#[dukui::preview]
fn choices_picture() -> App {
    choice_picture()
}

#[test]
fn another_meal_can_be_picked() {
    let mut app = TestApp::showing(Filters::default());
    app.click(Role::RadioButton, "Lunch");
    assert!(app.find(Role::RadioButton, "Lunch").is_checked());
    app.click(Role::CheckBox, "Vegan");
    assert!(app.find(Role::CheckBox, "Vegan").is_checked());
}

#[test]
fn a_choice_is_read_as_one_group() {
    let mut app = TestApp::new(choice_picture());
    let elements = [("choice", Role::RadioGroup, "Meal"), ("choices", Role::Group, "Diets")];
    roles::hold(&mut app, &elements);
}
