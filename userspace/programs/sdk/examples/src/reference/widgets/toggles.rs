// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Toggles, by the settings of a photo library.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;

use crate::reference::roles;
use crate::shown;

struct Sharing {
    location: bool,
    backup: bool,
    favorites: bool,
}

impl Default for Sharing {
    fn default() -> Sharing {
        Sharing { location: false, backup: true, favorites: true }
    }
}

#[derive(Commands)]
enum SharingCommand {
    /// Keeps the place a photo was taken.
    IncludeLocation(bool),
    /// Backs up new photos.
    BackUp(bool),
    /// Shows only favorite photos.
    FavoritesOnly(bool),
}

impl Component for Sharing {
    type Command = SharingCommand;

    fn view(&self) -> Element<SharingCommand> {
        col![
            // ANCHOR: toggle
            toggle(self.location, SharingCommand::IncludeLocation),
            toggle(self.backup, SharingCommand::BackUp).switch(),
            toggle(self.favorites, SharingCommand::FavoritesOnly).as_button(),
            // ANCHOR_END: toggle
        ]
        .padding(Space::Margin)
    }

    fn run(&mut self, command: SharingCommand, _cx: &mut Cx<Self>) {
        match command {
            SharingCommand::IncludeLocation(on) => self.location = on,
            SharingCommand::BackUp(on) => self.backup = on,
            SharingCommand::FavoritesOnly(on) => self.favorites = on,
        }
    }
}

#[dukui::preview]
fn toggle_picture() -> App {
    shown(Sharing::default, 260.0, 140.0)
}

#[test]
fn a_click_turns_location_on() {
    let mut app = TestApp::showing(Sharing::default());
    app.click(Role::CheckBox, "Include location");
    assert!(app.find(Role::CheckBox, "Include location").is_checked());
}

#[test]
fn a_toggle_is_read_as_a_check_box() {
    let mut app = TestApp::new(toggle_picture());
    roles::hold(&mut app, &[("toggle", Role::CheckBox, "Include location")]);
}
