// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Golden images of the display widgets, the canvas and the rating example
//! (section 40.2 of the design), in the variants of every widget's sheet:
//! three schemes, 100 and 200 percent text and both directions, at the
//! scales 1, 1.25, 1.5 and 2 (see `golden`).
//!
//! The pulse of a placeholder and the day of the calendar are the same in
//! every image: the pulse is the render thread's, and the calendar reads a
//! day the test sets.
//!
//! `DUKUI_BLESS=1 cargo test -p dukui --features testing golden` writes the
//! images again.

use dukui_render::color::Color;
use dukui_render::geometry::{Circle, Point, Rect, Size};
use dukui_render::golden::{Picture, Threads};
use dukui_render::stroke::StrokeStyle;
use dukui_text::TextStyle;
use dukui_tokens::Token;

use super::display_tests::*;
use super::golden::{panel, sheets};
use super::tests::{Cmd, E};
use super::{
    CanvasCx, avatar, avatar_stack, calendar, canvas, card, image, keys_label, meter, shelf,
    status_page, swatch, text,
};
use crate::format::PersonName;
use crate::image::{Alpha, Image, ImageSource};
use crate::layout::{Align, Length};
use crate::render::Painter;
use crate::style::{Border, Scheme};
use crate::time::settings::{begin_batch, forget_batches, set_zone_for_test};
use crate::time::{Date, TimeZone};
use crate::window_tree::env::Direction;
use crate::{IntoElement, Presence, Text, col, row};

fn people() -> Vec<PersonName> {
    vec![
        PersonName::new("Ada", "Lovelace"),
        PersonName::new("Grace", "Hopper"),
        PersonName::new("Katherine", "Johnson"),
        PersonName::new("Alan", "Turing"),
        PersonName::new("Margaret", "Hamilton"),
        PersonName::new("Linus", "Torvalds"),
    ]
}

fn picture() -> ImageSource {
    let mut pixels = Vec::new();
    for y in 0..16_u8 {
        for x in 0..16_u8 {
            pixels.extend_from_slice(&[x * 16, y * 16, 200, 255]);
        }
    }
    ImageSource::held(Image::new(16, 16, pixels, Alpha::Straight).expect("an image of its size"))
}

#[test]
fn meters_in_their_variants() {
    let wide = |bar: crate::Meter| bar.width(Length::Fixed(170.0));
    let view: E = col![
        wide(meter(81.0, 0.0..=100.0).low(20.0).high(80.0).optimum(0.0)),
        wide(meter(50.0, 0.0..=100.0).low(20.0).high(80.0).optimum(0.0)),
        wide(meter(10.0, 0.0..=100.0).low(20.0).high(80.0).optimum(0.0)),
        wide(meter(90.0, 0.0..=100.0).low(20.0).high(80.0).optimum(100.0)),
        wide(meter(5.0, 0.0..=100.0).low(20.0).high(80.0).optimum(100.0)),
        wide(meter(0.0, 0.0..=100.0)),
        wide(meter(60.0, 0.0..=100.0)),
        wide(meter(100.0, 0.0..=100.0)),
    ]
    .padding(8.0)
    .spacing(9.0);
    sheets("meter", Size::new(190.0, 190.0), &view);
}

#[test]
fn slim_meters_in_their_variants() {
    use crate::style::NamedColor;
    let wide = |bar: crate::Meter| bar.slim().width(Length::Fixed(170.0));
    let view: E = col![
        wide(meter(94.0, 0.0..=100.0).fill_color(NamedColor::Orange)),
        wide(meter(38.0, 0.0..=100.0).fill_color(NamedColor::Blue)),
        wide(meter(2.0, 0.0..=100.0)),
        wide(meter(0.0, 0.0..=100.0)),
        wide(meter(100.0, 0.0..=100.0)),
        wide(meter(50.0, 0.0..=100.0).low(20.0).high(80.0).optimum(0.0)),
    ]
    .padding(8.0)
    .spacing(9.0);
    sheets("meter-slim", Size::new(190.0, 116.0), &view);
}

