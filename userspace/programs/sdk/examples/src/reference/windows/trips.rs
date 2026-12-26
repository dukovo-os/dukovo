// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A window for each trip, opened from a list of them.

use dukui::WindowKey;
use dukui::access::Role;
use dukui::prelude::*;
use dukui::testing::TestApp;

use crate::shown;

#[derive(Default)]
struct Trips {
    map: Option<WindowId>,
}

#[derive(Commands)]
enum TripsCommand {
    /// Opens the trip to Lisbon.
    Open,
    /// Opens or closes the map.
    ToggleMap,
}

impl Component for Trips {
    type Command = TripsCommand;

    fn view(&self) -> Element<TripsCommand> {
        row![button(TripsCommand::Open).primary(), button(TripsCommand::ToggleMap)]
            .padding(Space::Margin)
    }

    // ANCHOR: WindowId
    fn run(&mut self, command: TripsCommand, cx: &mut Cx<Self>) {
        match command {
            TripsCommand::Open => {
                cx.open_window(trip_window("Lisbon"));
            }
            // The person may have closed the map themselves.
            TripsCommand::ToggleMap => match self.map.filter(|map| system::window_is_open(*map)) {
                Some(map) => cx.close_window_id(map),
                None => self.map = Some(cx.open_window(map_window())),
            },
        }
    }
    // ANCHOR_END: WindowId
}

struct Trip {
    city: &'static str,
}

#[derive(Commands)]
enum TripCommand {}

impl Component for Trip {
    type Command = TripCommand;

    fn view(&self) -> Element<TripCommand> {
        text(Text::data(self.city)).heading().padding(Space::Margin)
    }

    fn run(&mut self, command: TripCommand, _cx: &mut Cx<Self>) {
        match command {}
    }
}

// ANCHOR: Window
// ANCHOR: IntoWindow
/// One window for each city: opening it again brings it forward.
fn trip_window(city: &'static str) -> impl IntoWindow<Trip> {
    Window::new(Trip { city }).size(480.0, 320.0).min_size(320.0, 240.0).unique(city)
}
// ANCHOR_END: IntoWindow
// ANCHOR_END: Window

// ANCHOR: WindowKind
// ANCHOR: Tabbing
/// A small window that stays above the list it belongs to.
fn map_window() -> Window<Trip> {
    Window::new(Trip { city: "Map" })
        .size(320.0, 240.0)
        .kind(WindowKind::Utility)
        .tabbing(Tabbing::Never)
        .owned()
}
// ANCHOR_END: Tabbing
// ANCHOR_END: WindowKind

// ANCHOR: WindowKey
/// Any key that can be compared, hashed and serialized names a window.
fn only_one<C: Component>(window: Window<C>, key: impl WindowKey) -> Window<C> {
    window.unique(key)
}
// ANCHOR_END: WindowKey

#[dukui::preview]
fn window_picture() -> App {
    shown(Trips::default, 240.0, 80.0)
}

#[test]
fn a_trip_opens_in_one_window_only() {
    let mut app = TestApp::showing(Trips::default());
    app.click(Role::Button, "Open trip");
    assert_eq!(app.windows(), 2);
    app.window(0).show();
    app.click(Role::Button, "Open trip");
    assert_eq!(app.windows(), 2);
    app.window(0).show();
    app.click(Role::Button, "Map");
    assert_eq!(app.windows(), 3);
    app.window(0).show();
    app.click(Role::Button, "Map");
    assert_eq!(app.windows(), 2);
    let _ = only_one(Window::new(Trip { city: "Porto" }), "Porto");
}
