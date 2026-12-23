// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A text field beside a still drawing of many shapes: what typing costs
//! next to a canvas that has no reason to paint again.

use dukui::CanvasCx;
use dukui::layout::{Circle, Point, Rect, Size};
use dukui::prelude::*;
use dukui::render::Painter;
use dukui::style::Token;

/// The window's size.
const SIZE: (f64, f64) = (800.0, 600.0);

/// The shapes across and down the drawing, 2,000 in all.
const ACROSS: u16 = 40;
const DOWN: u16 = 50;

/// The room each shape has, in logical pixels.
const CELL: f64 = 10.0;

/// The app, with the ID `id`.
pub fn app(id: &str) -> App {
    App::new(id).window(|| Window::new(Beside::default()).size(SIZE.0, SIZE.1))
}

/// The field's text; the drawing has no state.
#[derive(Default)]
pub struct Beside {
    text: String,
}

/// What a person can do beside the drawing.
#[derive(Commands)]
pub enum CanvasCommand {
    /// Changes the text of the field.
    Text(String),
}

impl Component for Beside {
    type Command = CanvasCommand;

    fn view(&self) -> Element<CanvasCommand> {
        row![
            canvas(draw)
                .describe(t!("canvas-drawing"))
                .redraw_when(&())
                .width(Length::Fixed(f64::from(ACROSS) * CELL))
                .height(Length::Fixed(f64::from(DOWN) * CELL)),
            text_field(&self.text, CanvasCommand::Text).accessible_name(t!("canvas-field")),
        ]
        .padding(Space::Margin)
    }

    fn run(&mut self, command: CanvasCommand, _cx: &mut Cx<Self>) {
        match command {
            CanvasCommand::Text(text) => self.text = text,
        }
    }
}

/// A shape of the drawing.
enum Shape {
    Square(Rect),
    Dot(Circle),
}

/// The drawing's shapes: squares and dots in turn, row by row.
fn shapes() -> impl Iterator<Item = Shape> {
    (0..DOWN).flat_map(|row| (0..ACROSS).map(move |column| shape(column, row)))
}

fn shape(column: u16, row: u16) -> Shape {
    let corner = Point::new(f64::from(column) * CELL, f64::from(row) * CELL);
    let inner = CELL - 2.0;
    if (column + row).is_multiple_of(2) {
        Shape::Square(Rect::new(corner, Size::new(inner, inner)))
    } else {
        let center = Point::new(corner.x + inner / 2.0, corner.y + inner / 2.0);
        Shape::Dot(Circle::new(center, inner / 2.0))
    }
}

fn draw(painter: &mut Painter<'_>, canvas: &CanvasCx<'_, '_>) {
    let (square, dot) = (canvas.color(Token::Accent), canvas.color(Token::Muted));
    for shape in shapes() {
        match shape {
            Shape::Square(rect) => painter.fill(&rect, square),
            Shape::Dot(circle) => painter.fill(&circle, dot),
        }
    }
}

#[cfg(test)]
mod tests {
    use dukui::testing::{Role, TestApp};

    use super::*;

    #[test]
    fn the_drawing_has_two_thousand_shapes() {
        assert_eq!(shapes().count(), 2_000);
    }

    #[test]
    fn the_field_beside_the_drawing_takes_typing() {
        let mut app = TestApp::new(app("org.dukovo.speed.canvas"));
        app.expect(Role::Image, "A still drawing");
        app.click(Role::TextField, "Text");
        app.type_text("note");
        assert_eq!(app.find(Role::TextField, "Text").value(), "note");
    }
}