#[test]
fn avatars_in_their_variants() {
    let all = people();
    let presences = [Presence::Online, Presence::Away, Presence::Busy, Presence::Offline];
    let faces: Vec<E> = all.iter().map(|name| avatar(name, None).into_element()).collect();
    let view: E = col![
        crate::wrap(faces).spacing(6.0),
        row![
            avatar(&all[0], None).presence(presences[0]),
            avatar(&all[1], None).presence(presences[1]),
            avatar(&all[2], None).presence(presences[2]),
            avatar(&all[3], None).presence(presences[3]),
        ]
        .spacing(8.0),
        row![
            avatar(&all[4], picture()).presence(Presence::Online),
            avatar(&all[5], None).size(48.0)
        ]
        .spacing(8.0),
        avatar_stack(all.iter().map(|name| avatar(name, None)).take(3)),
        avatar_stack(all.iter().map(|name| avatar(name, None))).most(4).size(24.0),
    ]
    .padding(8.0)
    .spacing(8.0);
    sheets("avatar", Size::new(190.0, 270.0), &view);
}

#[test]
fn cards_in_their_variants() {
    let scene = || {
        let draw = |painter: &mut Painter<'_>, view: &CanvasCx<'_, '_>| {
            let all = Rect::new(Point::new(0.0, 0.0), view.size());
            painter.fill(&all, view.color(Token::Accent));
        };
        canvas::<Cmd>(draw).height(Length::Fixed(30.0))
    };
    let level = |name: &'static str| {
        card(text(Text::verbatim(name))).picture(scene()).width(Length::Fixed(84.0))
    };
    let view: E = col![
        card(col![
            text(Text::verbatim("Notes")).heading(),
            text(Text::verbatim("Twelve notes, three pinned")).caption()
        ]),
        card(row![text(Text::verbatim("Open")), super::button(Cmd::Save)].spacing(8.0))
            .on_activate(Cmd::Pin(true)),
        card(text(Text::verbatim("Locked"))).on_activate(Cmd::Locked(false)),
        row![level("First").border(Border::Chosen), level("Second")].spacing(12.0),
    ]
    .padding(10.0)
    .spacing(12.0);
    sheets("card", Size::new(200.0, 268.0), &view);
}

#[test]
fn a_card_that_warns_has_a_line_and_a_ground_in_that_color() {
    let words = |words: &'static str| text(Text::verbatim(words));
    let view: E = row![
        card(col![words("Disk"), words("98%")].spacing(4.0)).warns(),
        card(col![words("Network"), words("1.2 MB/s")].spacing(4.0)),
    ]
    .padding(10.0)
    .spacing(12.0);
    sheets("card-warns", Size::new(220.0, 80.0), &view);
}

#[test]
fn what_lies_flush_in_a_card_reaches_its_line() {
    let words = |words: &'static str| text(Text::verbatim(words)).padding(8.0);
    let rule = || {
        let draw = |painter: &mut Painter<'_>, view: &CanvasCx<'_, '_>| {
            let all = Rect::new(Point::new(0.0, 0.0), view.size());
            painter.fill(&all, view.color(Token::Border));
        };
        canvas::<Cmd>(draw).height(Length::Fixed(1.0))
    };
    let rows = col![words("Photo import"), rule(), words("Browser"), rule()];
    let view: E = col![card(rows).flush().width(Length::Fill)].padding(10.0);
    sheets("card-flush", Size::new(200.0, 90.0), &view);
}

#[test]
fn a_framed_card_lies_flat_with_a_line_in_the_accent_color() {
    let view: E = col![
        text(Text::verbatim("It is in the Trash.")),
        card(row![text(Text::verbatim("See the Trash.")), super::button(Cmd::Save)].spacing(8.0))
            .framed(),
    ]
    .padding(10.0)
    .spacing(12.0);
    sheets("card-framed", Size::new(260.0, 100.0), &view);
}

