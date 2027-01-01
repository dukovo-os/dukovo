// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::iter;
use std::sync::Arc;

use dukui_render::color::Color;
use dukui_render::geometry::{Circle, Point, Rect, RoundedRect, Size, Transform, Vector};
use dukui_render::glyph::{Antialias, Font, Glyph, GlyphRun};
use dukui_render::gradient::Gradient;
use dukui_render::image::{Alpha, Image};
use dukui_render::painter::{Mask, Painter, Shadow};
use dukui_render::paper::{Part, Tag};
use dukui_render::scene::{BlendMode, Scene};
use dukui_render::sprite::Sprite;
use dukui_text::{Direction, Fonts, Options, Shaper, TextStyle};
use krilla::configure::{Accessibility, ConfigurationBuilder};

use crate::font::tests::{coords, varied};
use crate::read::Pdf;
use crate::{About, Document, Error, MadeAt, Page, Placed, SCALE, unless_it_panics};

const LETTER: Size = Size::new(612.0, 792.0);
const BLACK: Color = Color::rgb8(0x1b, 0x24, 0x30);
const BLUE: Color = Color::rgb8(0x2f, 0x6f, 0xb5);

/// A font whose glyphs are painted in colors of their own.
const COLORS: &[u8] = include_bytes!("../../dukui-render/testdata/ColrV1-TestGlyphs.ttf");

/// Draws text on pages, each in the fonts of DukUI's tests.
struct Pen {
    shaper: Shaper,
}

impl Pen {
    fn new() -> Pen {
        Pen { shaper: Shaper::new(Fonts::for_tests()) }
    }

    fn text(&self, painter: &mut Painter<'_>, text: &str, style: &TextStyle, at: Point) {
        self.text_with(painter, text, style, at, &Options::default());
    }

    fn text_with(
        &self,
        painter: &mut Painter<'_>,
        text: &str,
        style: &TextStyle,
        at: Point,
        options: &Options,
    ) {
        let laid = self.shaper.layout(text, style, options, Some(400.0), SCALE);
        laid.paint(painter, at, BLACK, Antialias::Gray);
    }
}

fn whole(size: Size) -> Rect {
    Rect::new(Point::new(0.0, 0.0), size)
}

fn drawn(draw: impl FnOnce(&mut Painter<'_>)) -> Scene {
    let mut scene = Scene::for_paper(SCALE);
    draw(&mut Painter::new(&mut scene, whole(LETTER)));
    scene
}

fn about() -> About {
    About { title: "Lake trip".into(), language: "en-US".into(), ..About::default() }
}

fn placed(scene: &Scene) -> Placed<'_> {
    Placed { scene, size: LETTER, at: Point::new(0.0, 0.0), scale: 1.0 }
}

/// The file of `scenes`, a page each.
fn written(scenes: &[&Scene]) -> Vec<u8> {
    let mut document = Document::new(about());
    for scene in scenes {
        let page = Page { size: LETTER, gray: false, scenes: &[placed(scene)] };
        document.page(&page).unwrap();
    }
    document.finish().unwrap()
}

/// A page with a heading, a paragraph, a list, a table, a picture and a
/// number, each told what it is.
fn told(pen: &Pen) -> Scene {
    let at = |down: f64| Point::new(72.0, down);
    let body = TextStyle::body();
    drawn(|painter| {
        painter.fill(&whole(LETTER), Color::rgb8(255, 255, 255));
        painter.tagged(Tag::Heading(1), None, |painter| {
            pen.text(painter, "Lake trip", &TextStyle::heading(), at(72.0));
        });
        painter.tagged(Tag::Paragraph, None, |painter| {
            pen.text(painter, "Bring the blue tent.", &body, at(110.0));
        });
        painter.tagged(Tag::List, None, |painter| {
            for (row, item) in ["Duke's bed", "The stove"].into_iter().enumerate() {
                let down = 140.0 + 20.0 * row as f64;
                painter.tagged(Tag::Item, None, |painter| {
                    painter.fill(&Circle::new(Point::new(64.0, down + 9.0), 2.0), BLACK);
                    pen.text(painter, item, &body, at(down));
                });
            }
        });
        painter.tagged(Tag::Table, None, |painter| {
            for (row, cells) in [["Who", "Day"], ["Dana", "Friday"]].into_iter().enumerate() {
                painter.tagged(Tag::Row, None, |painter| {
                    for (column, cell) in cells.into_iter().enumerate() {
                        let tag = if row == 0 { Tag::ColumnHeader } else { Tag::Cell };
                        let at = Point::new(72.0 + 80.0 * column as f64, 200.0 + 20.0 * row as f64);
                        painter.tagged(tag, None, |painter| pen.text(painter, cell, &body, at));
                    }
                });
            }
        });
        painter.tagged(Tag::Figure("A lake at noon".into()), None, |painter| {
            painter.fill(&Circle::new(Point::new(300.0, 400.0), 60.0), BLUE);
        });
        painter.tagged(Tag::PageNumber, None, |painter| {
            pen.text(painter, "1", &body, Point::new(300.0, 740.0));
        });
    })
}

