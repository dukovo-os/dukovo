// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use dukui_render::color::Color;
use dukui_render::geometry::{Point, Rect, Size};
use dukui_render::glyph::Antialias;
use dukui_render::painter::Painter;
use dukui_render::paper::Part;
use dukui_render::scene::Scene;
use dukui_render::tiles::TileWorkers;

use crate::cache::Key;
use crate::{
    BRAND_FAMILY, Direction, Fonts, Laid, MONO_FAMILY, Numerals, Options, Parts, Request, Shaper,
    TextAlign, TextStyle, Truncate, UI_FAMILY,
};

/// Lengths agree to a thousandth of a logical pixel: Parley's positions
/// are `f32`.
const CLOSE: f64 = 1e-3;

/// "Bismillah ar-Rahman": marked letters, and the name of God, which Noto
/// Sans Arabic draws as one glyph for six characters.
const BASMALA: &str = "بِسْمِ \u{627}\u{644}\u{644}\u{651}\u{670}\u{647} الرَّحْمَنِ";

/// The bytes of the name of God in [`BASMALA`].
const LIGATURE: Range<usize> = 13..25;

/// A page larger than any text here.
const EVERYWHERE: Rect = Rect::new(Point::new(0.0, 0.0), Size::new(1000.0, 1000.0));

/// `count` threads taking pieces in turn: the calling one and the rest
/// made for the call.
struct Threads(usize);

impl TileWorkers for Threads {
    fn run(&self, pieces: usize, piece: &(dyn Fn(usize) + Sync)) {
        let next = AtomicUsize::new(0);
        let work = || {
            loop {
                let at = next.fetch_add(1, Ordering::Relaxed);
                if at >= pieces {
                    break;
                }
                piece(at);
            }
        };
        std::thread::scope(|scope| {
            for _ in 1..self.0 {
                scope.spawn(work);
            }
            work();
        });
    }
}

fn shaper() -> Shaper {
    Shaper::new(Fonts::for_tests())
}

fn lay(text: &str, style: &TextStyle, options: &Options, width: Option<f64>) -> Arc<Laid> {
    shaper().layout(text, style, options, width, 1.0)
}

fn one_line(truncate: Truncate) -> Options {
    Options { max_lines: Some(1), truncate, ..Options::default() }
}

fn assert_close(found: f64, wanted: f64) {
    assert!((found - wanted).abs() < CLOSE, "{found} is not {wanted}");
}

/// The text of the clusters drawn, in the text's order.
fn kept(text: &str, laid: &Laid) -> String {
    let mut ranges: Vec<Range<usize>> = laid.cells.iter().map(|cell| cell.range.clone()).collect();
    ranges.sort_by_key(|range| range.start);
    ranges.into_iter().map(|range| &text[range]).collect()
}

/// The left edges of the bytes of `range`'s rectangles.
fn left(laid: &Laid, range: Range<usize>) -> f64 {
    laid.range_rects(range)[0].origin.x
}

/// Checks every cell drawn holds whole characters, lies inside `width`,
/// and keeps the name of God in [`BASMALA`] whole or drops it whole.
fn assert_whole(text: &str, laid: &Laid, width: f64) {
    let mut ends = laid.character_ends();
    ends.push(0);
    let mut ligature = 0;
    for cell in &laid.cells {
        assert!(ends.contains(&cell.range.start), "{:?} starts inside a character", cell.range);
        assert!(ends.contains(&cell.range.end), "{:?} ends inside a character", cell.range);
        assert!(cell.x >= -CLOSE && cell.x + cell.width <= width + CLOSE, "{cell:?} is outside");
        if text == BASMALA && cell.range.start < LIGATURE.end && LIGATURE.start < cell.range.end {
            ligature += cell.range.len();
        }
    }
    assert!(ligature == 0 || ligature == LIGATURE.len(), "the ligature was cut at {width}");
}

/// A layout's runs, lines, and cells, with the renderer's font numbers,
/// which differ from one `Fonts` to the next, left out.
fn picture(laid: &Laid) -> String {
    let drawn = format!(
        "{:?} {} {} {:?} {:?} {:?} {:?}",
        laid.size,
        laid.first_baseline,
        laid.truncated,
        laid.runs,
        laid.lines,
        laid.cells,
        laid.families,
    );
    let mut picture = String::with_capacity(drawn.len());
    let mut rest = drawn.as_str();
    while let Some(at) = rest.find("Font { id: ") {
        picture.push_str(&rest[..at]);
        rest = rest[at + "Font { id: ".len()..].trim_start_matches(|c: char| c.is_ascii_digit());
    }
    picture.push_str(rest);
    picture
}

#[test]
fn body_text_has_its_size_and_baseline() {
    let laid = lay("Hello", &TextStyle::body(), &Options::default(), None);
    assert_close(laid.size().width, 31.538);
    assert_close(laid.size().height, 19.0);
    assert_close(laid.first_baseline(), 14.0);
    assert_eq!(laid.lines().len(), 1);
    assert!(!laid.truncated());
    let again = lay("Hello", &TextStyle::body(), &Options::default(), None);
    assert_eq!(picture(&laid), picture(&again));
}

