// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Layouts that follow the room they have, by a music player.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;
use dukui::{col, row, text};

use crate::shown;

#[derive(Default)]
struct Player;

#[derive(Commands)]
enum RoomCommand {}

impl Player {
    fn narrow(&self) -> Element<RoomCommand> {
        col![text(t!("room-song")), text(t!("room-artist")).caption()].padding(Space::Margin)
    }

    fn wide(&self) -> Element<RoomCommand> {
        row![text(t!("room-song")), spacer(), text(t!("room-artist")).caption()]
            .padding(Space::Margin)
    }
}

impl Component for Player {
    type Command = RoomCommand;

    fn view(&self) -> Element<RoomCommand> {
        col![
            // ANCHOR: adaptive
            adaptive(Self::narrow).regular(Self::wide),
            // ANCHOR_END: adaptive
        ]
    }

    fn run(&mut self, command: RoomCommand, _cx: &mut Cx<Self>) {
        match command {}
    }
}

#[dukui::preview]
fn adaptive_picture() -> App {
    shown(Player::default, 260.0, 120.0)
}

#[derive(Default)]
struct Cover;

impl Cover {
    // ANCHOR: Room
    fn cover(&self, room: Room) -> Element<RoomCommand> {
        let side = room.size().width.min(room.size().height);
        let square = card(text(t!("room-song")))
            .into_element()
            .width(Length::Fixed(side - 24.0))
            .height(Length::Fixed(side - 24.0));
        col![square].align(Align::Center).padding(Space::Margin)
    }
    // ANCHOR_END: Room
}

impl Component for Cover {
    type Command = RoomCommand;

    fn view(&self) -> Element<RoomCommand> {
        // ANCHOR: responsive
        responsive(Self::cover)
        // ANCHOR_END: responsive
    }

    fn run(&mut self, command: RoomCommand, _cx: &mut Cx<Self>) {
        match command {}
    }
}

#[dukui::preview]
fn responsive_picture() -> App {
    shown(Cover::default, 260.0, 160.0)
}

#[dukui::preview]
fn room_picture() -> App {
    responsive_picture()
}

#[test]
fn the_artist_shows_in_a_narrow_room() {
    let mut app = TestApp::showing(Player);
    app.expect(Role::Label, "The Harbor Lights");
}
