// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Colors, by the calendars of a planner and a color the person types.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::style::{ColorError, ColorSpace, DataColor, NamedColor};
use dukui::testing::TestApp;
use dukui::{canvas, col, row, swatch, text};

use crate::shown;

#[derive(Default)]
struct Calendars;

#[derive(Commands)]
enum CalendarCommand {}

// ANCHOR: NamedColor
/// A calendar's color is one of the twelve a theme defines, so it reads in
/// every scheme.
const WORK: NamedColor = NamedColor::Blue;
// ANCHOR_END: NamedColor

// ANCHOR: DataColor
/// The color the person gave a calendar: a named one, or any other.
fn color_of(custom: Option<Color>) -> DataColor {
    custom.map_or(DataColor::from(WORK), DataColor::from)
}
// ANCHOR_END: DataColor

// ANCHOR: ColorError
fn typed(text: &str) -> Result<Color, ColorError> {
    Color::parse(text)
}
// ANCHOR_END: ColorError

impl Component for Calendars {
    type Command = CalendarCommand;

    fn view(&self) -> Element<CalendarCommand> {
        let custom = typed("#b5651d").ok();
        col![
            row![swatch(color_of(None), t!("colors-work")), text(t!("colors-work"))]
                .spacing(Space::Related),
            row![swatch(color_of(custom), t!("colors-home")), text(t!("colors-home"))]
                .spacing(Space::Related),
            canvas(|painter, cx| {
                // ANCHOR: Token
                // A token follows the scheme and the theme.
                let ink = cx.color(Token::Accent);
                // ANCHOR_END: Token
                // ANCHOR: ColorSpace
                let pale = Color::mix_in(ink, cx.color(Token::Page), 0.6, ColorSpace::Oklab);
                // ANCHOR_END: ColorSpace
                let day = |left| Rect::new(Point::new(left, 0.0), Size::new(40.0, 20.0));
                painter.fill(&day(0.0), ink);
                painter.fill(&day(48.0), pale);
            })
            .describe(t!("colors-days"))
            .into_element()
            .height(Length::Fixed(20.0)),
        ]
        .spacing(Space::Related)
        .padding(Space::Margin)
    }

    fn run(&mut self, command: CalendarCommand, _cx: &mut Cx<Self>) {
        match command {}
    }
}

#[dukui::preview]
fn named_color_picture() -> App {
    shown(Calendars::default, 240.0, 120.0)
}

#[dukui::preview]
fn data_color_picture() -> App {
    named_color_picture()
}

#[dukui::preview]
fn token_picture() -> App {
    named_color_picture()
}

#[dukui::preview]
fn color_space_picture() -> App {
    named_color_picture()
}

#[test]
fn a_typed_color_is_read_or_refused() {
    assert!(typed("#b5651d").is_ok());
    assert!(typed("brownish").is_err());
    let mut app = TestApp::showing(Calendars);
    app.expect(Role::Label, "Work");
}
