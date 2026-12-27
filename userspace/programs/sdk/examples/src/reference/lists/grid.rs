// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A grid list, by the albums of a photo library.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;

use crate::reference::roles;
use crate::shown;

#[derive(Default)]
struct Albums {
    opened: Option<u32>,
    /// Whether the years run down, with the later ones to the right.
    down: bool,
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

impl Albums {
    // ANCHOR: GridColumns
    // ANCHOR: GridFlow
    /// As many years in a column as the window is tall, and as many columns
    /// as fit at this width.
    fn years_down(&self) -> Element<GalleryCommand> {
        grid_list(Self::years, Self::cell)
            .columns(GridColumns::Spread(96.0))
            .flow(GridFlow::Down)
            .on_activate(GalleryCommand::Open)
            // ANCHOR_END: GridFlow
            // ANCHOR_END: GridColumns
            .accessible_name(t!("albums-title"))
            .into_element()
    }
}

impl Component for Albums {
    type Command = GalleryCommand;

    fn view(&self) -> Element<GalleryCommand> {
        if self.down {
            return self.years_down();
        }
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

#[test]
fn years_that_run_down_stand_below_each_other() {
    let mut app = TestApp::showing(Albums { down: true, ..Albums::default() });
    let mut top = |year| app.find(Role::GridCell, year).place().map(|[_, top, ..]| top);
    assert!(top("2021") < top("2022"));
}

#[test]
fn the_albums_are_read_as_a_grid() {
    let mut app = TestApp::new(grid_list_picture());
    roles::hold(&mut app, &[("grid_list", Role::Grid, "Albums")]);
}
