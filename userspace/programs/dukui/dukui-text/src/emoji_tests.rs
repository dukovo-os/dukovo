// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Emoji and symbols in a text laid out: which face draws each, that what a
//! person sees as one is one, and that nothing is ever left out.

use std::ops::Range;
use std::sync::Arc;

use crate::{
    Direction, Fonts, Laid, MONO_FAMILY, Options, Shaper, TextStyle, Truncate, UI_FAMILY, Weight,
};

const EMOJI: &str = "Noto Color Emoji";
const SYMBOLS: &str = "Noto Sans Math";

/// Emoji of several characters that the test font has.
const WHOLE: [&str; 9] = [
    "😀",
    "👍\u{1F3FD}",
    "👨\u{200D}👩\u{200D}👧",
    "👩\u{1F3FD}\u{200D}🚀",
    "🏳\u{FE0F}\u{200D}🌈",
    "🇩🇪",
    "1\u{FE0F}\u{20E3}",
    "\u{2764}\u{FE0F}",
    "\u{2764}\u{FE0F}\u{200D}🔥",
];

fn lay(text: &str, options: &Options, width: Option<f64>) -> Arc<Laid> {
    Shaper::new(Fonts::for_tests()).layout(text, &TextStyle::body(), options, width, 1.0)
}

fn laid(text: &str) -> Arc<Laid> {
    lay(text, &Options::default(), None)
}

/// Each run's family and how many glyphs it has, and how many of those are the
/// box of what the font lacks.
fn runs(laid: &Laid) -> Vec<(&str, usize, usize)> {
    let families = laid.families.iter().map(|family| &**family);
    let glyphs = laid.runs().iter().map(|(run, _)| {
        let ids: Vec<bool> = run
            .cut_by(|glyph| (glyph.id, glyph.x.to_bits()))
            .iter()
            .map(|(of, _)| of.0 == 0)
            .collect();
        (ids.len(), ids.iter().filter(|lacked| **lacked).count())
    });
    families.zip(glyphs).map(|(family, (all, boxes))| (family, all, boxes)).collect()
}

/// The bytes of each cluster, left to right, but for what goes on a ligature.
fn letters(laid: &Laid) -> Vec<Range<usize>> {
    laid.cells.iter().filter(|cell| !cell.joined).map(|cell| cell.range.clone()).collect()
}

#[test]
fn an_emoji_of_several_characters_is_one_picture_and_one_letter() {
    for emoji in WHOLE {
        let laid = laid(emoji);
        assert_eq!(runs(&laid), [(EMOJI, 1, 0)], "{emoji:?}");
        assert_eq!(letters(&laid), vec![0..emoji.len()], "{emoji:?}");
        assert!(laid.size().width > 10.0, "{emoji:?}");
    }
    let all = laid(&WHOLE.concat());
    assert_eq!(runs(&all), [(EMOJI, WHOLE.len(), 0)]);
}

#[test]
fn a_selector_and_unicode_choose_between_a_letter_and_a_picture() {
    assert_eq!(runs(&laid("♠")), [(SYMBOLS, 1, 0)]);
    assert_eq!(runs(&laid("♠\u{FE0F}")), [(EMOJI, 1, 0)]);
    assert_eq!(runs(&laid("♠\u{FE0E}")), [(SYMBOLS, 1, 0)]);
    assert_eq!(runs(&laid("1 #")), [(UI_FAMILY, 3, 0)]);
    // A heart that no face has as a letter is better in colors than a box.
    assert_eq!(runs(&laid("\u{2764}\u{FE0E}")), [(EMOJI, 1, 0)]);
    let mixed = laid("1\u{FE0F}\u{20E3} 1 ♠\u{FE0F}♠");
    let families: Vec<&str> = runs(&mixed).into_iter().map(|(family, ..)| family).collect();
    assert_eq!(families, [EMOJI, UI_FAMILY, EMOJI, SYMBOLS]);
}

#[test]
fn arrows_and_signs_take_the_face_for_symbols_and_leave_the_letters_theirs() {
    let laid = laid("a → b, ∀ ■ • ≤");
    assert_eq!(
        runs(&laid).into_iter().map(|(family, _, boxes)| (family, boxes)).collect::<Vec<_>>(),
        [
            (UI_FAMILY, 0),
            (SYMBOLS, 0),
            (UI_FAMILY, 0),
            (SYMBOLS, 0),
            (UI_FAMILY, 0),
            (SYMBOLS, 0),
            // The bullet is the letters' own, and no face has the last.
            (UI_FAMILY, 1),
        ]
    );
}

