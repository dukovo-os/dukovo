// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Drawing page.

use dukui::CanvasCx;
use dukui::layout::{Circle, Line, Point, Rect, Size};
use dukui::prelude::*;
use dukui::render::{Painter, StrokeStyle};
use dukui::style::{Gradient, Token};

use crate::pages::rating::rating;

use super::{beside, shown};

pub struct Drawing {
    stars: u8,
}

impl Default for Drawing {
    fn default() -> Drawing {
        Drawing { stars: 4 }
    }
}

#[derive(Commands)]
pub enum DrawingCommand {
    /// Rates with stars.
    Stars(u8),
    /// Shows an unavailable rating.
    Locked(u8),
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
        ]
    }

    fn run(&mut self, command: DrawingCommand, _cx: &mut Cx<Drawing>) {
        match command {
            DrawingCommand::Stars(stars) => self.stars = stars,
            DrawingCommand::Locked(_) => {}
        }
    }

    fn command_state(&self, command: &DrawingCommand) -> CommandState {
        match command {
            DrawingCommand::Locked(_) => CommandState::unavailable(t!("unavailable-reason")),
            _ => CommandState::available(),
        }
    }
}