#[test]
fn each_role_is_as_tall_as_its_line_height() {
    let roles = [
        (TextStyle::body(), 19.0),
        (TextStyle::heading(), 22.0),
        (TextStyle::group_header(), 20.0),
        (TextStyle::category(), 20.0),
        (TextStyle::caption(), 16.0),
        (TextStyle::mono(), 18.0),
        (TextStyle::display(), 40.0),
    ];
    for (style, height) in roles {
        assert_close(style.line_height().into(), height);
        let laid = lay("Hello", &style, &Options::default(), None);
        assert_close(laid.size().height, height);
        assert!(laid.first_baseline() > 0.0 && laid.first_baseline() < height);
    }
}

#[test]
fn baselines_fall_on_device_pixels() {
    let shaper = shaper();
    for scale in [1.0, 1.25, 1.5, 2.0, 3.0] {
        let laid = shaper.layout("Hello", &TextStyle::body(), &Options::default(), None, scale);
        let device = laid.first_baseline() * scale;
        assert_close(device, device.round());
        assert_close(laid.size().height, 19.0);
        assert_close(laid.size().width, 31.538);
    }
}

#[test]
fn text_wraps_between_words() {
    let laid = lay("The quick brown fox", &TextStyle::body(), &Options::default(), Some(80.0));
    let ranges: Vec<_> = laid.lines().iter().map(|line| line.range.clone()).collect();
    assert_eq!(ranges, [0..10, 10..19]);
    assert_close(laid.lines()[1].top, 19.0);
    assert_close(laid.lines()[1].baseline, 33.0);
    assert_close(laid.size().height, 38.0);
    assert!(laid.size().width <= 80.0);
    assert_close(left(&laid, 10..11), 0.0);
}

#[test]
fn a_word_wider_than_the_line_breaks_inside() {
    let laid = lay("Supercalifragilistic", &TextStyle::body(), &Options::default(), Some(40.0));
    assert!(laid.lines().len() > 1);
    assert_whole("Supercalifragilistic", &laid, 40.0);
    assert_eq!(kept("Supercalifragilistic", &laid), "Supercalifragilistic");
}

#[test]
fn a_line_break_starts_a_line() {
    let laid = lay("a\nb", &TextStyle::body(), &Options::default(), None);
    let ranges: Vec<_> = laid.lines().iter().map(|line| line.range.clone()).collect();
    assert_eq!(ranges, [0..2, 2..3]);
}

#[test]
fn a_tab_reaches_the_next_stop() {
    let style = TextStyle::mono();
    let letter = lay("0", &style, &Options::default(), None).size().width;
    // Seven letters and a tab end at a stop, and eight go on to the next.
    let text = "\t1\n1234567\t2\n12345678\t3\nab\tc\t4";
    for scale in [1.0, 1.25] {
        let laid = shaper().layout(text, &style, &Options::default(), None, scale);
        for (digit, letters) in [("\t1", 8.0), ("\t2", 8.0), ("\t3", 16.0), ("\t4", 16.0)] {
            let at = text.find(digit).unwrap() + 1;
            assert_close(left(&laid, at..at + 1), letters * letter);
        }
    }
}

#[test]
fn a_tab_counts_for_what_fits_in_a_line() {
    let style = TextStyle::mono();
    let options = Options::default();
    let letter = lay("0", &style, &options, None).size().width;
    let laid = lay("one\ttwo", &style, &options, Some(letter * 10.0));
    assert_eq!(laid.lines().len(), 2, "eleven letters wide");
    let laid = lay("one\ttwo", &style, &options, Some(letter * 11.5));
    assert_eq!(laid.lines().len(), 1);
}

#[test]
fn no_text_is_one_empty_line() {
    let laid = lay("", &TextStyle::body(), &Options::default(), None);
    assert_close(laid.size().width, 0.0);
    assert_close(laid.size().height, 19.0);
    assert!(laid.runs().is_empty());
}

#[test]
fn text_with_no_line_limit_is_never_trimmed() {
    let text = "The quick brown fox jumps over the lazy dog";
    let laid = lay(text, &TextStyle::body(), &Options::default(), Some(50.0));
    assert!(!laid.truncated());
    assert_eq!(kept(text, &laid), text);
}

#[test]
fn text_that_fits_is_not_trimmed() {
    for truncate in [Truncate::End, Truncate::Middle, Truncate::Start] {
        let laid = lay("Hello", &TextStyle::body(), &one_line(truncate), Some(80.0));
        assert!(!laid.truncated());
        assert_eq!(kept("Hello", &laid), "Hello");
    }
}

#[test]
fn trimming_the_end_keeps_the_start_and_an_ellipsis() {
    let text = "Quarterly report draft";
    let laid = lay(text, &TextStyle::body(), &one_line(Truncate::End), Some(80.0));
    assert!(laid.truncated());
    assert_eq!(kept(text, &laid), "Quarterly r");
    assert_eq!(laid.glyphs, 11 + 1);
    assert_close(laid.size().width, 77.259);
    // A space before the ellipsis goes.
    let laid = lay(text, &TextStyle::mono(), &one_line(Truncate::End), Some(80.0));
    assert_eq!(kept(text, &laid), "Quarterly");
    assert_eq!(laid.glyphs, 9 + 1);
    assert_close(laid.size().width, 72.0);
}

