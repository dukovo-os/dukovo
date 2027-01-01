// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The deck's shapes, read from `deck.txt`: the four marks and the three
//! figures. The file says how it is written.

use std::sync::LazyLock;

use dukui::layout::{Path, Point};
use dukui::render::{Painter, StrokeStyle};
use dukui::style::Color;

use super::look::FigureColors;
use crate::rules::{KING, Suit};

/// The shapes of one mark or figure, the lowest first.
#[derive(Debug, Default)]
pub(crate) struct Drawing(Vec<Shape>);

#[derive(Debug)]
struct Shape {
    path: Path,
    fill: Option<Paint>,
    line: Option<(Paint, f64)>,
}

/// What a shape is painted with.
#[derive(Clone, Copy, Debug)]
struct Paint {
    role: Role,
    /// How far it is mixed with white, or below zero with black.
    toward: f32,
    opacity: f32,
}

#[derive(Clone, Copy, Debug)]
enum Role {
    /// The suit's ink.
    Ink,
    /// The lines between a figure's panes.
    Lead,
    White,
    /// A mouth.
    Blush,
    /// One of a figure's own colors, by its place among them.
    Dress(usize),
}

#[derive(Debug)]
struct Shapes {
    marks: [Drawing; 4],
    /// King, queen and jack.
    figures: [Drawing; 3],
}

static SHAPES: LazyLock<Shapes> =
    LazyLock::new(|| read(include_str!("../../deck.txt")).expect("the tests read deck.txt"));

const LEAD: Color = Color::rgb8(0x23, 0x1A, 0x12);
const BLUSH: Color = Color::rgb8(0x9A, 0x2B, 0x2B);

/// The mark of `suit`, in a box of 100 by 100 around its middle.
pub(crate) fn mark(suit: Suit) -> &'static Drawing {
    let [spades, hearts, diamonds, clubs] = &SHAPES.marks;
    match suit {
        Suit::Spades => spades,
        Suit::Hearts => hearts,
        Suit::Diamonds => diamonds,
        Suit::Clubs => clubs,
    }
}

/// The upper half of the figure of `rank`, in its pane's box around its
/// middle; none for a rank without one.
pub(crate) fn figure(rank: u8) -> Option<&'static Drawing> {
    SHAPES.figures.get(usize::from(KING.checked_sub(rank)?))
}

impl Drawing {
    /// Draws it around the origin in its own units. A line is at least
    /// `thinnest` units wide, so that it shows on a small card.
    pub(crate) fn draw(
        &self,
        painter: &mut Painter<'_>,
        ink: Color,
        dress: &FigureColors,
        thinnest: f64,
    ) {
        for shape in &self.0 {
            if let Some(paint) = shape.fill {
                painter.fill(&shape.path, paint.color(ink, dress));
            }
            if let Some((paint, width)) = shape.line {
                let style = StrokeStyle::new(width.max(thinnest));
                painter.stroke(&shape.path, paint.color(ink, dress), &style);
            }
        }
    }
}

impl Paint {
    fn color(self, ink: Color, dress: &FigureColors) -> Color {
        let color = match self.role {
            Role::Ink => ink,
            Role::Lead => LEAD,
            Role::White => Color::rgb8(255, 255, 255),
            Role::Blush => BLUSH,
            Role::Dress(place) => dress[place],
        };
        let end = if self.toward < 0.0 { 0 } else { 255 };
        Color::mix(color, Color::rgb8(end, end, end), self.toward.abs())
            .with_alpha(self.opacity * color.alpha())
    }
}

fn read(text: &str) -> Result<Shapes, String> {
    let mut found: Vec<(String, Drawing)> = Vec::new();
    for (number, line) in text.lines().enumerate() {
        let line = line.split('#').next().unwrap_or_default().trim();
        let Some((word, rest)) = line.split_once(' ') else { continue };
        let read = match word {
            "mark" | "figure" => {
                found.push((rest.to_owned(), Drawing::default()));
                continue;
            }
            _ => shape(word, rest),
        };
        let shape = read.map_err(|what| format!("line {}: {what}", number + 1))?;
        let (_, drawing) = found.last_mut().ok_or("a shape before the first name")?;
        drawing.0.push(shape);
    }
    let mut take = |name: &str| {
        let at = found.iter().position(|(had, _)| had == name);
        at.map(|at| found.swap_remove(at).1).ok_or(format!("no {name}"))
    };
    let shapes = Shapes {
        marks: [take("spades")?, take("hearts")?, take("diamonds")?, take("clubs")?],
        figures: [take("king")?, take("queen")?, take("jack")?],
    };
    match found.first() {
        Some((name, _)) => Err(format!("{name} is no part of the deck")),
        None => Ok(shapes),
    }
}

