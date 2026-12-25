//! The clock's face, drawn: the hour marks, the three hands, and around them
//! a dot for each minute the timer has left. Every color is a token of the
//! desktop's, so the face follows its scheme and its contrast.

use dukui::CanvasCx;
use dukui::prelude::*;
use dukui::render::StrokeStyle;

/// What the face shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Face {
    pub time: Time,
    /// The minutes the timer has left, each begun minute counted.
    pub minutes_left: u64,
}

/// The point at `turn` of a whole turn clockwise from twelve, `radius` from
/// `center`.
fn at(center: Point, turn: f64, radius: f64) -> Point {
    let angle = turn * std::f64::consts::TAU;
    Point::new(
        center.x + radius * angle.sin(),
        center.y - radius * angle.cos(),
    )
}

pub fn draw(face: Face, painter: &mut Painter<'_>, canvas: &CanvasCx<'_, '_>) {
    let size = canvas.size();
    let center = Point::new(size.width / 2.0, size.height / 2.0);
    let radius = size.width.min(size.height) / 2.0 - 6.0;
    let text = canvas.color(Token::Text);
    let muted = canvas.color(Token::Muted);
    let accent = canvas.color(Token::Accent);
    painter.stroke(&Circle::new(center, radius), muted, &StrokeStyle::new(2.0));
    for hour in 0..12 {
        let turn = f64::from(hour) / 12.0;
        let mark = Line::new(
            at(center, turn, radius * 0.86),
            at(center, turn, radius * 0.94),
        );
        painter.stroke(&mark, muted, &StrokeStyle::new(2.0));
    }
    for minute in 0..face.minutes_left.min(60) {
        // The count of a minute is below 60, so it is exact as an `f64`.
        let turn = minute as f64 / 60.0;
        painter.fill(&Circle::new(at(center, turn, radius * 0.76), 3.0), accent);
    }
    let seconds = f64::from(face.time.second());
    let minutes = f64::from(face.time.minute()) + seconds / 60.0;
    let hours = f64::from(face.time.hour() % 12) + minutes / 60.0;
    for (turn, length, width, color) in [
        (hours / 12.0, 0.5, 5.0, text),
        (minutes / 60.0, 0.68, 3.0, text),
        (seconds / 60.0, 0.72, 1.0, accent),
    ] {
        let hand = Line::new(center, at(center, turn, radius * length));
        painter.stroke(&hand, color, &StrokeStyle::new(width));
    }
}