#[test]
fn three_full_stops_stand_for_the_ellipsis_a_font_does_not_have() {
    // Noto Sans Arabic here has the digits and the full stop alone.
    let text = "0123456789 0123456789";
    let style = TextStyle::body().font("Noto Sans Arabic");
    let laid = lay(text, &style, &one_line(Truncate::End), Some(80.0));
    assert!(laid.truncated());
    assert_eq!(laid.glyphs, kept(text, &laid).len() + 3);
}

#[test]
fn trimming_the_start_keeps_the_end() {
    let text = "/home/alice/notes.txt";
    let laid = lay(text, &TextStyle::body(), &one_line(Truncate::Start), Some(60.0));
    assert!(laid.truncated());
    assert_eq!(kept(text, &laid), "otes.txt");
    // The ellipsis comes first.
    assert_close(left(&laid, 13..14), 10.283);
}

#[test]
fn trimming_the_middle_keeps_both_ends() {
    let text = "Quarterly report draft 3.pdf";
    let laid = lay(text, &TextStyle::body(), &one_line(Truncate::Middle), Some(100.0));
    assert!(laid.truncated());
    assert_eq!(kept(text, &laid), "Quarteft 3.pdf");
    let gap = left(&laid, 20..21) - (left(&laid, 5..6) + 7.332);
    assert_close(gap, 10.283);
}

#[test]
fn trimming_the_start_or_middle_sets_lines_as_one() {
    let text = "first\nsecond\nthird";
    for truncate in [Truncate::Middle, Truncate::Start] {
        let laid = lay(text, &TextStyle::body(), &one_line(truncate), Some(60.0));
        assert_eq!(laid.lines().len(), 1);
        assert_eq!(laid.lines()[0].range, 0..text.len());
        assert!(laid.truncated());
        assert!(kept(text, &laid).ends_with("third"));
    }
    let laid = lay(text, &TextStyle::body(), &one_line(Truncate::Middle), Some(60.0));
    assert!(kept(text, &laid).starts_with("fir"));
}

#[test]
fn the_last_line_a_limit_allows_holds_the_rest() {
    let text = "The quick brown fox jumps over the lazy dog";
    let options = Options { max_lines: Some(2), ..Options::default() };
    let laid = lay(text, &TextStyle::body(), &options, Some(80.0));
    let ranges: Vec<_> = laid.lines().iter().map(|line| line.range.clone()).collect();
    assert_eq!(ranges, [0..10, 10..43]);
    assert!(laid.truncated());
    assert_eq!(kept(text, &laid), "The quick brown fox j");
    assert!(laid.size().width <= 80.0);
}

#[test]
fn a_limit_of_no_lines_is_one() {
    let text = "The quick brown fox";
    let none = Options { max_lines: Some(0), ..Options::default() };
    let one = Options { max_lines: Some(1), ..Options::default() };
    let style = TextStyle::body();
    assert_eq!(
        picture(&lay(text, &style, &none, Some(50.0))),
        picture(&lay(text, &style, &one, Some(50.0)))
    );
}

#[test]
fn trimming_keeps_marked_letters_whole() {
    let text = "e\u{301}".repeat(12);
    let shaper = shaper();
    for truncate in [Truncate::End, Truncate::Middle, Truncate::Start] {
        for tenth in 0..1000 {
            let width = f64::from(tenth) / 10.0;
            let laid =
                shaper.layout(&text, &TextStyle::mono(), &one_line(truncate), Some(width), 1.0);
            assert_whole(&text, &laid, width);
            assert!(laid.cells.iter().all(|cell| cell.range.len() == 3));
        }
    }
    let laid = shaper.layout(&text, &TextStyle::mono(), &one_line(Truncate::End), Some(40.0), 1.0);
    assert_eq!(kept(&text, &laid), "e\u{301}".repeat(4));
}

#[test]
fn trimming_keeps_arabic_letters_and_ligatures_whole() {
    let shaper = shaper();
    for direction in [Direction::RightToLeft, Direction::LeftToRight] {
        for truncate in [Truncate::End, Truncate::Middle, Truncate::Start] {
            for width in 0..120 {
                let width = f64::from(width);
                let options = Options { direction, ..one_line(truncate) };
                let laid = shaper.layout(BASMALA, &TextStyle::body(), &options, Some(width), 1.0);
                assert_whole(BASMALA, &laid, width);
            }
        }
    }
}

#[test]
fn the_name_of_god_is_one_glyph() {
    let laid = lay(&BASMALA[LIGATURE], &TextStyle::body(), &Options::default(), None);
    assert_eq!(laid.glyphs, 1);
    assert_eq!(laid.cells.len(), 4);
}

#[test]
fn text_fits_on_one_line_in_exactly_its_own_width() {
    let texts = [
        "Speed: 1.3 MB a second",
        "Copying 14 items from Pictures to SANDISK",
        "About 20 seconds left",
        "Closing this window does not stop the work.",
        BASMALA,
    ];
    let shaper = shaper();
    for text in texts {
        for (size, scale) in (20..60_u8).flat_map(|size| [(size, 1.0), (size, 1.25), (size, 2.0)]) {
            let style = TextStyle::body().size(f32::from(size) / 2.0);
            for direction in [Direction::LeftToRight, Direction::RightToLeft] {
                let options = Options { direction, ..Options::default() };
                let own = shaper.layout(text, &style, &options, None, scale).size().width;
                for room in [own, (own * scale).ceil() / scale] {
                    let laid = shaper.layout(text, &style, &options, Some(room), scale);
                    let lines = laid.lines().len();
                    assert_eq!(lines, 1, "{text:?} at {size}, {scale}, {direction:?}, {room}");
                }
            }
        }
    }
}

