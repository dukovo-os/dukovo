// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The recipe window of the guide to layout.

use dukui::access::Role;
use dukui::layout::Room;
use dukui::prelude::*;
use dukui::testing::TestApp;

use crate::shown;

#[derive(Default)]
struct Recipe {
    servings: u32,
}

#[derive(Commands)]
#[commands(prefix = "dinner")]
enum DinnerCommand {
    /// Saves the recipe.
    Keep,
    /// Shares the recipe.
    Send,
}

impl Component for Recipe {
    type Command = DinnerCommand;

    fn view(&self) -> Element<DinnerCommand> {
        split![
            pane(self.contents()).min_width(140.0).collapsible().title(t!("dinner-contents")),
            self.page(),
        ]
        .id("recipe")
        .into_element()
    }

    fn run(&mut self, command: DinnerCommand, _cx: &mut Cx<Self>) {
        match command {
            DinnerCommand::Keep | DinnerCommand::Send => {}
        }
    }
}

impl Recipe {
    // ANCHOR: columns
    fn page(&self) -> Element<DinnerCommand> {
        col![
            text(t!("dinner-title")).heading(),
            text(t!("dinner-serves", count = self.servings)).caption(),
            scroll(text(t!("dinner-steps"))).height(Length::Fill),
            row![spacer(), button(DinnerCommand::Send), button(DinnerCommand::Keep).primary()],
        ]
        .padding(Space::Margin)
        .width(Length::Fill)
    }
    // ANCHOR_END: columns

    fn contents(&self) -> Element<DinnerCommand> {
        col![text(t!("dinner-ingredients")), text(t!("dinner-method"))].padding(Space::Margin)
    }
}

// ANCHOR: grid
struct Facts;

#[derive(Commands)]
#[commands(prefix = "facts")]
enum FactsCommand {}

impl Component for Facts {
    type Command = FactsCommand;

    fn view(&self) -> Element<FactsCommand> {
        grid([Length::Fixed(100.0), Length::Fill])
            .rows([
                [text(t!("facts-prepare")).caption(), text(t!("facts-ten"))],
                [text(t!("facts-cook")).caption(), text(t!("facts-forty"))],
            ])
            .padding(Space::Margin)
    }

    fn run(&mut self, command: FactsCommand, _cx: &mut Cx<Self>) {
        match command {}
    }
}
// ANCHOR_END: grid

// ANCHOR: adaptive
struct Now;

#[derive(Commands)]
#[commands(prefix = "now")]
enum NowCommand {}

impl Now {
    fn narrow(&self) -> Element<NowCommand> {
        col![text(t!("dinner-title")), text(t!("facts-forty")).caption()].padding(Space::Margin)
    }

    fn wide(&self) -> Element<NowCommand> {
        row![text(t!("dinner-title")), spacer(), text(t!("facts-forty")).caption()]
            .padding(Space::Margin)
    }
}

impl Component for Now {
    type Command = NowCommand;

    fn view(&self) -> Element<NowCommand> {
        adaptive(Self::narrow).regular(Self::wide).into_element()
    }

    fn run(&mut self, command: NowCommand, _cx: &mut Cx<Self>) {
        match command {}
    }
}
// ANCHOR_END: adaptive

// ANCHOR: tiles
/// The side of a tile where `columns` of them fill the room.
fn side(room: Room, columns: u32) -> f64 {
    let scale = room.scale();
    (room.width() / f64::from(columns) * scale).floor() / scale
}
// ANCHOR_END: tiles

// ANCHOR: text
fn styles<C: 'static>() -> Element<C> {
    col![
        text(t!("dinner-title")).display(),
        text(t!("dinner-ingredients")).heading(),
        text(t!("dinner-method")),
        text(t!("facts-forty")).caption(),
        text(t!("dinner-steps")).max_lines(2),
    ]
    .padding(Space::Margin)
}
// ANCHOR_END: text

struct Styles;

#[derive(Commands)]
#[commands(prefix = "styles")]
enum StylesCommand {}

impl Component for Styles {
    type Command = StylesCommand;

    fn view(&self) -> Element<StylesCommand> {
        styles()
    }

    fn run(&mut self, command: StylesCommand, _cx: &mut Cx<Self>) {
        match command {}
    }
}

fn recipe() -> Recipe {
    Recipe { servings: 4 }
}

#[dukui::preview]
fn columns_picture() -> App {
    shown(recipe, 620.0, 260.0)
}

#[dukui::preview]
fn grid_picture() -> App {
    shown(|| Facts, 300.0, 120.0)
}

#[dukui::preview]
fn adaptive_picture() -> App {
    shown(|| Now, 280.0, 120.0)
}

#[dukui::preview]
fn text_picture() -> App {
    shown(|| Styles, 360.0, 260.0)
}

#[test]
fn the_recipe_shows_for_how_many_it_is() {
    let mut app = TestApp::showing(recipe());
    app.expect(Role::Label, "For 4 people");
}

#[test]
fn tiles_are_whole_pixels_wide_and_fit_the_room() {
    assert_eq!(side(Room::new(Size::new(100.0, 80.0)), 3), 33.0);
    assert_eq!(side(Room::new(Size::new(120.0, 80.0)), 3), 40.0);
}
