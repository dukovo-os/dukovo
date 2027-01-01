// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::ops::Range;

use parley::PositionedLayoutItem;

use super::{Context, Item, Shaping, break_lines, build, items, line_of};
use crate::{Direction, Fonts, Options, Parts, Shaper, TextStyle, Weight};

/// Glyph IDs and the places of their origins.
type Glyphs = Vec<(u32, f32, f32)>;

/// Each glyph's ID and place as Parley draws `text`, and as the atoms
/// `line_of` makes from Parley's lines place it.
fn both(text: &str, style: &TextStyle, width: Option<f32>) -> (Glyphs, Glyphs) {
    let fonts = Fonts::for_tests();
    let stack = fonts.prepare(text, style, &Options::default());
    let mut cx = Context::new(&fonts);
    let shaping = Shaping {
        text,
        families: &stack.families,
        signs: Some(&stack),
        style,
        options: &Options::default(),
        direction: Direction::LeftToRight,
        weights: &[],
        parts: &Parts::default(),
        mono: None,
        scale: 1.0,
        generation: fonts.generation(),
    };
    let mut layout = build(&mut cx, shaping);
    break_lines(&mut layout, width, 0.0, None, false);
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
            ours.extend(set.glyphs[atom.glyphs.clone()].iter().map(at));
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

#[test]
fn a_tab_is_not_drawn_as_a_letter_that_no_font_has() {
    for style in [TextStyle::body(), TextStyle::mono()] {
        let (parley, ours) = both("a\tb\t\tc", &style, None);
        assert!(parley.iter().all(|glyph| glyph.0 != 0), "{parley:?}");
        for (theirs, mine) in parley.iter().zip(&ours) {
            assert!((theirs.1 - mine.1).abs() < 1e-3, "{theirs:?} {mine:?}");
        }
    }
}

#[test]
fn a_text_that_is_kept_shaped_is_set_as_one_shaped_anew() {
    let names = ["Holiday picture 995 at the lake.jpeg", "صورة من البحيرة.jpeg", "写真 12.jpeg"];
    let widths = [None, Some(300.0), Some(120.0), Some(60.0), Some(121.0)];
    let fonts = Fonts::for_tests();
    let kept = Shaper::new(fonts.clone());
    let set = |shaper: &Shaper, text, style: &TextStyle, options: &Options, width, scale| {
        format!("{:?}", shaper.layout(text, style, options, width, scale))
    };
    for (style, scale) in
        [(TextStyle::body(), 1.0), (TextStyle::display(), 1.0), (TextStyle::display(), 1.5)]
    {
        for (direction, max_lines) in [
            (Direction::LeftToRight, Some(1)),
            (Direction::RightToLeft, Some(1)),
            (Direction::RightToLeft, Some(2)),
            (Direction::RightToLeft, None),
        ] {
            let options = Options { max_lines, direction, ..Options::default() };
            for (text, width) in names.iter().flat_map(|name| widths.map(|width| (*name, width))) {
                let anew = Shaper::new(fonts.clone());
                assert_eq!(
                    set(&kept, text, &style, &options, width, scale),
                    set(&anew, text, &style, &options, width, scale),
                    "{text} in {width:?}, {options:?}"
                );
            }
        }
    }
}

/// The fonts for tests, and a bold face of their Noto Sans: the regular one,
/// which says of itself that it is bold.
fn with_bold() -> Fonts {
    let mut bold = include_bytes!("../../../dukui-render/testdata/NotoSans-Ascii.ttf").to_vec();
    let entry = bold.windows(4).position(|tag| tag == b"OS/2").expect("the font has the table");
    let table: [u8; 4] = bold[entry + 8..entry + 12].try_into().expect("four bytes");
    let weight = u32::from_be_bytes(table) as usize + 4;
    bold[weight..weight + 2].copy_from_slice(&700_u16.to_be_bytes());
    let fonts = Fonts::for_tests();
    assert_eq!(fonts.add(bold.into()), ["Noto Sans"]);
    fonts
}

#[test]
fn a_range_with_a_weight_of_its_own_is_set_in_its_face() {
    let fonts = with_bold();
    // Where each face of "Move to Receipts" ends.
    let ends = |weights: &[(Range<usize>, Weight)]| {
        let (text, style) = ("Move to Receipts", TextStyle::body());
        let options = Options { weights: weights.to_vec(), ..Options::default() };
        let stack = fonts.prepare(text, &style, &options);
        let shaping = Shaping {
            text,
            families: &stack.families,
            signs: Some(&stack),
            style: &style,
            options: &options,
            direction: Direction::LeftToRight,
            weights: &options.weights,
            parts: &options.parts,
            mono: None,
            scale: 1.0,
            generation: fonts.generation(),
        };
        let mut layout = build(&mut Context::new(&fonts), shaping);
        break_lines(&mut layout, None, 0.0, None, false);
        let line = layout.lines().next().expect("a line");
        let mut faces: Vec<(usize, u64)> = Vec::new();
        for run in line.runs() {
            let (range, face) = (run.text_range(), run.font().data.id());
            match faces.last_mut() {
                Some((end, of)) if *of == face => *end = range.end,
                _ => faces.push((range.end, face)),
            }
        }
        faces.into_iter().map(|(end, _)| end).collect::<Vec<_>>()
    };
    assert_eq!(ends(&[]), [16]);
    assert_eq!(ends(&[(8..16, Weight::Bold)]), [8, 16]);
    assert_eq!(ends(&[(0..4, Weight::Bold), (8..11, Weight::Bold)]), [4, 8, 11, 16]);
    assert_eq!(ends(&[(8..99, Weight::Bold)]), [16], "a range past the end is none");
}

#[test]
fn a_text_is_shaped_again_for_other_weights() {
    let shaper = Shaper::new(with_bold());
    let set = |weights: &[(Range<usize>, Weight)]| {
        let options = Options { weights: weights.to_vec(), ..Options::default() };
        format!("{:?}", shaper.layout("Receipts", &TextStyle::body(), &options, None, 1.0))
    };
    let plain = set(&[]);
    assert_ne!(set(&[(0..8, Weight::Bold)]), plain);
    assert_eq!(set(&[]), plain);
}

/// A mark, a space and a mark shape as one cluster, and a line that ends after
/// the space has it as a word's end that it did not have before.
#[test]
fn a_line_ends_after_a_space_that_was_shaped_with_the_marks_beside_it() {
    let text = "ש👍\u{94d} \u{301}مक\u{94d}";
    let shaper = Shaper::new(Fonts::for_tests());
    for direction in [Direction::LeftToRight, Direction::RightToLeft] {
        let options = Options { direction, ..Options::default() };
        for width in 1..120 {
            let laid =
                shaper.layout(text, &TextStyle::body(), &options, Some(f64::from(width)), 1.0);
            let ends = laid.character_ends();
            assert_eq!(ends.last(), Some(&text.len()), "{direction:?} at {width}");
        }
    }
}

/// `text` set as code with a stop every four columns, in `columns` columns.
fn code(text: &str, columns: Option<f64>, direction: Direction) -> std::sync::Arc<crate::Laid> {
    let options =
        Options { tab_stops: std::num::NonZeroU8::new(4), direction, ..Options::default() };
    let shaper = Shaper::new(Fonts::for_tests());
    let digit = shaper.layout("0", &TextStyle::mono(), &Options::default(), None, 1.0);
    let width = columns.map(|columns| columns * digit.size().width);
    shaper.layout(text, &TextStyle::mono(), &options, width, 1.0)
}

/// The column the letter at `offset` of `laid` starts at: its right edge
/// where it reads right to left.
fn column(laid: &crate::Laid, offset: usize) -> f64 {
    let digit = code("0", None, Direction::LeftToRight).size().width;
    let letter = laid.text()[offset..].chars().next().map_or(0, char::len_utf8);
    let place = laid.range_rects(offset..offset + letter)[0];
    let edge = if laid.right_to_left() { place.right() } else { place.left() };
    (edge / digit * 100.0).round() / 100.0
}

#[test]
fn a_tab_ends_at_the_next_stop() {
    for (text, offset, expected) in [
        ("\tx", 1, 4.0),
        ("a\tx", 2, 4.0),
        ("abcd\tx", 5, 8.0),
        ("a\t\tbc\tx", 6, 12.0),
        ("e\u{301}\tx", 4, 4.0),
    ] {
        let laid = code(text, None, Direction::LeftToRight);
        assert_eq!(column(&laid, offset), expected, "{text:?}");
    }
}

#[test]
fn the_lines_a_wrapped_line_goes_on_in_keep_its_indentation() {
    let laid = code("    one two three", Some(10.0), Direction::LeftToRight);
    assert_eq!(laid.lines().len(), 3);
    assert_eq!(column(&laid, 4), 4.0);
    assert_eq!(column(&laid, 8), 4.0);
    assert_eq!(column(&laid, 12), 4.0);
    // A word longer than its line begins beside the indentation.
    let long = code("    abcdefghijkl", Some(10.0), Direction::LeftToRight);
    assert_eq!(long.lines()[0].range, 0..10);
    // An indentation of more than half the room is cut to half of it.
    let deep = code("\t\tone two", Some(12.0), Direction::LeftToRight);
    assert_eq!(column(&deep, 6), 6.0);
}

#[test]
fn right_to_left_the_indentation_is_from_the_right() {
    let text = "    \u{5d0}\u{5d1} \u{5d2}\u{5d3} \u{5d4}\u{5d5}";
    let laid = code(text, Some(9.0), Direction::RightToLeft);
    assert!(laid.lines().len() > 1);
    let second = laid.lines()[1].range.start;
    assert_eq!(column(&laid, second), 5.0);
}