#[test]
fn right_to_left_text_reads_from_the_right() {
    let text = "مرحبا بالعالم";
    let options = Options { direction: Direction::RightToLeft, ..Options::default() };
    let laid = lay(text, &TextStyle::body(), &options, None);
    assert!(left(&laid, 0..2) > left(&laid, 23..25));
    // Start is the right edge, right to left.
    let laid = lay("abc def", &TextStyle::body(), &options, Some(100.0));
    let rect = laid.range_rects(0..7)[0];
    assert_close(rect.origin.x + rect.size.width, 100.0);
    assert!(left(&laid, 0..1) < left(&laid, 4..5));
}

#[test]
fn arabic_inside_left_to_right_text_reads_from_the_right() {
    let laid = lay("Read لا more", &TextStyle::body(), &Options::default(), None);
    assert!(left(&laid, 0..1) < left(&laid, 5..7));
    assert!(left(&laid, 5..7) > left(&laid, 7..9));
    assert!(left(&laid, 7..9) < left(&laid, 10..11));
    // "Read " and the lam, the alef between them on screen.
    assert_eq!(laid.range_rects(0..7).len(), 2);
    assert_eq!(laid.underlines(0..7).len(), 2);
}

#[test]
fn an_underline_is_under_the_baseline_of_its_line_and_as_wide_as_its_letters() {
    let laid = lay("one two\nthree", &TextStyle::body(), &Options::default(), None);
    let under = laid.underlines(4..13);
    let letters = laid.range_rects(4..13);
    assert_eq!((under.len(), letters.len()), (2, 2));
    for (at, (under, letters)) in under.iter().zip(&letters).enumerate() {
        assert_close(under.origin.x, letters.origin.x);
        assert_close(under.size.width, letters.size.width);
        assert_close(under.origin.y, laid.lines()[at].baseline + 2.0);
        assert_close(under.size.height, 1.0);
    }
}

#[test]
fn a_right_to_left_ellipsis_is_on_the_left() {
    let text = "مرحبا بالعالم";
    let options = Options { direction: Direction::RightToLeft, ..one_line(Truncate::End) };
    let laid = lay(text, &TextStyle::body(), &options, Some(40.0));
    assert_eq!(kept(text, &laid), "مرحبا");
    let rects = laid.range_rects(0..text.len());
    assert_close(rects[0].origin.x + rects[0].size.width, 40.0);
    assert!(rects[0].origin.x > 3.0 * 3.0);
}

#[test]
fn arabic_falls_back_to_the_arabic_face() {
    let laid = lay("مرحبا", &TextStyle::body(), &Options::default(), None);
    assert_eq!(laid.families, [Arc::from("Noto Sans Arabic")]);
    let laid = lay("Read مرحبا", &TextStyle::body(), &Options::default(), None);
    assert_eq!(laid.families, [Arc::from("Noto Sans"), Arc::from("Noto Sans Arabic")]);
    let laid = lay("ls مرحبا", &TextStyle::mono(), &Options::default(), None);
    assert_eq!(laid.families, [Arc::from("JetBrains Mono"), Arc::from("Noto Sans Arabic")]);
}

#[test]
fn tabular_numerals_are_equally_wide() {
    let digits = "٠١٠١";
    let tabular =
        lay(digits, &TextStyle::body().numerals(Numerals::Tabular), &Options::default(), None);
    let widths: Vec<f64> = tabular.cells.iter().map(|cell| cell.width).collect();
    assert_eq!(widths.len(), 4);
    assert!(widths.iter().all(|width| (width - widths[0]).abs() < CLOSE), "{widths:?}");
    let proportional = lay(digits, &TextStyle::body(), &Options::default(), None);
    let widths: Vec<f64> = proportional.cells.iter().map(|cell| cell.width).collect();
    assert!((widths[0] - widths[1]).abs() > 0.1, "{widths:?}");
}

#[test]
fn alignment_places_lines_within_the_width() {
    let center = Options { align: TextAlign::Center, ..Options::default() };
    let laid = lay("ab", &TextStyle::body(), &center, Some(100.0));
    assert_close(left(&laid, 0..1), (100.0 - 15.288) / 2.0);
    let end = Options { align: TextAlign::End, ..Options::default() };
    let laid = lay("ab", &TextStyle::body(), &end, Some(100.0));
    assert_close(left(&laid, 0..1), 100.0 - 15.288);
    let laid = lay("ab", &TextStyle::body(), &end, None);
    assert_close(left(&laid, 0..1), 0.0);
}

#[test]
fn range_rects_join_neighbors_on_a_line() {
    let laid = lay("The quick brown fox", &TextStyle::body(), &Options::default(), Some(80.0));
    let rects = laid.range_rects(0..3);
    assert_eq!(rects.len(), 1);
    assert_close(rects[0].size.width, 7.228 + 8.034 + 7.332);
    assert_close(rects[0].size.height, 19.0);
    let rects = laid.range_rects(4..13);
    assert_eq!(rects.len(), 2);
    assert_close(rects[1].origin.y, 19.0);
    assert!(laid.range_rects(19..19).is_empty());
}