const TREE: &str = "\
H1 Lake trip
P Bring the blue tent.
L
  LI
    LBody Duke's bed
  LI
    LBody The stove
Table
  TR
    TH Who
    TH Day
  TR
    TD Dana
    TD Friday
Figure [A lake at noon]
";

#[test]
fn a_page_is_read_back_with_its_text_and_what_each_part_is() {
    let pdf = Pdf::read(&written(&[&told(&Pen::new())]));
    assert_eq!((pdf.pages(), pdf.size(0)), (1, (612.0, 792.0)));
    assert_eq!(pdf.title().as_deref(), Some("Lake trip"));
    assert_eq!(pdf.language().as_deref(), Some("en-US"));
    let lines = ["Lake trip", "Bring the blue tent.", "Duke's bed", "The stove", "Who", "Day"];
    let lines = [&lines[..], &["Dana", "Friday", "1"]].concat();
    assert_eq!(pdf.lines(0), lines);
    assert_eq!(pdf.tree(), TREE);
    assert_eq!(pdf.headings(), ["Lake trip"]);
    assert!(pdf.artifacts(0).contains(&("Pagination".into(), "1".into())));
}

#[test]
fn a_told_page_keeps_the_rules_for_files_that_are_read_aloud() {
    let rules = ConfigurationBuilder::new().with_accessibility_validator(Accessibility::UA1);
    let mut document = Document::configured(about(), rules.finish().unwrap());
    let scene = told(&Pen::new());
    let page = Page { size: LETTER, gray: false, scenes: &[placed(&scene)] };
    document.page(&page).unwrap();
    let written = document.finish();
    assert!(written.is_ok(), "{written:?}");
}

#[test]
fn the_same_pages_give_the_same_bytes_and_a_time_only_when_it_is_given() {
    let pen = Pen::new();
    let scene = told(&pen);
    let once = written(&[&scene, &scene]);
    assert!(once == written(&[&told(&Pen::new()), &told(&pen)]));
    let has = |bytes: &[u8], what: &[u8]| bytes.windows(what.len()).any(|window| window == what);
    assert!(!has(&once, b"CreationDate"));
    let made_at = MadeAt { year: 2026, month: 12, day: 23, hour: 21, minute: 41, second: 0 };
    let mut document = Document::new(About { made_at: Some(made_at), ..about() });
    document.page(&Page { size: LETTER, gray: false, scenes: &[] }).unwrap();
    assert!(has(&document.finish().unwrap(), b"D:20261223214100"));
}

#[test]
fn a_font_is_cut_down_to_what_is_used_at_each_variation() {
    let font = Font::new(Arc::new(varied()), 0).unwrap();
    let pen = Pen::new();
    let glyphs = |text: &str| {
        let laid = pen.shaper.layout(text, &TextStyle::body(), &Options::default(), None, 1.0);
        let mut scene = Scene::for_paper(1.0);
        laid.paint(
            &mut Painter::new(&mut scene, whole(LETTER)),
            Point::default(),
            BLACK,
            Antialias::Gray,
        );
        let glyphs = match scene.parts().next() {
            Some(Part::Glyphs(glyphs)) => glyphs.glyphs().to_vec(),
            other => panic!("{other:?}"),
        };
        let of: Vec<_> = (0..text.len()).map(|at| at..at + 1).collect();
        GlyphRun::new(font.clone(), 13.0, glyphs).standing_for(text.into(), of)
    };
    let scene = drawn(|painter| {
        let mut line = |down: f64, run: GlyphRun| {
            painter.transform(Transform::translate(Vector::new(72.0, down)), |painter| {
                painter.glyphs(&run, BLACK, Antialias::Gray);
            });
        };
        line(72.0, glyphs("Duke"));
        line(100.0, glyphs("Duke").with_coords(coords(700.0, 100.0)));
        line(130.0, glyphs("again").with_coords(coords(700.0, 100.0)));
    });
    let pdf = Pdf::read(&written(&[&scene]));
    let fonts = pdf.fonts();
    assert_eq!(fonts.len(), 2, "{fonts:?}");
    for font in &fonts {
        assert_eq!(font.name.find('+'), Some(6), "{font:?}");
        assert!(font.bytes < 8 * 1024, "{font:?}");
    }
    assert_eq!(pdf.lines(0), ["Duke", "Duke", "again"]);
}

