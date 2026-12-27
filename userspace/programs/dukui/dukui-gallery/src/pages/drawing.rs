// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Drawing page.

use dukui::CanvasCx;
use dukui::layout::{Circle, Line, Point, Rect, Size};
use dukui::prelude::*;
use dukui::render::{Painter, StrokeStyle};
use dukui::style::{Corner, Gradient, Outline, Scheme, Token};
use dukui::widget::PenGesture;

use crate::code::LookCommand;

use crate::pages::rating::rating;

use super::scenery::hills;
use super::{beside, shown};

/// How high the picture of a night is.
const NIGHT: f64 = 210.0;
/// How large the picture to cut is.
const TO_CUT: Size = Size::new(288.0, 180.0);

pub struct Drawing {
    stars: u8,
    picture: Image,
    keep: Rect,
    /// The stops on the map.
    stops: Vec<Point>,
}

impl Default for Drawing {
    fn default() -> Drawing {
        let keep = Rect::new(Point::new(60.0, 30.0), Size::new(160.0, 110.0));
        let stops = [(40.0, 70.0), (130.0, 30.0), (220.0, 60.0)];
        let stops = stops.map(|(x, y)| Point::new(x, y)).to_vec();
        Drawing { stars: 4, picture: hills(1), keep, stops }
    }
}

#[derive(Commands)]
#[commands(uses(LookCommand))]
pub enum DrawingCommand {
    /// Rates with stars.
    Stars(u8),
    /// Takes the stars away.
    Clear,
    /// Shows an unavailable rating.
    Locked(u8),
    /// Sets the part of the picture to keep.
    Keep(Rect),
    /// Puts a stop on the map.
    #[command(internal)]
    Stop(Point),
    /// Takes the last stop off the map.
    #[command(internal)]
    Back,
}

/// Notes written on each of five days, as bars, with the best day marked.
fn chart(painter: &mut Painter<'_>, canvas: &CanvasCx<'_, '_>) {
    const NOTES: [u8; 5] = [3, 5, 2, 8, 6];
    let size = canvas.size();
    let (accent, muted) = (canvas.color(Token::Accent), canvas.color(Token::Muted));
    let base = size.height - 4.0;
    let fill = Gradient::linear(
        Point::new(0.0, 0.0),
        Point::new(0.0, base),
        [(0.0, accent), (1.0, muted)],
    );
    for (day, notes) in (0u8..).zip(NOTES) {
        let left = 8.0 + f64::from(day) * 44.0;
        let height = f64::from(notes) * 12.0;
        let bar = Rect::new(Point::new(left, base - height), Size::new(28.0, height));
        painter.fill(&bar, fill.clone());
    }
    painter.stroke(
        &Line::new(Point::new(0.0, base), Point::new(228.0, base)),
        muted,
        &StrokeStyle::new(1.0),
    );
    painter.fill(&Circle::new(Point::new(154.0, base - 108.0), 5.0), accent);
    canvas.text(
        painter,
        "Notes this week",
        &TextStyle::body(),
        Point::new(240.0, 8.0),
        canvas.color(Token::Text),
    );
}

/// A night over a hill, dark in the light scheme too.
fn night(painter: &mut Painter<'_>, canvas: &CanvasCx<'_, '_>) {
    let size = canvas.size();
    let sky = Rect::new(Point::new(0.0, 0.0), size);
    if canvas.high_contrast() {
        painter.fill(&sky, canvas.color(Token::Background));
        return;
    }
    let (top, foot) = (Color::rgb8(0x0A, 0x10, 0x2C), Color::rgb8(0x3C, 0x2C, 0x60));
    let stops = [(0.0, top), (1.0, foot)];
    let dusk = Gradient::linear(Point::new(0.0, 0.0), Point::new(0.0, size.height), stops);
    painter.fill(&sky, dusk);
    let moon = Circle::new(Point::new(size.width - 60.0, 44.0), 18.0);
    painter.fill(&moon, Color::rgb8(0xF4, 0xEC, 0xD0));
    let hill = Circle::new(Point::new(size.width * 0.7, size.height + 560.0), 620.0);
    painter.fill(&hill, Color::rgb8(0x0C, 0x14, 0x22));
}

impl Drawing {
    /// What stands on the night, in the dark scheme as the night is.
    fn over_the_night(&self) -> Element<DrawingCommand> {
        let rated = row![
            meter(f64::from(self.stars), 0.0..=5.0).accessible_name(t!("drawing-rated")),
            button(DrawingCommand::Clear),
        ];
        let words = col![
            text(t!("drawing-night")).title(),
            text(t!("drawing-night-about")),
            card(rated.align(Align::Center)).over_scene(),
        ];
        stack![canvas(night), words.padding(16.0)]
            .height(Length::Fixed(NIGHT))
            .clip(Outline::Rounded(Corner::Balloon))
            .scheme(Scheme::Dark)
    }
}

impl Drawing {
    /// A map on which a double tap puts a stop, and a squeeze of the pen
    /// takes the last one away.
    fn map(&self) -> Element<DrawingCommand> {
        let stops = self.stops.clone();
        canvas(move |painter, canvas| {
            painter
                .fill(&Rect::new(Point::new(0.0, 0.0), canvas.size()), canvas.color(Token::Sunken));
            for stop in &stops {
                painter.fill(&Circle::new(*stop, 6.0), canvas.color(Token::Accent));
            }
        })
        .on_gesture(double_tap_at(DrawingCommand::Stop))
        .on_gesture(pen_gesture(|gesture| {
            (gesture == PenGesture::Squeeze).then_some(DrawingCommand::Back)
        }))
        .describe(t!("drawing-map", stops = self.stops.len()))
        .redraw_when(&self.stops.len())
        .height(Length::Fixed(100.0))
    }

    /// A picture with the frame that says which part of it to keep.
    fn to_cut(&self) -> Element<DrawingCommand> {
        let picture = image(ImageSource::held(self.picture.clone()), t!("containers-hills"));
        stack![picture, crop_frame(self.keep, DrawingCommand::Keep)]
            .width(Length::Fixed(TO_CUT.width))
            .height(Length::Fixed(TO_CUT.height))
    }
}

impl Component for Drawing {
    type Command = DrawingCommand;

    fn view(&self) -> Element<DrawingCommand> {
        col![
            shown(
                t!("caption-canvas"),
                canvas(chart).describe(t!("drawing-chart")).height(Length::Fixed(140.0)),
            ),
            beside(
                t!("caption-rating"),
                rating(self.stars, DrawingCommand::Stars),
                rating(3, DrawingCommand::Locked),
            ),
            shown(t!("caption-map"), self.map()),
            shown(t!("caption-crop"), self.to_cut()),
            shown(t!("caption-dark-part"), self.over_the_night()),
        ]
    }

    fn run(&mut self, command: DrawingCommand, _cx: &mut Cx<Drawing>) {
        match command {
            DrawingCommand::Stars(stars) => self.stars = stars,
            DrawingCommand::Clear => self.stars = 0,
            DrawingCommand::Locked(_) => {}
            DrawingCommand::Keep(part) => self.keep = part,
            DrawingCommand::Stop(at) => self.stops.push(at),
            DrawingCommand::Back => _ = self.stops.pop(),
        }
    }

    fn command_state(&self, command: &DrawingCommand) -> CommandState {
        match command {
            DrawingCommand::Locked(_) => CommandState::unavailable(t!("unavailable-reason")),
            _ => CommandState::available(),
        }
    }
}