#[test]
fn characters_and_words_have_their_ends_and_starts() {
    let laid = lay("e\u{301}a, big world", &TextStyle::body(), &Options::default(), None);
    let ends = laid.character_ends();
    assert_eq!(&ends[..3], [3, 4, 5]);
    assert_eq!(ends.last(), Some(&15));
    assert_eq!(laid.word_starts(), [0, 6, 10]);
}

#[test]
fn painting_draws_the_runs() {
    let laid = lay("Hello", &TextStyle::body(), &Options::default(), None);
    let mut scene = Scene::new(1.0);
    let visible = Rect::new(Point::new(0.0, 0.0), Size::new(100.0, 40.0));
    laid.paint(
        &mut Painter::new(&mut scene, visible),
        Point::new(4.0, 4.0),
        Color::srgb(0.1, 0.1, 0.1),
        Antialias::Gray,
    );
    assert!(!scene.is_empty());
    let laid = lay("", &TextStyle::body(), &Options::default(), None);
    let mut scene = Scene::new(1.0);
    laid.paint(
        &mut Painter::new(&mut scene, visible),
        Point::new(4.0, 4.0),
        Color::srgb(0.1, 0.1, 0.1),
        Antialias::Gray,
    );
    assert!(scene.is_empty());
}

#[test]
fn the_same_request_gives_the_kept_layout() {
    let shaper = shaper();
    let style = TextStyle::body();
    let options = Options::default();
    let first = shaper.layout("Hello", &style, &options, Some(80.0), 1.0);
    assert!(Arc::ptr_eq(&first, &shaper.layout("Hello", &style, &options, Some(80.0), 1.0)));
    assert!(!Arc::ptr_eq(&first, &shaper.layout("Hello", &style, &options, Some(81.0), 1.0)));
    assert!(!Arc::ptr_eq(&first, &shaper.layout("Hello", &style, &options, Some(80.0), 2.0)));
    // Widths that are no width are none.
    let none = shaper.layout("Hello", &style, &options, None, 1.0);
    assert!(Arc::ptr_eq(&none, &shaper.layout("Hello", &style, &options, Some(f64::NAN), 1.0)));
    assert!(Arc::ptr_eq(
        &none,
        &shaper.layout("Hello", &style, &options, Some(f64::INFINITY), 1.0)
    ));
}

#[test]
fn the_test_fonts_have_the_letters_and_marks_of_english_text() {
    let shaper = shaper();
    let style = TextStyle::body();
    let picture =
        |text: &str| picture(&shaper.layout(text, &style, &Options::default(), None, 1.0));
    let missing = picture("\u{0E01}");
    for mark in "‘’“”‹›–—…·•×÷±−°©®™¼½¾⅒£€¢éèêëïöüäçñ".chars()
    {
        assert_ne!(picture(&mark.to_string()), missing, "{mark}");
    }
}

#[test]
fn a_brand_title_stands_in_the_interfaces_font_where_the_system_has_no_other() {
    let shaper = shaper();
    let options = Options::default();
    let plain = shaper.layout("Meander", &TextStyle::display(), &options, None, 1.0);
    let brand = TextStyle::display().font(BRAND_FAMILY);
    assert_eq!(picture(&shaper.layout("Meander", &brand, &options, None, 1.0)), picture(&plain));
}

#[test]
fn a_trim_keeps_only_the_layouts_something_shows() {
    let shaper = Shaper::new(Fonts::for_tests());
    let lay = |text: &str| shaper.layout(text, &TextStyle::body(), &Options::default(), None, 1.0);
    let shown = lay("On the screen");
    let alone = shaper.cached_bytes();
    assert_eq!(alone.1, 0);
    lay("Scrolled away");
    let (all, unshown) = shaper.cached_bytes();
    assert!(unshown > 0 && all == alone.0 + unshown);
    shaper.trim();
    assert_eq!(shaper.cached_bytes(), alone);
    assert!(Arc::ptr_eq(&shown, &lay("On the screen")));
    drop(shown);
    shaper.trim();
    assert_eq!(shaper.cached_bytes(), (0, 0));
}

#[test]
fn the_cache_keeps_to_its_budget() {
    const BUDGET: usize = 16 << 10;
    let shaper = Shaper::with_cache_bytes(Fonts::for_tests(), BUDGET);
    let style = TextStyle::body();
    let options = Options::default();
    let texts: Vec<String> = (0..200).map(|number| format!("Row {number} of the list")).collect();
    let first = shaper.layout(&texts[0], &style, &options, None, 1.0);
    let mut last = Arc::clone(&first);
    for text in &texts[1..] {
        last = shaper.layout(text, &style, &options, None, 1.0);
        assert!(shaper.cached_bytes().0 <= BUDGET);
    }
    assert!(shaper.cached_bytes().0 > BUDGET / 2);
    assert!(Arc::ptr_eq(&last, &shaper.layout(&texts[199], &style, &options, None, 1.0)));
    assert!(!Arc::ptr_eq(&first, &shaper.layout(&texts[0], &style, &options, None, 1.0)));
    // A layout larger than the whole budget is given but not kept.
    let long = "word ".repeat(2000);
    let laid = shaper.layout(&long, &style, &options, None, 1.0);
    assert!(laid.bytes() > BUDGET);
    assert!(shaper.cached_bytes().0 <= BUDGET);
    assert!(!Arc::ptr_eq(&laid, &shaper.layout(&long, &style, &options, None, 1.0)));
}