#[test]
fn a_part_that_goes_on_over_the_page_is_one_part() {
    let pen = Pen::new();
    let page = |text: &str| {
        drawn(|painter| {
            painter.tagged(Tag::List, Some(1), |painter| {
                painter.tagged(Tag::Item, Some(2), |painter| {
                    pen.text(painter, text, &TextStyle::body(), Point::new(72.0, 72.0));
                });
            });
        })
    };
    let pdf = Pdf::read(&written(&[&page("One,"), &page("two.")]));
    assert_eq!(pdf.tree(), "L\n  LI\n    LBody One, two.\n");
}

#[test]
fn text_that_nobody_told_of_is_a_paragraph_and_a_line_is_not_read() {
    let pen = Pen::new();
    let scene = drawn(|painter| {
        pen.text(painter, "Total", &TextStyle::body(), Point::new(72.0, 72.0));
        painter.fill(&Rect::new(Point::new(72.0, 92.0), Size::new(100.0, 1.0)), BLACK);
        pen.text(painter, "$42", &TextStyle::body(), Point::new(72.0, 100.0));
    });
    assert_eq!(Pdf::read(&written(&[&scene])).tree(), "P Total\nP $42\n");
}

#[test]
fn right_to_left_text_and_ligatures_keep_their_letters() {
    let pen = Pen::new();
    // The name of God is one glyph for six characters in Noto Sans Arabic.
    let text = "بِسْمِ \u{627}\u{644}\u{644}\u{651}\u{670}\u{647}";
    let options = Options { direction: Direction::RightToLeft, ..Options::default() };
    let scene = drawn(|painter| {
        pen.text_with(painter, text, &TextStyle::body(), Point::new(72.0, 72.0), &options);
    });
    let pdf = Pdf::read(&written(&[&scene]));
    let line = pdf.lines(0).concat();
    assert!(line.contains("\u{627}\u{644}\u{644}\u{651}\u{670}\u{647}"), "{line:?}");
    let sorted = |text: &str| {
        let mut letters: Vec<char> = text.chars().collect();
        letters.sort_unstable();
        letters
    };
    // Drawn left to right, so the last letter comes first.
    assert_eq!(sorted(&line), sorted(text));
}

#[test]
fn the_list_of_headings_has_each_as_it_is_read() {
    let pen = Pen::new();
    let long = "What to pack for the lake, and who brings the stove, the tent and the maps";
    let mixed = "\u{627}\u{644}\u{644} Duke \u{647}";
    let options = Options { direction: Direction::RightToLeft, ..Options::default() };
    let scene = drawn(|painter| {
        let heading = TextStyle::heading();
        painter.tagged(Tag::Heading(0), None, |painter| {
            pen.text(painter, long, &heading, Point::new(72.0, 72.0));
        });
        painter.tagged(Tag::Heading(2), None, |painter| {
            pen.text_with(painter, mixed, &heading, Point::new(72.0, 200.0), &options);
        });
        painter.tagged(Tag::Heading(2), None, |painter| {
            for (at, text) in ["One ", "and ", "two"].into_iter().enumerate() {
                pen.text(painter, text, &heading, Point::new(72.0 + 60.0 * at as f64, 300.0));
            }
        });
    });
    let pdf = Pdf::read(&written(&[&scene]));
    assert!(pdf.lines(0).len() > 5, "the first one takes two lines");
    assert_eq!(pdf.headings(), [long, mixed, "One and two"]);
}