#[test]
fn what_no_face_has_is_a_box_and_never_nothing() {
    let box_wide = laid("\u{10FFFD}").size().width;
    assert!(box_wide > 2.0);
    for unknown in ["🦖", "\u{1FAE9}", "⁂", "\u{E000}"] {
        let laid = laid(unknown);
        assert_eq!(runs(&laid), [(UI_FAMILY, 1, 1)], "{unknown:?}");
        assert!((laid.size().width - box_wide).abs() < 0.01, "{unknown:?}");
    }
    // The font has the color of the skin, and not the hand it is of.
    let laid = laid("a🤘\u{1F3FD}b");
    assert!(runs(&laid).iter().all(|(family, ..)| *family == UI_FAMILY), "{:?}", runs(&laid));
    assert_eq!(letters(&laid).len(), 3);
}

#[test]
fn an_emoji_moves_no_line_and_no_baseline() {
    let shaper = Shaper::new(Fonts::for_tests());
    for style in [TextStyle::caption(), TextStyle::body(), TextStyle::heading(), TextStyle::mono()]
    {
        let of = |text| shaper.layout(text, &style, &Options::default(), None, 1.0);
        let (plain, with) = (of("Ay"), of("Ay 👍 → ♠"));
        assert_eq!(plain.lines()[0].baseline, with.lines()[0].baseline);
        assert_eq!(plain.lines()[0].height, with.lines()[0].height);
    }
}

#[test]
fn an_emoji_keeps_its_place_among_letters_from_right_to_left() {
    let text = "مرحبا 👨\u{200D}👩\u{200D}👧 مرحبا";
    let options = Options { direction: Direction::RightToLeft, ..Options::default() };
    let laid = lay(text, &options, None);
    let at = text.find('👨').unwrap();
    let whole = at..text.rfind('👧').unwrap() + '👧'.len_utf8();
    let place = letters(&laid).iter().position(|range| *range == whole).expect("it is one letter");
    // The words after it lie on its left, those before it on its right.
    assert!(letters(&laid)[..place].iter().all(|range| range.start >= whole.end));
    assert!(letters(&laid)[place + 1..].iter().all(|range| range.end <= whole.start));
}

#[test]
fn a_line_is_cut_before_or_after_an_emoji_and_never_in_it() {
    let text = "Photo 👨\u{200D}👩\u{200D}👧🇩🇪👍\u{1F3FD} of us";
    let clusters = letters(&laid(text));
    let options = Options { max_lines: Some(1), ..Options::default() };
    for truncate in [Truncate::End, Truncate::Middle, Truncate::Start] {
        for width in 20..110 {
            let options = Options { truncate, ..options.clone() };
            let cut = lay(text, &options, Some(f64::from(width)));
            assert!(letters(&cut).iter().all(|range| clusters.contains(range)));
            assert!(runs(&cut).iter().all(|(.., boxes)| *boxes == 0), "{width}: {:?}", runs(&cut));
            assert!(cut.truncated(), "{width}");
        }
    }
}

#[test]
fn bold_words_and_code_have_the_same_emoji() {
    let options = Options { weights: vec![(0..2, Weight::Bold)], ..Options::default() };
    assert_eq!(runs(&lay("ab 😀 →", &options, None))[1], (EMOJI, 1, 0));
    let shaper = Shaper::new(Fonts::for_tests());
    let code = shaper.layout("x 😀 →", &TextStyle::mono(), &Options::default(), None, 1.0);
    let families: Vec<&str> = runs(&code).into_iter().map(|(family, ..)| family).collect();
    assert_eq!(families, [MONO_FAMILY, EMOJI, MONO_FAMILY, SYMBOLS]);
}

#[test]
fn a_text_of_nothing_but_exceptions_is_laid_out_all_the_same() {
    let text = "♠\u{FE0F}a".repeat(70_000);
    let laid = laid(&text);
    assert_eq!(letters(&laid).len(), 140_000);
    let start: Vec<&str> = runs(&laid).iter().take(4).map(|(family, ..)| *family).collect();
    assert_eq!(start, [EMOJI, UI_FAMILY, EMOJI, UI_FAMILY]);
    assert_eq!(runs(&laid).last().unwrap().0, UI_FAMILY);
}
