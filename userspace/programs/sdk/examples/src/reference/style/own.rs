// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What an app has of its own beside the theme, by the board of a game of
//! berries.

use dukui::BRAND_FAMILY;
use dukui::access::Role;
use dukui::prelude::*;
use dukui::style::ByScheme;
use dukui::testing::{TestApp, assert_shape_shows};

use crate::shown;

// ANCHOR: ByScheme
/// The color of the board's grass. In high contrast the theme's own stands in.
const GRASS: ByScheme<Color> =
    ByScheme { dark: Color::hex("#1F3B24"), light: Color::hex("#CFE8C4"), high_contrast: None };
// ANCHOR_END: ByScheme

struct Berries;

#[derive(Commands)]
enum BerriesCommand {}

impl Component for Berries {
    type Command = BerriesCommand;

    fn view(&self) -> Element<BerriesCommand> {
        // ANCHOR: BRAND_FAMILY
        let name = TextStyle::display().font(BRAND_FAMILY);
        let title = text(t!("berries-title")).style(name);
        // ANCHOR_END: BRAND_FAMILY
        let board = canvas(|painter, cx| {
            let grass = GRASS.of(cx.scheme()).copied().unwrap_or(cx.color(Token::Page));
            painter.fill(&Rect::new(Point::new(0.0, 0.0), cx.size()), grass);
            painter.fill(&Circle::new(Point::new(40.0, 30.0), 9.0), berry(cx.scheme()));
        });
        // ANCHOR: BadgeTone
        let record = badge(t!("berries-record")).tone(BadgeTone::Highlighted);
        // ANCHOR_END: BadgeTone
        col![
            title,
            board.describe(t!("berries-board")).into_element().height(Length::Fixed(60.0)),
            row![text(t!("berries-eaten", count = 41)), record].align(Align::Center),
        ]
        .padding(Space::Margin)
    }

    fn run(&mut self, command: BerriesCommand, _cx: &mut Cx<Self>) {
        match command {}
    }
}

fn berry(scheme: Scheme) -> Color {
    Color::hex(if scheme == Scheme::Light { "#8E1B2A" } else { "#F06A5D" })
}

#[dukui::preview]
fn by_scheme_picture() -> App {
    shown(|| Berries, 260.0, 190.0)
}

#[dukui::preview]
fn badge_tone_picture() -> App {
    by_scheme_picture()
}

#[dukui::preview]
fn brand_family_picture() -> App {
    by_scheme_picture()
}

// ANCHOR: assert_shape_shows
#[test]
fn a_berry_shows_on_the_grass_of_each_scheme() {
    assert_shape_shows("a berry", &[berry(Scheme::Dark)], &[GRASS.dark]);
    assert_shape_shows("a berry", &[berry(Scheme::Light)], &[GRASS.light]);
}
// ANCHOR_END: assert_shape_shows

#[test]
fn the_board_says_what_it_shows() {
    let mut app = TestApp::showing(Berries);
    app.expect(Role::Label, "Your record");
}