fn shape(word: &str, rest: &str) -> Result<Shape, String> {
    let mut words = rest.split_whitespace();
    let color = paint(words.next().ok_or("no paint")?)?;
    let mut width = || words.next().and_then(|width| width.parse().ok()).ok_or("no width");
    let (fill, line) = match word {
        "fill" => (Some(color), None),
        "pane" => (Some(color), Some((paint("lead")?, width()?))),
        "line" => (None, Some((color, width()?))),
        _ => return Err(format!("{word} is no kind of shape")),
    };
    Ok(Shape { path: path(words)?, fill, line })
}

fn paint(text: &str) -> Result<Paint, String> {
    let share = |text: &str| -> Result<f32, String> {
        let hundredths: u8 = text.parse().map_err(|_| format!("{text} is no share"))?;
        Ok(f32::from(hundredths) / 100.0)
    };
    let (text, opacity) = match text.split_once('@') {
        Some((text, opacity)) => (text, share(opacity)?),
        None => (text, 1.0),
    };
    let (name, toward) = match text.find(['+', '-']) {
        Some(at) => {
            let toward = share(&text[at + 1..])?;
            (&text[..at], if text[at..].starts_with('-') { -toward } else { toward })
        }
        None => (text, 0.0),
    };
    let role = match name {
        "ink" => Role::Ink,
        "lead" => Role::Lead,
        "white" => Role::White,
        "blush" => Role::Blush,
        "robe" => Role::Dress(0),
        "lining" => Role::Dress(1),
        "gold" => Role::Dress(2),
        "skin" => Role::Dress(3),
        "hair" => Role::Dress(4),
        _ => return Err(format!("{name} is no paint")),
    };
    Ok(Paint { role, toward, opacity })
}

fn path<'a>(mut words: impl Iterator<Item = &'a str>) -> Result<Path, String> {
    let mut path = Path::new();
    while let Some(command) = words.next() {
        let mut point = || {
            let mut number = || words.next().and_then(|word| word.parse().ok()).ok_or("no number");
            Ok::<Point, String>(Point::new(number()?, number()?))
        };
        match command {
            "M" => path.move_to(point()?),
            "L" => path.line_to(point()?),
            "Q" => path.quad_to(point()?, point()?),
            "C" => path.cubic_to(point()?, point()?, point()?),
            "Z" => path.close(),
            "O" => ellipse(&mut path, point()?, point()?),
            _ => return Err(format!("{command} is no part of a path")),
        }
    }
    Ok(path)
}

fn ellipse(path: &mut Path, center: Point, radii: Point) {
    let radii = radii - Point::default();
    let side = |by: f64| Point::new(center.x + by * radii.x, center.y);
    path.move_to(side(-1.0));
    path.arc_to(radii, 0.0, false, true, side(1.0));
    path.arc_to(radii, 0.0, false, true, side(-1.0));
    path.close();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_has_every_mark_and_figure() {
        let shapes = read(include_str!("../../deck.txt")).expect("deck.txt is whole");
        assert!(shapes.marks.iter().all(|mark| !mark.0.is_empty()));
        assert!(shapes.figures.iter().all(|figure| figure.0.len() > 20));
    }

    #[test]
    fn a_line_that_cannot_be_read_is_named() {
        for (text, says) in [
            ("mark spades\nfill inkk M 0 0", "line 2: inkk is no paint"),
            ("mark spades\nfill ink M 0", "line 2: no number"),
            ("mark spades\nfill ink X 0 0", "line 2: X is no part of a path"),
            ("mark spades\npane ink", "line 2: no width"),
            ("mark spades\nblob ink M 0 0", "line 2: blob is no kind of shape"),
            ("mark spades\nfill ink+x M 0 0", "line 2: x is no share"),
            ("mark spades\nfill ink M 0 0", "no hearts"),
        ] {
            assert_eq!(read(text).map(|_| ()), Err(says.to_owned()), "{text}");
        }
    }

    #[test]
    fn only_king_queen_and_jack_have_a_figure() {
        let with: Vec<u8> = (1..=KING).filter(|rank| figure(*rank).is_some()).collect();
        assert_eq!(with, [11, 12, 13]);
    }
}