#[test]
fn status_pages_in_their_variants() {
    let view: E = status_page::<Cmd>("document-save", Text::verbatim("Nothing here yet"))
        .description(Text::verbatim("Notes you make show up here."))
        .command(Cmd::Save)
        .into_element();
    sheets("status_page", Size::new(220.0, 160.0), &view);
}

#[test]
fn key_caps_in_their_variants() {
    let view: E = col![
        keys_label("Ctrl+S"),
        keys_label("Ctrl+Shift+Z"),
        keys_label("Alt+Enter"),
        keys_label("Super+Up"),
        row![text(Text::verbatim("Save")), keys_label("Ctrl+S")].spacing(8.0),
    ]
    .padding(8.0)
    .spacing(8.0);
    sheets("keys_label", Size::new(170.0, 130.0), &view);
}

#[test]
fn calendars_in_their_variants() {
    forget_batches();
    set_zone_for_test(TimeZone::UTC);
    begin_batch("2026-12-09T12:00:00Z".parse().expect("an instant"));
    let day = |d: u8| Date::new(2026, 12, d).expect("a day");
    let view: crate::element::Element<Day> =
        col![calendar(day(15), Day::Show).marked([day(3), day(15), day(24)]),].padding(8.0);
    sheets("calendar", Size::new(226.0, 190.0), &view);
    // December 9 is today, so the days after it are faint.
    let tiles: crate::element::Element<Day> =
        col![calendar(day(7), Day::Show).marked([day(1), day(2), day(7), day(9)]).tiles()]
            .padding(8.0);
    sheets("calendar-tiles", Size::new(345.0, 292.0), &tiles);
}

#[test]
fn placeholders_in_their_variants() {
    let sample = || {
        col![
            row![
                avatar(&PersonName::new("Ada", "Lovelace"), None),
                col![
                    text(Text::verbatim("Ada Lovelace")),
                    text(Text::verbatim("A note about engines and analysis")).caption(),
                ],
            ]
            .spacing(8.0),
            swatch(Color::hex("#3FA34D"), Text::verbatim("Work")),
            image(
                ImageSource::held(Image::new(2, 2, vec![255; 16], Alpha::Straight).unwrap()),
                Text::verbatim("A card")
            )
            .width(Length::Fixed(60.0))
            .height(Length::Fixed(30.0)),
        ]
        .spacing(8.0)
    };
    let view: E = col![sample().placeholder_while(true), sample()].padding(8.0).spacing(12.0);
    sheets("placeholder", Size::new(200.0, 270.0), &view);
}

#[test]
fn canvases_in_their_variants() {
    let drawing = canvas::<Cmd>(|painter, view| {
        let size = view.size();
        // The caption sits under the bars, centered, measured before it is
        // drawn so the bars end above it at any text size.
        let caption = view.layout_text("Downloads", &TextStyle::caption(), None);
        let floor = size.height - caption.height() - 2.0;
        let bars = [0.4, 0.8, 0.55, 0.95, 0.3];
        let step = size.width / bars.len() as f64;
        for (index, share) in bars.iter().enumerate() {
            let height = (floor - 20.0) * share;
            let bar = Rect::new(
                Point::new(index as f64 * step + 4.0, floor - height),
                Size::new(step - 8.0, height),
            );
            painter.fill(&bar, view.color(if *share > 0.9 { Token::Accent } else { Token::Muted }));
        }
        let at = Point::new(((size.width - caption.width()) / 2.0).round(), floor + 2.0);
        view.draw_text(painter, &caption, at, view.color(Token::Text));
        painter.stroke(
            &Circle::new(Point::new(size.width - 14.0, 10.0), 8.0),
            view.color(Token::Text),
            &StrokeStyle::new(1.5),
        );
        view.control(
            painter,
            super::look::Look::Chip,
            super::look::LookState::default(),
            Rect::new(Point::new(4.0, 2.0), Size::new(46.0, 14.0)),
        );
    })
    .describe(Text::verbatim("Bars by month; April is highest"))
    .width(Length::Fixed(150.0))
    .height(Length::Fixed(80.0));
    let view: E = col![drawing].padding(8.0);
    sheets("canvas", Size::new(170.0, 100.0), &view);
}