#[test]
fn what_a_clip_of_nothing_holds_does_not_show() {
    let pen = Pen::new();
    let line = |painter: &mut Painter<'_>, text: &str, down: f64| {
        pen.text(painter, text, &TextStyle::body(), Point::new(72.0, down));
    };
    let closed = Rect::new(Point::new(72.0, 90.0), Size::new(400.0, 0.0));
    let scene = drawn(|painter| {
        line(painter, "Shown", 72.0);
        painter.clip(&closed, |painter| {
            painter.layer(0.5, None, |painter| line(painter, "Hidden", 90.0));
            painter.fill(&whole(LETTER), BLUE);
        });
        painter.fill(&closed, BLUE);
        line(painter, "Below", 90.0);
    });
    let pdf = Pdf::read(&written(&[&scene]));
    assert_eq!(
        (pdf.lines(0), pdf.drawn(0)),
        (vec!["Shown".to_owned(), "Below".to_owned()], (0, 0))
    );
}

#[test]
fn turned_and_very_large_text_is_text() {
    let pen = Pen::new();
    let scene = drawn(|painter| {
        let turned = Transform::rotate(-0.3).then(&Transform::translate(Vector::new(72.0, 400.0)));
        painter.transform(turned, |painter| {
            pen.text(painter, "Draft", &TextStyle::body().size(150.0), Point::new(0.0, 0.0));
        });
    });
    let pdf = Pdf::read(&written(&[&scene]));
    assert_eq!((pdf.lines(0), pdf.drawn(0)), (vec!["Draft".to_owned()], (0, 0)));
}

#[test]
fn groups_shadows_and_pictures_are_written() {
    let pen = Pen::new();
    let pixels = [[255, 0, 0, 255], [0, 0, 255, 255]].concat();
    let image = Image::new(2, 1, pixels, Alpha::Straight).unwrap();
    let card = RoundedRect::new(Rect::new(Point::new(72.0, 72.0), Size::new(200.0, 100.0)), 8.0);
    let sky = Gradient::linear(
        Point::new(0.0, 72.0),
        Point::new(0.0, 172.0),
        [(0.0, BLUE), (1.0, BLUE.with_alpha(0.0))],
    );
    let dot = Sprite::draw(Size::new(20.0, 20.0), SCALE, |painter| {
        painter.fill(&Circle::new(Point::new(10.0, 10.0), 10.0), BLUE);
    });
    let scene = drawn(|painter| {
        painter.shadow(&card, &Shadow::new(Vector::new(0.0, 3.0), 9.0, BLACK.with_alpha(0.5)));
        painter.fill(&card, sky.clone());
        painter.clip(&card, |painter| {
            painter.image(&image, Rect::new(Point::new(80.0, 80.0), Size::new(20.0, 10.0)));
        });
        let mask = Mask::gradient(sky);
        painter.layer(0.5, Some(mask), |painter| {
            pen.text(painter, "Faded", &TextStyle::body(), Point::new(80.0, 120.0));
        });
        painter.blend(BlendMode::Multiply, |painter| painter.fill(&card, BLUE));
        painter.blur(2.0, |painter| {
            painter.fill(&Circle::new(Point::new(300.0, 300.0), 20.0), BLUE);
        });
        painter.sprite(&dot, Point::new(300.0, 400.0));
    });
    let pdf = Pdf::read(&written(&[&scene]));
    assert_eq!(pdf.lines(0), ["Faded"]);
    assert_eq!(pdf.tree(), "P Faded\n");
    // The shadow, the picture, the blur and the sprite; the card, twice.
    assert_eq!(pdf.drawn(0), (2, 4));
}

#[test]
fn a_page_in_gray_has_no_color() {
    let scene = drawn(|painter| {
        painter.fill(&whole(Size::new(100.0, 100.0)), Color::rgb8(255, 0, 0));
    });
    let mut document = Document::new(about());
    document.page(&Page { size: LETTER, gray: true, scenes: &[placed(&scene)] }).unwrap();
    let mut plain = Document::new(about());
    plain.page(&Page { size: LETTER, gray: false, scenes: &[placed(&scene)] }).unwrap();
    let gray = |document: Document| Pdf::read(&document.finish().unwrap()).gray(0);
    assert_eq!((gray(document), gray(plain)), (true, false));
}

