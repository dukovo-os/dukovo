// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Layouts that follow the room they have, by a music player.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;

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
        // ANCHOR: adaptive
        adaptive(Self::narrow).regular(Self::wide).into_element()
        // ANCHOR_END: adaptive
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
        // A square that takes half of the shorter side.
        let side = Length::Fixed(room.size().width.min(room.size().height) / 2.0);
        let square = card(text(t!("room-song"))).into_element().width(side).height(side);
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

#[derive(Default)]
struct Strip;

impl Component for Strip {
    type Command = RoomCommand;

    fn view(&self) -> Element<RoomCommand> {
        // ANCHOR: first_fit
        // The artist leaves where the strip has no room for both.
        let song = || text(t!("room-song"));
        let artist = text(t!("room-artist")).caption();
        first_fit([row![song(), spacer(), artist], row![song()]])
        // ANCHOR_END: first_fit
    }

    fn run(&mut self, command: RoomCommand, _cx: &mut Cx<Self>) {
        match command {}
    }
}

#[dukui::preview]
fn first_fit_picture() -> App {
    shown(Strip::default, 260.0, 60.0)
}

#[test]
fn the_artist_shows_in_a_narrow_room() {
    let mut app = TestApp::showing(Player);
    app.expect(Role::Label, "The Harbor Lights");
}

#[test]
fn the_artist_leaves_a_strip_too_narrow_for_both() {
    let mut app = TestApp::showing(Strip);
    app.expect(Role::Label, "The Harbor Lights");
    app.resize(90, 60);
    assert!(!app.has(Role::Label, "The Harbor Lights"));
}
