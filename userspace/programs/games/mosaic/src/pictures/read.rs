// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The reader of a picture's file. Its limits are far above what a picture
//! needs, so that a file somebody edited can't make the game slow.

use std::fmt;

/// The most bytes, shapes and numbers of one shape.
const MOST_BYTES: usize = 16 * 1024;
const MOST_SHAPES: usize = 200;
const MOST_NUMBERS: usize = 128;
/// Places lie this far from 0 at most.
const FARTHEST: i32 = 4000;

/// A color and how much of what it covers it hides, out of 255.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Paint {
    pub(super) color: [u8; 3],
    pub(super) cover: u8,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Shape {
    /// Downward from each height's color to the next.
    Sky(Vec<(i32, [u8; 3])>),
    Rect(Paint, [i32; 4]),
    Disc(Paint, [i32; 3]),
    Oval(Paint, [i32; 4]),
    Poly(Paint, Vec<(i32, i32)>),
    Line(Paint, i32, Vec<(i32, i32)>),
}

/// A picture read from its file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    /// Its name, in English.
    pub name: String,
    pub(super) shapes: Vec<Shape>,
}

/// What is wrong with a picture's file, and where.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PictureError {
    /// The line, from 1.
    pub line: usize,
    /// The column, from 1.
    pub column: usize,
    /// What is wrong there.
    pub what: &'static str,
}

impl fmt::Display for PictureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}, column {}: {}", self.line, self.column, self.what)
    }
}

impl std::error::Error for PictureError {}

/// The words of a line, each with the column it begins at.
struct Words<'a> {
    line: usize,
    end: usize,
    words: std::vec::IntoIter<(usize, &'a str)>,
}

impl<'a> Words<'a> {
    fn of(line: usize, text: &'a str) -> Words<'a> {
        let mut words = Vec::new();
        let mut column = 1;
        for word in text.split(' ') {
            if !word.is_empty() {
                words.push((column, word));
            }
            column += word.chars().count() + 1;
        }
        Words { line, end: text.chars().count() + 1, words: words.into_iter() }
    }

    fn error(&self, column: usize, what: &'static str) -> PictureError {
        PictureError { line: self.line, column, what }
    }

    fn next(&mut self, what: &'static str) -> Result<(usize, &'a str), PictureError> {
        self.words.next().ok_or(self.error(self.end, what))
    }

    fn more(&self) -> bool {
        self.words.len() > 0
    }

    fn number(&mut self) -> Result<i32, PictureError> {
        self.placed().map(|(_, number)| number)
    }

    /// The next number and the column it begins at.
    fn placed(&mut self) -> Result<(usize, i32), PictureError> {
        let (column, word) = self.next("a number is missing")?;
        word.parse()
            .ok()
            .filter(|number: &i32| number.unsigned_abs() <= FARTHEST.unsigned_abs())
            .map(|number| (column, number))
            .ok_or(self.error(column, "a whole number from -4000 to 4000"))
    }

    fn numbers<const N: usize>(&mut self) -> Result<[i32; N], PictureError> {
        let mut numbers = [0; N];
        for number in &mut numbers {
            *number = self.number()?;
        }
        Ok(numbers)
    }

    /// Pairs of numbers to the line's end, at least `fewest`.
    fn places(&mut self, fewest: usize) -> Result<Vec<(i32, i32)>, PictureError> {
        let mut places = Vec::new();
        while self.more() || places.len() < fewest {
            if places.len() * 2 >= MOST_NUMBERS {
                return Err(self.error(self.end, "a shape has too many places"));
            }
            places.push((self.number()?, self.number()?));
        }
        Ok(places)
    }

    fn paint(&mut self) -> Result<Paint, PictureError> {
        let (column, word) = self.next("a color is missing")?;
        let bad = self.error(column, "a color is `#rrggbb` or `#rrggbbaa`");
        let digits = word.strip_prefix('#').ok_or(bad)?;
        if !matches!(digits.len(), 6 | 8) || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(bad);
        }
        let byte = |at: usize| u8::from_str_radix(&digits[at..at + 2], 16).map_err(|_| bad);
        let cover = if digits.len() == 8 { byte(6)? } else { 255 };
        Ok(Paint { color: [byte(0)?, byte(2)?, byte(4)?], cover })
    }

    fn shape(&mut self) -> Result<Shape, PictureError> {
        let (column, verb) = self.next("a shape is missing")?;
        let shape = match verb {
            "sky" => {
                let mut stops: Vec<(i32, [u8; 3])> = Vec::new();
                while self.more() || stops.len() < 2 {
                    if stops.len() >= MOST_NUMBERS {
                        return Err(self.error(self.end, "a sky has too many colors"));
                    }
                    let (at, height) = self.placed()?;
                    if stops.last().is_some_and(|&(above, _)| height <= above) {
                        return Err(self.error(at, "a sky's heights go downward"));
                    }
                    stops.push((height, self.paint()?.color));
                }
                Shape::Sky(stops)
            }
            "rect" => Shape::Rect(self.paint()?, self.numbers()?),
            "disc" => Shape::Disc(self.paint()?, self.numbers()?),
            "oval" => Shape::Oval(self.paint()?, self.numbers()?),
            "poly" => Shape::Poly(self.paint()?, self.places(3)?),
            "line" => Shape::Line(self.paint()?, self.number()?, self.places(2)?),
            _ => return Err(self.error(column, "no such shape")),
        };
        if self.more() {
            let (column, _) = self.next("")?;
            return Err(self.error(column, "the shape has a number too many"));
        }
        Ok(shape)
    }
}

/// Reads a picture's text.
///
/// # Errors
///
/// What is wrong, with its line and column.
pub fn read(text: &str) -> Result<Picture, PictureError> {
    let error = |line, what| PictureError { line, column: 1, what };
    if text.len() > MOST_BYTES {
        return Err(error(1, "a picture's file holds 16 KiB at most"));
    }
    let mut lines = text
        .lines()
        .enumerate()
        .map(|(at, line)| (at + 1, line.trim_end()))
        .filter(|(_, line)| !line.is_empty() && !line.starts_with('#'));
    let end = text.lines().count() + 1;
    let name = lines
        .next()
        .and_then(|(_, line)| line.strip_prefix("name: "))
        .ok_or(error(1, "the first line is `name: ` and the picture's name"))?;
    let mut shapes = Vec::new();
    for (number, line) in lines {
        if shapes.len() >= MOST_SHAPES {
            return Err(error(number, "a picture has 200 shapes at most"));
        }
        shapes.push(Words::of(number, line).shape()?);
    }
    if shapes.is_empty() {
        return Err(error(end, "the picture has no shape"));
    }
    Ok(Picture { name: name.to_owned(), shapes })
}
