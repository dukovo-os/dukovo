// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A grid list, by the albums of a photo library.

use dukui::access::Role;
use dukui::grid_list;
use dukui::prelude::*;
use dukui::testing::TestApp;

use crate::shown;

#[derive(Default)]
struct Albums {
    opened: Option<u32>,
}

const ALBUMS: [u32; 6] = [2021, 2022, 2023, 2024, 2025, 2026];

#[derive(Commands)]
enum GalleryCommand {
    /// Opens the album of a year.
    Open(u32),
}

impl Albums {
    fn years(&self) -> &[u32] {
        &ALBUMS
    }

    fn cell(&self, year: &u32) -> Element<GalleryCommand> {
        card(text(Text::data(&year.to_string()))).into_element().padding(Space::Related)
    }
}

impl Component for Albums {
    type Command = GalleryCommand;

    fn view(&self) -> Element<GalleryCommand> {
        // ANCHOR: grid_list
        grid_list(Self::years, Self::cell)
            .columns(3)
            .single()
            .on_activate(GalleryCommand::Open)
            // ANCHOR_END: grid_list
            .accessible_name(t!("albums-title"))
    }

    fn run(&mut self, command: GalleryCommand, _cx: &mut Cx<Self>) {
        match command {
            GalleryCommand::Open(year) => self.opened = Some(year),
        }
    }
}

#[dukui::preview]
fn grid_list_picture() -> App {
    shown(Albums::default, 300.0, 180.0)
}

#[test]
fn every_year_is_a_cell() {
    let mut app = TestApp::showing(Albums::default());
    app.expect(Role::GridCell, "2024");
}
