// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Colors and fonts, by a program that makes leaflets.

use dukui::access::{Action, Role};
use dukui::prelude::*;
use dukui::testing::TestApp;

use crate::reference::roles;
use crate::shown;

struct Leaflet {
    ink: Color,
    font: FontFamily,
    points: u32,
}

impl Default for Leaflet {
    fn default() -> Leaflet {
        Leaflet {
            ink: Color::rgb8(0x5c, 0x8f, 0xcb),
            // ANCHOR: FontFamily
            font: FontFamily::new("Noto Sans"),
            // ANCHOR_END: FontFamily
            points: 13,
        }
    }
}

#[derive(Commands)]
enum LeafletCommand {
    /// Sets the color of the words.
    Ink(Color),
    /// Sets the font of the words.
    Font(FontFamily),
    /// Sets the size of the words.
    Points(u32),
}

impl Component for Leaflet {
    type Command = LeafletCommand;

    fn view(&self) -> Element<LeafletCommand> {
        form![
            // ANCHOR: color_well
            color_well(self.ink, LeafletCommand::Ink).readable_on(Token::Background).eyedropper(),
            // ANCHOR_END: color_well
            // ANCHOR: font_field
            font_field(&self.font, LeafletCommand::Font).size(self.points, LeafletCommand::Points),
            // ANCHOR_END: font_field
        ]
        .padding(Space::Margin)
    }

    fn run(&mut self, command: LeafletCommand, _cx: &mut Cx<Self>) {
        match command {
            LeafletCommand::Ink(ink) => self.ink = ink,
            LeafletCommand::Font(font) => self.font = font,
            LeafletCommand::Points(points) => self.points = points,
        }
    }
}

#[dukui::preview]
fn color_well_picture() -> App {
    shown(Leaflet::default, 400.0, 130.0)
}

#[dukui::preview]
fn font_field_picture() -> App {
    color_well_picture()
}

#[dukui::preview]
fn font_family_picture() -> App {
    color_well_picture()
}

#[test]
fn a_color_is_chosen_by_its_code() {
    let mut app = TestApp::showing(Leaflet::default());
    app.click(Role::Button, "Ink");
    app.find(Role::TextField, "Code").perform(Action::Focus);
    app.press("Ctrl+A");
    app.type_text("tomato");
    app.press("Enter");
    app.press("Enter");
    assert!(app.find(Role::Button, "Ink").value().contains("#FF6347"));
}

#[test]
fn a_color_is_picked_from_the_screen() {
    let mut app = TestApp::showing(Leaflet::default());
    app.click(Role::Button, "Ink");
    app.click(Role::Button, "Pick from Screen");
    app.answer_color(Some(Color::rgb8(46, 139, 87)));
    assert!(app.find(Role::Button, "Ink").value().contains("#2E8B57"));
}

#[test]
fn a_font_is_found_by_its_name() {
    let mut app = TestApp::showing(Leaflet::default());
    app.click(Role::ComboBox, "Font");
    app.type_text("mono");
    app.press("Enter");
    assert_eq!(app.find(Role::ComboBox, "Font").value(), "JetBrains Mono");
}

#[test]
fn a_font_is_read_as_a_combo_box() {
    let mut app = TestApp::showing(Leaflet::default());
    roles::hold(&mut app, &[("font_field", Role::ComboBox, "Font")]);
}

#[test]
fn a_color_is_read_as_a_button() {
    let mut app = TestApp::showing(Leaflet::default());
    roles::hold(&mut app, &[("color_well", Role::Button, "Ink")]);
}