#[test]
fn the_least_recently_used_layout_goes_first() {
    let shaper = shaper();
    let style = TextStyle::body();
    let options = Options::default();
    let bytes = |text: &str| shaper.layout(text, &style, &options, None, 1.0).bytes() + text.len();
    let budget = bytes("one") + bytes("two") + bytes("six");
    let shaper = Shaper::with_cache_bytes(Fonts::for_tests(), budget);
    let one = shaper.layout("one", &style, &options, None, 1.0);
    let two = shaper.layout("two", &style, &options, None, 1.0);
    // "one" is used again, so "two" is the least recently used.
    assert!(Arc::ptr_eq(&one, &shaper.layout("one", &style, &options, None, 1.0)));
    let _six = shaper.layout("six", &style, &options, None, 1.0);
    let _ten = shaper.layout("ten", &style, &options, None, 1.0);
    assert!(Arc::ptr_eq(&one, &shaper.layout("one", &style, &options, None, 1.0)));
    assert!(!Arc::ptr_eq(&two, &shaper.layout("two", &style, &options, None, 1.0)));
}

#[test]
fn adding_fonts_lays_out_again() {
    let fonts = Fonts::for_tests();
    let shaper = Shaper::new(fonts.clone());
    let style = TextStyle::body();
    let before = shaper.layout("Hello", &style, &Options::default(), None, 1.0);
    let bytes: &[u8] = include_bytes!("../testdata/JetBrainsMono-Subset.ttf");
    assert_eq!(fonts.add(Arc::from(bytes)), ["JetBrains Mono"]);
    let after = shaper.layout("Hello", &style, &Options::default(), None, 1.0);
    assert!(!Arc::ptr_eq(&before, &after));
    assert_eq!(picture(&before), picture(&after));
}

#[test]
fn a_layout_set_before_fonts_were_added_is_not_kept_after() {
    let fonts = Fonts::for_tests();
    let shaper = Shaper::new(fonts.clone());
    let style = TextStyle::body();
    let options = Options::default();
    // A thread lays the text out before the font arrives ...
    let before = fonts.generation();
    let stale = shaper.layout("Hello", &style, &options, None, 1.0);
    let bytes: &[u8] = include_bytes!("../testdata/JetBrainsMono-Subset.ttf");
    assert_eq!(fonts.add(Arc::from(bytes)), ["JetBrains Mono"]);
    // ... another empties the cache for the new fonts ...
    let _ = shaper.layout("Other", &style, &options, None, 1.0);
    // ... and the first keeps its layout only after that.
    shaper.keep(Key::new("Hello", &style, &options, None, 1.0), Arc::clone(&stale), before);
    let fresh = shaper.layout("Hello", &style, &options, None, 1.0);
    assert!(!Arc::ptr_eq(&stale, &fresh), "the layout from before the font is not kept");
}

/// Texts of every kind the shaper sets: wrapped, trimmed every way, right
/// to left, mixed, in each role.
fn requests() -> Vec<(String, TextStyle, Options, Option<f64>, f64)> {
    let texts = [
        "Hello",
        "The quick brown fox jumps over the lazy dog",
        "Quarterly report draft 3.pdf",
        "مرحبا بالعالم",
        BASMALA,
        "Read لا more, then ٠١٢٣",
        "e\u{301}e\u{301}e\u{301} done",
        "",
        "first\nsecond",
    ];
    let styles = [TextStyle::body(), TextStyle::mono(), TextStyle::display(), TextStyle::caption()];
    let options = [
        Options::default(),
        one_line(Truncate::End),
        one_line(Truncate::Middle),
        one_line(Truncate::Start),
        Options { direction: Direction::RightToLeft, max_lines: Some(2), ..Options::default() },
        Options { align: TextAlign::Center, language: Some("ar".into()), ..Options::default() },
    ];
    let mut requests = Vec::new();
    for (at, text) in texts.iter().enumerate() {
        for style in &styles {
            for (number, options) in options.iter().enumerate() {
                let width = [None, Some(40.0), Some(90.0)][(at + number) % 3];
                let scale = [1.0, 1.5, 2.0][number % 3];
                requests.push(((*text).to_owned(), style.clone(), options.clone(), width, scale));
            }
        }
    }
    requests
}

#[test]
fn any_number_of_workers_lay_out_alike() {
    let requests = requests();
    let pictures = |workers: &dyn TileWorkers| -> Vec<String> {
        // Fonts of their own, so no worker count finds faces read by
        // another.
        let shaper = shaper();
        let requests: Vec<Request<'_>> = requests
            .iter()
            .map(|(text, style, options, width, scale)| Request {
                text,
                style,
                options,
                width: *width,
                scale: *scale,
            })
            .collect();
        shaper.layout_many(&requests, workers).iter().map(|laid| picture(laid)).collect()
    };
    let one = pictures(&Threads(1));
    assert_eq!(one.len(), requests.len());
    assert_eq!(one, pictures(&Threads(2)));
    assert_eq!(one, pictures(&Threads(8)));
    // Laid out one at a time, in reverse, they are the same again.
    let shaper = shaper();
    let mut alone: Vec<String> = requests
        .iter()
        .rev()
        .map(|(text, style, options, width, scale)| {
            picture(&shaper.layout(text, style, options, *width, *scale))
        })
        .collect();
    alone.reverse();
    assert_eq!(one, alone);
}

