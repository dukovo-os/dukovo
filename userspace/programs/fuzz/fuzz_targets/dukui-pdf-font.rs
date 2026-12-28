// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A page of text saved as a PDF in a font that anyone may have made: the
//! number of the first glyph, where the font's first two axes stand, and
//! the bytes of the font. The file is written whichever font it is, with
//! the glyphs that can be read from it, or DukUI says why not, also where
//! krilla panics: only a panic that nothing catches fails the run. `ob test
//! fuzz` runs it under a cap on any one allocation, so room made for what a
//! font claims fails the run.

#![forbid(unsafe_code)]
#![no_main]

use std::panic;
use std::sync::Arc;

use dukui_pdf::{About, Document, Page, Placed, SCALE};
use dukui_render::color::Color;
use dukui_render::geometry::{Point, Rect, Size};
use dukui_render::glyph::{Antialias, Font, Glyph, GlyphRun};
use dukui_render::painter::Painter;
use dukui_render::scene::Scene;
use libfuzzer_sys::fuzz_target;

/// A small page, in points.
const PAGE: Size = Size::new(200.0, 100.0);

/// The letters that the glyphs stand for.
const LETTERS: &str = "abcdefgh";

fuzz_target!(init: {
    // libFuzzer's hook ends the run for a panic that is caught, too. Rust's
    // own only says it.
    drop(panic::take_hook());
}, |data: &[u8]| {
    let Some((&[first, more, weight, width], file)) = data.split_first_chunk() else { return };
    let Ok(font) = Font::new(Arc::new(file.to_vec()), 0) else { return };
    let first = u32::from(u16::from_le_bytes([first, more]));
    let glyphs = (0..8).map(|at| Glyph { id: first + at, x: 10.0 * at as f32, y: 0.0 }).collect();
    let coords = [weight, width].map(|coord| i16::from(coord as i8) << 7);
    let of: Vec<_> = (0..LETTERS.len()).map(|at| at..at + 1).collect();
    let run =
        GlyphRun::new(font, 13.0, glyphs).with_coords(coords).standing_for(LETTERS.into(), of);

    let mut scene = Scene::for_paper(SCALE);
    let mut painter = Painter::new(&mut scene, Rect::new(Point::new(0.0, 0.0), PAGE));
    painter.glyphs(&run, Color::rgb8(0, 0, 0), Antialias::Gray);
    drop(painter);
    let placed = Placed { scene: &scene, size: PAGE, at: Point::new(0.0, 0.0), scale: 1.0 };
    let mut document = Document::new(About::default());
    let page = Page { size: PAGE, gray: false, scenes: &[placed] };
    if let Ok(written) = document.page(&page).and_then(|()| document.finish()) {
        assert!(written.starts_with(b"%PDF-"));
    }
});
