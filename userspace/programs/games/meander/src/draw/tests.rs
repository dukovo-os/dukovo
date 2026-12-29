// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Pictures of the garden, each kept in `tests/golden`.

use dukui::prelude::*;
use dukui::testing::TestApp;

use super::still::{Still, lying, picture};
use super::*;
use crate::app::AppCommand;
use crate::app::tests::SCHEMES;
use crate::rules::Board;

/// The garden of the drawing "Meander: Classic".
fn classic() -> Still {
    Still::open(28, 20)
        .snake(Player::Leaf, &[(6, 17), (6, 12), (12, 12), (12, 7), (19, 7)])
        .berry((23, 5))
        .golden((16, 12), 0.62)
        .flowers(&[
            (3, 3),
            (8, 2),
            (21, 14),
            (5, 9),
            (15, 4),
            (24, 3),
            (9, 16),
            (17, 15),
            (23, 9),
            (2, 14),
            (13, 17),
            (20, 2),
            (25, 17),
            (10, 9),
            (15, 10),
            (19, 17),
            (2, 7),
            (11, 4),
            (26, 12),
            (21, 11),
        ])
}

struct Scene(Still);

impl Component for Scene {
    type Command = AppCommand;

    fn run(&mut self, _: AppCommand, _: &mut Cx<Scene>) {}

    fn view(&self) -> Element<AppCommand> {
        let still = self.0.clone();
        picture(&(), move |_| still.clone()).describe(Text::verbatim("A garden")).into_element()
    }
}

/// Keeps the pictures of `still` in a window of `size`, in each scheme.
fn pictures(name: &str, still: Still, (width, height): (u32, u32)) {
    let mut app = TestApp::showing(Scene(still));
    app.resize(width, height);
    app.snapshot_in(name, SCHEMES);
}

#[test]
fn a_classic_garden() {
    pictures("classic", classic(), (760, 590));
}

#[test]
fn gardens_with_water_locks_and_night() {
    let size = (596, 434);
    let water = Still::maze(6).snake(Player::Leaf, &[(6, 16), (6, 8)]).berry((25, 3));
    pictures("water", water, size);
    let corners = [(11, 18), (6, 18), (6, 13), (4, 13), (4, 8)];
    let locks = Still::maze(12).snake(Player::Leaf, &corners).berry((23, 5)).eaten(4);
    pictures("locks", locks, size);
    let mut night =
        Still::maze(16).snake(Player::Leaf, &[(8, 18), (8, 12), (12, 12)]).berry((20, 4));
    night.dark = 1.0;
    pictures("night", night, size);
}

#[test]
fn a_garden_that_leads_round_with_two_snakes() {
    let mut leaf = lying(&[(20, 4), (27, 4)]);
    leaf.splice(0..0, lying(&[(0, 4), (1, 4)]));
    let board = Board::open(28, 20, true);
    let mut still = Still::of(Plan { board, night: false })
        .with(Player::Leaf, leaf)
        .snake(Player::River, &[(24, 3), (24, 12), (17, 12), (17, 8)])
        .berry((23, 5))
        .flowers(&[(3, 3), (8, 2), (21, 14), (5, 9), (15, 4), (9, 16), (2, 14), (13, 17)]);
    still.done = 0.4;
    pictures("two", still, (596, 434));
}

/// A picture of the night says no more than [`Seen`](crate::rules::seen::Seen)
/// does: another garden in the dark is the same picture.
#[test]
fn what_lies_in_the_dark_changes_no_picture() {
    // Hedges come before these, and the chance that strews their leaves.
    let another =
        Still::maze(16).stand(Tile::Stone, (25, 18), (3, 2)).stand(Tile::Water, (0, 18), (3, 2));
    let mut night = another.snake(Player::Leaf, &[(8, 18), (8, 12), (12, 12)]).berry((20, 4));
    night.dark = 1.0;
    pictures("night", night, (596, 434));
}