#[test]
fn many_at_once_use_and_fill_the_cache() {
    let shaper = shaper();
    let style = TextStyle::body();
    let options = Options::default();
    let kept = shaper.layout("Hello", &style, &options, None, 1.0);
    let request =
        |text| Request { text, style: &style, options: &options, width: None, scale: 1.0 };
    let laid = shaper.layout_many(&[request("Hello"), request("World")], &Threads(2));
    assert!(Arc::ptr_eq(&kept, &laid[0]));
    assert!(Arc::ptr_eq(&laid[1], &shaper.layout("World", &style, &options, None, 1.0)));
}

/// Workers that run no piece at all.
struct Idle;

impl TileWorkers for Idle {
    fn run(&self, _pieces: usize, _piece: &(dyn Fn(usize) + Sync)) {}
}

#[test]
fn pieces_the_workers_leave_undone_are_laid_out_anyway() {
    let style = TextStyle::body();
    let options = Options::default();
    let request =
        |text| Request { text, style: &style, options: &options, width: None, scale: 1.0 };
    let laid = shaper().layout_many(&[request("Hello"), request("World")], &Idle);
    assert_eq!(laid.len(), 2);
    assert_eq!(picture(&laid[0]), picture(&lay("Hello", &style, &options, None)));
    assert_eq!(picture(&laid[1]), picture(&lay("World", &style, &options, None)));
}

#[test]
fn a_size_scales_the_line_height() {
    let style = TextStyle::body().size(26.0);
    assert_close(style.line_height().into(), 38.0);
    let laid = lay("Hello", &style, &Options::default(), None);
    assert_close(laid.size().height, 38.0);
    assert_close(laid.size().width, 2.0 * 31.538);
    assert_eq!(TextStyle::body().size(f32::NAN), TextStyle::body());
    assert_close(TextStyle::body().size(1e9).text_size().into(), 2048.0);
    assert_ne!(TextStyle::body().size(13.5), TextStyle::body());
}

#[test]
fn equal_styles_hash_alike() {
    use std::hash::{BuildHasher, RandomState};
    let state = RandomState::new();
    let body = TextStyle::body();
    assert_eq!(state.hash_one(&body), state.hash_one(TextStyle::body().size(13.0)));
    assert_eq!(body, TextStyle::body().size(13.0));
    assert_ne!(body, TextStyle::body().numerals(Numerals::Tabular));
    assert_ne!(body, TextStyle::body().font("JetBrains Mono"));
}

#[test]
fn fonts_shapers_and_layouts_are_shared_between_threads() {
    fn shared<T: Send + Sync>() {}
    fn cloned<T: Clone>() {}
    shared::<Fonts>();
    shared::<Shaper>();
    shared::<Laid>();
    cloned::<Fonts>();
    cloned::<Shaper>();
}

/// What a page keeps of `laid`: each run's glyphs as the letters they stand
/// for.
fn spelled(laid: &Laid) -> Vec<Vec<String>> {
    let mut scene = Scene::for_paper(4.0);
    let mut painter = Painter::new(&mut scene, EVERYWHERE);
    laid.paint(&mut painter, Point::new(0.0, 0.0), Color::rgb8(0, 0, 0), Antialias::Gray);
    let run = |part: Part<'_>| {
        let Part::Glyphs(glyphs) = part else { panic!("{part:?}") };
        let (text, of) = glyphs.letters().expect("a page's glyphs have letters");
        assert_eq!(of.len(), glyphs.glyphs().len());
        of.iter().map(|range| text[range.clone()].to_owned()).collect()
    };
    scene.parts().map(run).collect()
}

#[test]
fn a_few_lines_of_a_text_are_drawn_where_they_are_in_the_whole() {
    let laid = lay("A long line about a lake", &TextStyle::body(), &Options::default(), Some(60.0));
    let last = laid.lines().len() - 1;
    assert!(last >= 2, "{:?}", laid.lines());
    let places = |lines: Range<usize>| {
        let mut scene = Scene::for_paper(4.0);
        let mut painter = Painter::new(&mut scene, EVERYWHERE);
        let (at, black) = (Point::new(5.0, 5.0), Color::rgb8(0, 0, 0));
        laid.paint_lines(&mut painter, lines, at, black, Antialias::Gray);
        let mut places = Vec::new();
        for part in scene.parts() {
            let Part::Glyphs(glyphs) = part else { panic!("{part:?}") };
            places.extend(glyphs.glyphs().iter().map(|glyph| (glyph.id, glyph.x, glyph.y)));
        }
        places
    };
    let pieces = [places(0..1), places(1..last), places(last..last + 1)];
    assert!(pieces.iter().all(|piece| !piece.is_empty()));
    assert_eq!(pieces.concat(), places(0..last + 1));
}

