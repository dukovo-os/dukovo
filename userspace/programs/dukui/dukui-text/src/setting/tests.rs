// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use parley::PositionedLayoutItem;

use super::{Context, Item, break_lines, build, items, line_of};
use crate::{Fonts, Options, TextStyle};

/// Glyph IDs and the places of their origins.
type Glyphs = Vec<(u32, f32, f32)>;

/// Each glyph's ID and place as Parley draws `text`, and as the atoms
/// `line_of` makes from Parley's lines place it.
fn both(text: &str, style: &TextStyle, width: Option<f32>) -> (Glyphs, Glyphs) {
    let fonts = Fonts::for_tests();
    let stack = fonts.prepare(text, style, None);
    let mut cx = Context::new(&fonts);
    let mut layout = build(&mut cx, text, &stack.families, style, &Options::default(), 1.0);
    break_lines(&mut layout, width, None, false);
    let mut parley = Vec::new();
    let mut ours = Vec::new();
    for line in layout.lines() {
        for item in line.items() {
            if let PositionedLayoutItem::GlyphRun(run) = item {
                parley.extend(run.positioned_glyphs().map(|glyph| (glyph.id, glyph.x, glyph.y)));
            }
        }
        let set = line_of(&line);
        let mut pen = 0.0;
        for item in items(&set) {
            let Item::Atom(atom) = item else {
                unreachable!("an untrimmed line has no ellipsis");
            };
            let at = |glyph: &parley::Glyph| (glyph.id, pen + glyph.x, set.baseline + glyph.y);
            ours.extend(atom.glyphs.iter().map(at));
            pen += atom.advance;
        }
    }
    (parley, ours)
}

#[test]
fn atoms_place_glyphs_where_parley_does() {
    let texts = [
        (TextStyle::body(), "The quick brown fox jumps over the lazy dog", Some(80.0)),
        (TextStyle::body(), "بِسْمِ \u{627}\u{644}\u{644}\u{651}\u{670}\u{647} الرَّحْمَنِ", None),
        (TextStyle::body(), "Read لا more, then ٠١٢٣ and مرحبا", Some(90.0)),
        (TextStyle::mono(), "e\u{301}e\u{301} a\u{308}o\u{300}", None),
    ];
    for (style, text, width) in texts {
        let (parley, ours) = both(text, &style, width);
        assert_eq!(parley.len(), ours.len(), "{text}");
        for (theirs, mine) in parley.iter().zip(&ours) {
            assert_eq!(theirs.0, mine.0, "{text}: {parley:?} {ours:?}");
            assert!((theirs.1 - mine.1).abs() < 1e-3, "{text}: {theirs:?} {mine:?}");
            assert!((theirs.2 - mine.2).abs() < 1e-3, "{text}: {theirs:?} {mine:?}");
        }
    }
}