#[test]
fn a_picture_and_an_emoji_are_gray_on_a_gray_page() {
    let colors = Font::new(Arc::new(COLORS), 0).unwrap();
    let glyph = Glyph { id: 10, x: 0.0, y: 0.0 };
    let emoji = GlyphRun::new(colors, 40.0, vec![glyph])
        .standing_for("*".into(), iter::once(0..1).collect::<Vec<_>>());
    let red = Image::new(1, 1, vec![255, 0, 0, 255], Alpha::Straight).unwrap();
    let scene = drawn(|painter| {
        painter.image(&red, whole(Size::new(20.0, 20.0)));
        painter.transform(Transform::translate(Vector::new(72.0, 100.0)), |painter| {
            painter.glyphs(&emoji, BLACK, Antialias::Gray);
        });
    });
    let file = |gray| {
        let mut document = Document::new(about());
        document.page(&Page { size: LETTER, gray, scenes: &[placed(&scene)] }).unwrap();
        Pdf::read(&document.finish().unwrap())
    };
    let (gray, plain) = (file(true), file(false));
    // The emoji is a picture in gray, which still says what it is.
    assert_eq!((gray.drawn(0).1, plain.drawn(0).1), (2, 1));
    assert_eq!((gray.gray(0), plain.lines(0)), (true, vec!["*".to_owned()]));
    assert_eq!(gray.tree(), "P *\n");
}

#[test]
fn a_font_that_names_a_color_it_does_not_have_draws_its_glyphs_in_one() {
    // The palette's list is cut to its first color: how many there are
    // is the fourth number of the table.
    let mut font = COLORS.to_vec();
    let entry = font.windows(4).position(|tag| tag == b"CPAL").unwrap();
    let table = u32::from_be_bytes(font[entry + 8..entry + 12].try_into().unwrap()) as usize;
    font[table + 6..table + 8].copy_from_slice(&1_u16.to_be_bytes());
    let font = Font::new(Arc::new(font), 0).unwrap();
    let glyphs = (0..40).map(|at| Glyph { id: at, x: 0.0, y: 0.0 }).collect();
    let of: Vec<_> = iter::repeat_n(0..1, 40).collect();
    let run = GlyphRun::new(font, 40.0, glyphs).standing_for("*".into(), of);
    let scene = drawn(|painter| {
        painter.transform(Transform::translate(Vector::new(72.0, 100.0)), |painter| {
            painter.glyphs(&run, BLACK, Antialias::Gray);
        });
    });
    let mut document = Document::new(about());
    document.page(&Page { size: LETTER, gray: false, scenes: &[placed(&scene)] }).unwrap();
    assert_eq!(Pdf::read(&document.finish().unwrap()).pages(), 1);
}

#[test]
fn a_panic_of_krilla_s_is_an_error_also_with_a_page_half_drawn() {
    let drawn = unless_it_panics(|| -> Result<(), Error> {
        let mut document = krilla::Document::new();
        let mut page = document.start_page();
        let mut surface = page.surface();
        surface.push_isolated();
        panic!("a font that makes no sense")
    });
    assert!(matches!(drawn, Err(Error::File(_))));
}

#[test]
fn two_pages_go_on_one_sheet() {
    let pen = Pen::new();
    let page = |text: &str| {
        drawn(|painter| pen.text(painter, text, &TextStyle::body(), Point::new(72.0, 72.0)))
    };
    let (one, two) = (page("One"), page("Two"));
    let half = |scene, left| Placed { scene, size: LETTER, at: Point::new(left, 0.0), scale: 0.5 };
    let mut document = Document::new(about());
    let scenes = [half(&one, 0.0), half(&two, 306.0)];
    document.page(&Page { size: Size::new(612.0, 396.0), gray: false, scenes: &scenes }).unwrap();
    let pdf = Pdf::read(&document.finish().unwrap());
    assert_eq!((pdf.pages(), pdf.lines(0)), (1, vec!["One".to_owned(), "Two".to_owned()]));
}

#[test]
fn a_page_of_no_size_is_refused() {
    for size in [Size::new(0.0, 100.0), Size::new(f64::NAN, 100.0), Size::new(100.0, 20_000.0)] {
        let page = Page { size, gray: false, scenes: &[] };
        assert_eq!(Document::new(about()).page(&page), Err(Error::Size));
    }
}