#[test]
fn a_shaper_apart_has_the_fonts_and_a_cache_of_its_own() {
    let shaper = Shaper::new(Fonts::for_tests());
    let apart = shaper.apart();
    let lay = |shaper: &Shaper| {
        shaper.layout("Lake", &TextStyle::body(), &Options::default(), None, 1.0).size()
    };
    let size = lay(&apart);
    assert_eq!(shaper.cached_bytes(), (0, 0));
    assert_eq!(lay(&shaper), size);
}

#[test]
fn a_page_keeps_the_letters_each_glyph_stands_for() {
    let laid = lay("Duke, 7\u{301}", &TextStyle::body(), &Options::default(), None);
    let all = spelled(&laid).concat().concat();
    // The accent is a glyph of its own, which stands for the whole letter.
    assert!(all.starts_with("Duke, 7\u{301}"), "{all:?}");

    let laid = lay(BASMALA, &TextStyle::body(), &Options::default(), None);
    let name = &BASMALA[LIGATURE];
    assert!(spelled(&laid).concat().iter().any(|letters| letters == name));

    let trimmed = one_line(Truncate::End);
    let laid = lay("A long line about a lake", &TextStyle::body(), &trimmed, Some(60.0));
    let all = spelled(&laid).concat();
    assert_eq!(all.last().map(String::as_str), Some("\u{2026}"), "{all:?}");
    let shown = all.concat();
    let shown = shown.trim_end_matches('\u{2026}');
    assert!("A long line about a lake".starts_with(shown), "{all:?}");
}

#[test]
fn a_sentence_keeps_its_signs_in_a_window_that_reads_the_other_way() {
    let right_to_left = Options { direction: Direction::RightToLeft, ..Options::default() };
    let body = TextStyle::body();
    // Its lines start at the right, and it reads as it does anywhere.
    let text = "Page 1 of 2.";
    let laid = lay(text, &body, &right_to_left, Some(300.0));
    let dot = laid.range_rects(11..12)[0];
    assert_close(dot.origin.x + dot.size.width, 300.0);
    assert!(left(&laid, 0..1) < left(&laid, 5..6) && left(&laid, 5..6) < left(&laid, 10..11));
    assert!(!laid.right_to_left());
    // A space that hangs is past the line's end, which is its right.
    let laid = lay("Page ", &body, &right_to_left, Some(300.0));
    let last = laid.range_rects(3..4)[0];
    assert_close(last.origin.x + last.size.width, 300.0);
    // Too long for its line, it is trimmed at its own end: only the room that
    // is left over is before it, and that is less than a letter.
    let options = Options { max_lines: Some(1), ..right_to_left.clone() };
    let laid = lay(text, &body, &options, Some(40.0));
    assert!(laid.truncated());
    assert!(left(&laid, 0..1) < laid.range_rects(0..1)[0].size.width);
    // Hebrew does the same in an English window.
    let laid = lay("שלום.", &body, &Options::default(), Some(300.0));
    assert!(laid.right_to_left());
    assert_close(laid.range_rects(8..9)[0].origin.x, 0.0);
    // Digits have no direction, and read as the window does.
    assert!(lay("1,137", &body, &right_to_left, None).right_to_left());
}

#[test]
fn a_paragraph_of_a_document_starts_where_its_letters_do() {
    let options = Options { direction: Direction::RightToLeft, ..Options::default() };
    let text = "Lake trip.";
    let laid = lay(text, &TextStyle::body(), &options.for_paragraph(text), Some(300.0));
    assert_close(left(&laid, 0..1), 0.0);
    assert_eq!(*options.for_paragraph("3."), options);
}

#[test]
fn code_in_a_sentence_is_in_the_fixed_width_family_with_room_beside_it() {
    let text = "Type ls now";
    let plain = lay(text, &TextStyle::body(), &Options::default(), None);
    assert_eq!(plain.families.iter().map(|name| &**name).collect::<Vec<_>>(), [UI_FAMILY]);
    // The room is behind the blank before the code and behind its last letter.
    let parts = Parts {
        mono: std::iter::once(5..7).collect(),
        room: vec![(4, 5), (6, 5)],
        ..Parts::default()
    };
    let laid = lay(text, &TextStyle::body(), &Options { parts, ..Options::default() }, None);
    let families: Vec<&str> = laid.families.iter().map(|name| &**name).collect();
    assert_eq!(families, [UI_FAMILY, MONO_FAMILY, UI_FAMILY]);
    let start = |laid: &Laid, range| laid.range_rects(range)[0].left();
    assert!((start(&laid, 5..6) - start(&plain, 5..6) - 5.0).abs() < 0.1);
    let code = laid.range_rects(5..7)[0];
    assert!((code.right() - start(&laid, 7..8)).abs() < 0.1, "the room is the last letter's");
}

#[test]
fn slanted_letters_lean_where_the_family_has_no_italics() {
    let text = "l and l";
    let parts = Parts { slanted: std::iter::once(6..7).collect(), ..Parts::default() };
    let laid = lay(text, &TextStyle::body(), &Options { parts, ..Options::default() }, None);
    let plain = lay(text, &TextStyle::body(), &Options::default(), None);
    let ends = |laid: &Laid| laid.range_rects(0..text.len())[0].right();
    assert!((ends(&laid) - ends(&plain)).abs() < 0.1, "the letters are as wide");
    assert_eq!(laid.runs().len(), 2);
    assert_ne!(picture(&laid), picture(&plain));
}
