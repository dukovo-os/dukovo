// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The mazes to choose from: the four gardens, and the five mazes of the
//! one that is chosen, each as it lies.

use dukui::Weight;
use dukui::layout::Room;
use dukui::prelude::*;
use dukui::style::{Border, ControlSize};

use super::window::{AppCommand, Meander};
use super::{home, scenes, words};

/// The widest the page's plates are together.
const WIDEST: f64 = 864.0;
/// The least width of a maze's card, and the gap between two.
const CARD: f64 = 150.0;
const GAP: f64 = 14.0;
/// How high a maze is for its width.
const SHAPE: f64 = 20.0 / 28.0;
/// The mazes of a garden.
const MAZES: u8 = 5;

/// The page of `window`.
pub(super) fn page(_: &Meander) -> Element<AppCommand> {
    let page = responsive(|window: &Meander, room: Room| {
        let round = home::round(room);
        let width = (room.width() - 2.0 * round).min(WIDEST);
        let chosen = window.maze();
        let content = col![
            col![
                text(t!("mazes")).large_title(),
                text(t!("mazes-about")).style(TextStyle::body().size(13.5)),
            ]
            .spacing(0.0),
            choice(words::garden_of(chosen), AppCommand::Place)
                .segmented()
                .align_self(Align::Start),
            text(words::garden_about(words::garden_of(chosen))).style(TextStyle::body().size(12.5)),
            mazes_of(window, chosen, width),
            wrap![
                button(AppCommand::PlayMaze)
                    .prominent()
                    .control_size(ControlSize::Scene)
                    .id("onward"),
                button(AppCommand::GoHome).control_size(ControlSize::Scene),
            ]
            .spacing(9.0),
        ]
        .spacing(14.0)
        .width(Length::Fixed(width));
        scroll(content)
            .around(Inset::vertical(22.0).horizontal(round))
            .align(Align::Center)
            .id("mazes")
    });
    stack![scenes::behind(true), page].into_element()
}

/// The five mazes of the garden the maze of number `chosen` is in.
fn mazes_of(window: &Meander, chosen: u8, width: f64) -> Element<AppCommand> {
    let beside = ((width + GAP) / (CARD + GAP)).floor().clamp(1.0, f64::from(MAZES));
    let card = ((width + GAP) / beside).floor() - GAP;
    let first = words::first_of(words::garden_of(chosen));
    let book = window.book.get();
    let state = |number: u8| words::maze_state(number, &book.results);
    choice(chosen, AppCommand::Maze)
        .of(first..first + MAZES)
        .label(|&number| words::maze_name(number))
        .drawn(move |&number| {
            let tile = tile(number, state(number), card);
            if number == chosen { tile.border(Border::Chosen) } else { tile }
        })
        .describe(move |&number| state(number))
        .spacing(GAP)
}

/// A maze's card, as wide as `width`.
fn tile(number: u8, state: Text, width: f64) -> Element<AppCommand> {
    let name = t!("maze-named", number = number, name = words::maze_name(number));
    let words = col![
        text(name).style(TextStyle::body().size(13.5).weight(Weight::Semibold)),
        text(state).style(TextStyle::body().size(12.0)).color(Token::Muted),
    ]
    .spacing(1.0);
    card(words)
        .picture(scenes::maze(number).height(Length::Fixed(width * SHAPE)))
        .over_scene()
        .width(Length::Fixed(width))
        .height(Length::Fill)
}
