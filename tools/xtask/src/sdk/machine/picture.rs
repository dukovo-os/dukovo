// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The wallpaper of the SDK's test machine, drawn from
//! `image/sdk/test-machine.svg` at the size the machine's screen starts in.
//!
//! The line along its top names the SDK's number, so its words are not in
//! the drawing: they go in as outlines of Noto Sans, the desktop's font,
//! since the drawing's own reader draws no text. The font is the tree's
//! file of its ASCII characters.

use std::fmt::Write as _;

use resvg::tiny_skia::{Pixmap, Transform};
use resvg::usvg::{ImageHrefResolver, Options, Tree};
use swash::FontRef;
use swash::scale::ScaleContext;
use swash::zeno::{Command, PathData as _};

use crate::{Context, Ctx, Error, Result};

/// The drawing, and the font of its line.
const DRAWING: &str = "image/sdk/test-machine.svg";
const FONT: &str = "userspace/programs/dukui/dukui-render/testdata/NotoSans-Ascii.ttf";

/// The size of the picture: the screen `dukovo` gives the machine.
const SIZE: (u16, u16) = (1600, 1000);

/// What the drawing leaves open: how far right the wrench is, and the
/// outlines of the words.
const WRENCH: &str = "@WRENCH@";
const WORDS: &str = "@WORDS@";

/// The size of the line's letters and where they stand, and how wide the
/// wrench and the gap behind it are.
const LETTERS: f32 = 13.0;
const BASELINE: f32 = 19.0;
const BEFORE: f32 = 16.0 + 8.0;

/// The line of the machine of SDK `number`.
pub fn line(number: &str) -> String {
    format!("Test machine, SDK {number}. Do not keep anything here.")
}

/// The wallpaper that says `line`, a PNG.
///
/// # Errors
///
/// If the drawing or the font cannot be read, or the font lacks a
/// character of the line.
pub fn draw(ctx: &Ctx, line: &str) -> Result<Vec<u8>> {
    let read =
        |path: &str| std::fs::read(ctx.root.join(path)).context(|| format!("reading {path}"));
    let drawing =
        String::from_utf8(read(DRAWING)?).map_err(|why| Error::new(format!("{DRAWING}: {why}")))?;
    picture(&drawing, &read(FONT)?, line)?
        .encode_png()
        .map_err(|why| Error::new(format!("writing the wallpaper: {why}")))
}

/// `drawing` with the wrench and `line` in the middle of its top.
fn picture(drawing: &str, font: &[u8], line: &str) -> Result<Pixmap> {
    let (width, height) = SIZE;
    let words = width_of(font, line)?;
    let left = ((f32::from(width) - BEFORE - words) / 2.0).round();
    let filled = drawing
        .replace(WRENCH, &left.to_string())
        .replace(WORDS, &outlines(font, line, left + BEFORE)?);
    // Nothing outside the drawing's own text is read.
    let options = Options {
        image_href_resolver: ImageHrefResolver {
            resolve_data: Box::new(|_, _, _| None),
            resolve_string: Box::new(|_, _| None),
        },
        ..Options::default()
    };
    let tree =
        Tree::from_str(&filled, &options).map_err(|why| Error::new(format!("{DRAWING}: {why}")))?;
    let mut picture = Pixmap::new(width.into(), height.into())
        .ok_or_else(|| Error::new(format!("no picture {width} by {height}")))?;
    resvg::render(&tree, Transform::identity(), &mut picture.as_mut());
    Ok(picture)
}

/// Reads the font.
fn font(data: &[u8]) -> Result<FontRef<'_>> {
    FontRef::from_index(data, 0).ok_or_else(|| Error::new(format!("{FONT} is not a font")))
}

/// How wide `line` is, in pixels.
fn width_of(data: &[u8], line: &str) -> Result<f32> {
    let font = font(data)?;
    let (glyphs, letters) = (font.glyph_metrics(&[]).scale(LETTERS), font.charmap());
    Ok(line.chars().map(|letter| glyphs.advance_width(letters.map(letter))).sum())
}

/// The path of the letters of `line`, the first one's origin `left` pixels
/// from the picture's edge, as an SVG's `d` has it.
fn outlines(data: &[u8], line: &str, left: f32) -> Result<String> {
    let font = font(data)?;
    let (glyphs, letters) = (font.glyph_metrics(&[]).scale(LETTERS), font.charmap());
    let mut context = ScaleContext::new();
    let mut scaler = context.builder(font).size(LETTERS).build();
    let (mut path, mut x) = (String::new(), left);
    for letter in line.chars() {
        let glyph = letters.map(letter);
        if glyph == 0 {
            return Err(Error::new(format!("{FONT} lacks {letter:?} of \"{line}\"")));
        }
        if let Some(outline) = scaler.scale_outline(glyph) {
            for command in outline.path().commands() {
                push(&mut path, command, x);
            }
        }
        x += glyphs.advance_width(glyph);
    }
    Ok(path)
}

/// Adds `command` of a letter at `x` to `path`. A font counts up from the
/// baseline and a drawing down from its top.
fn push(path: &mut String, command: Command, x: f32) {
    let (name, points) = match command {
        Command::MoveTo(to) => ("M", vec![to]),
        Command::LineTo(to) => ("L", vec![to]),
        Command::QuadTo(by, to) => ("Q", vec![by, to]),
        Command::CurveTo(first, second, to) => ("C", vec![first, second, to]),
        Command::Close => ("Z", Vec::new()),
    };
    path.push_str(name);
    for point in points {
        // Writing to a String does not fail.
        let _ = write!(path, "{:.2} {:.2} ", x + point.x, BASELINE - point.y);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tree's drawing and font.
    fn files() -> (String, Vec<u8>) {
        let top = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        (
            std::fs::read_to_string(top.join(DRAWING)).unwrap(),
            std::fs::read(top.join(FONT)).unwrap(),
        )
    }

    #[test]
    fn the_wallpaper_says_what_the_machine_is_in_the_middle_of_its_top() {
        let (drawing, font) = files();
        let said = picture(&drawing, &font, &line("1.0")).unwrap();
        let silent = picture(&drawing, &font, " ").unwrap();
        // The columns of the top 30 pixels where the two differ: the
        // letters, and the wrench, which stands elsewhere without them.
        let differs = |x: u32| (0..30).any(|y| said.pixel(x, y) != silent.pixel(x, y));
        let first = (0..1600).find(|&x| differs(x)).unwrap();
        let last = (0..1600).rev().find(|&x| differs(x)).unwrap();
        assert!((first + last).abs_diff(1600) < 8, "{first} to {last} is not in the middle");
        assert!((250..450).contains(&(last - first)), "{first} to {last}");
        for y in 30..1000 {
            for x in 0..1600 {
                assert_eq!(said.pixel(x, y), silent.pixel(x, y), "the line reaches {x}, {y}");
            }
        }
    }

    #[test]
    fn a_line_the_font_cannot_write_is_refused() {
        let (drawing, font) = files();
        let why = picture(&drawing, &font, "SDK \u{2603}").unwrap_err().to_string();
        assert!(why.contains("lacks"), "{why}");
    }
}