/// Section 22.3's rating widget, as the app's file of the custom widget
/// test holds it.
#[path = "../../tests/custom_widget/rating.rs"]
mod rating;

/// The rating's command, with its value field.
#[derive(Clone, Debug, PartialEq)]
enum Rate {
    Stars(u8),
}

impl crate::command::Commands for Rate {
    fn id(&self) -> &'static str {
        "note.rate"
    }

    fn attributes(&self) -> crate::Attributes {
        crate::Attributes::new()
    }
}

impl crate::command::SetsValue<u8> for Rate {
    fn with_value(self, value: u8) -> Rate {
        Rate::Stars(value)
    }
}

#[test]
fn the_rating_example_in_its_variants() {
    use rating::rating;
    let view: crate::element::Element<Rate> =
        col![rating(0, Rate::Stars), rating(2, Rate::Stars), rating(5, Rate::Stars)]
            .padding(8.0)
            .spacing(8.0);
    sheets("rating", Size::new(110.0, 90.0), &view);
}

#[test]
fn badges_of_words_in_their_variants() {
    use super::{BadgeTone, badge};
    let one = |words: &'static str, tone| badge(Text::verbatim(words)).tone(tone);
    let view: E = col![
        one("today", BadgeTone::Muted),
        one("gold frame", BadgeTone::Highlighted),
        one("solved", BadgeTone::Ok),
        one("almost full", BadgeTone::Warning),
        one("damaged", BadgeTone::Danger),
    ]
    .padding(8.0)
    .spacing(8.0);
    sheets("badge_words", Size::new(130.0, 160.0), &view);
}

#[test]
fn a_shelf_in_its_variants() {
    let app = |name: &str, about: &str| {
        card(col![text(Text::data(name)).heading(), text(Text::data(about))].spacing(4.0))
            .width(Length::Fixed(150.0))
    };
    let cards = [
        app("Paint", "Draw and touch up"),
        app("Spreadsheet", "Numbers and charts"),
        app("Pigment", "A sketchbook"),
        app("Code editor", "For code"),
    ];
    let view: E =
        col![shelf(Text::data("Popular this week"), cards).see_all(Cmd::Save)].padding(10.0);
    sheets("shelf", Size::new(420.0, 160.0), &view);
}

/// The shadow of a card falls on the ground alone, whatever comes after it.
#[test]
fn a_card_casts_no_shadow_on_the_one_beside_it() {
    let one = |words: &'static str| -> E {
        card(text(Text::verbatim(words))).into_element().width(Length::Fixed(80.0))
    };
    let blank = || -> E { text(Text::verbatim("")).into_element().width(Length::Fixed(80.0)) };
    let drawn = |view: E| {
        let variant = (Scheme::Light, 1.0, Direction::LeftToRight);
        panel(&view, Size::new(200.0, 120.0), variant, 1.0, &Threads(1))
    };
    let face = |picture: &Picture| -> Vec<u8> {
        let line = |y: usize| (y * usize::from(picture.width) + 12) * 4;
        (12..30).flat_map(|y| picture.data[line(y)..line(y) + 70 * 4].to_vec()).collect()
    };
    for (pair, alone) in [
        (row![one("One"), one("Two")], row![one("One"), blank()]),
        (col![one("One"), one("Two")], col![one("One"), blank()]),
    ] {
        let pair = drawn(pair.align(Align::Start).padding(8.0));
        let alone = drawn(alone.align(Align::Start).padding(8.0));
        assert_ne!(face(&alone)[..4], [255; 4], "a card has a color of its own");
        assert_eq!(face(&pair), face(&alone));
    }
}
