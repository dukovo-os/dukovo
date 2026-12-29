// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Golden images (section 40.2): scenes drawn through the public painter
//! on the scalar path, compared byte for byte with the PNG files beside
//! this test, at each scale a display has, by one thread and by eight.
//! Every processor and every host draws the same bytes; the best SIMD
//! path a machine has is held within one step a channel of the scalar
//! path.
//!
//! `DUKUI_BLESS=1 cargo test --test golden` writes the images again; a
//! changed image is reviewed as any other change is. A failure leaves
//! what was drawn in Cargo's temporary folder for tests, named in the
//! message. The comparison is `dukui_render::golden`, which apps' own
//! golden tests use too.
#![forbid(unsafe_code)]

use std::path::PathBuf;
use std::sync::Arc;

use dukui_render::color::{Color, ColorSpace};
use dukui_render::geometry::{
    Circle, Line, Path, Point, Rect, RoundedRect, Size, Transform, Vector,
};
use dukui_render::glyph::{Antialias, Font, Glyph, GlyphRun, Subpixel};
use dukui_render::golden::{self, Golden};
use dukui_render::gradient::Gradient;
use dukui_render::icon::IconSet;
use dukui_render::image::{Alpha, Image};
use dukui_render::painter::{Mask, Painter, Shadow};
use dukui_render::scene::{BlendMode, Scene};
use dukui_render::sprite::{Pose, Sprite};
use dukui_render::stroke::{Cap, Join, StrokeStyle};
use dukui_render::tiles::{CallingThread, Renderer};
use skrifa::instance::{LocationRef, Size as FontSize};
use skrifa::{FontRef, MetadataProvider as _};
use vello_common::fearless_simd::Level;

/// The logical size every scene is drawn at.
const WIDTH: f64 = 300.0;
const HEIGHT: f64 = 200.0;

static FONT_DATA: &[u8] = include_bytes!("../testdata/NotoSans-Ascii.ttf");
static COLOR_FONT_DATA: &[u8] = include_bytes!("../testdata/ColrV1-TestGlyphs.ttf");

fn font() -> Font {
    static FONT: std::sync::OnceLock<Font> = std::sync::OnceLock::new();
    FONT.get_or_init(|| Font::new(Arc::new(FONT_DATA), 0).expect("the test font parses")).clone()
}

/// `text` at `size` from `origin` on its baseline, by the font's advances.
fn words(text: &str, size: f32, origin: Point) -> GlyphRun {
    let face = FontRef::new(FONT_DATA).expect("the test font parses");
    let charmap = face.charmap();
    let metrics = face.glyph_metrics(FontSize::new(size), LocationRef::default());
    #[expect(clippy::cast_possible_truncation, reason = "logical pixels fit an f32")]
    let (mut x, y) = (origin.x as f32, origin.y as f32);
    let glyphs = text
        .chars()
        .map(|letter| {
            let id = charmap.map(letter).expect("the test font has the letter");
            let glyph = Glyph { id: id.to_u32(), x, y };
            x += metrics.advance_width(id).unwrap_or(0.0);
            glyph
        })
        .collect();
    GlyphRun::new(font(), size, glyphs)
}

fn rect(x: f64, y: f64, width: f64, height: f64) -> Rect {
    Rect::new(Point::new(x, y), Size::new(width, height))
}

fn whole() -> Rect {
    rect(0.0, 0.0, WIDTH, HEIGHT)
}

/// A checkerboard of 8 by 8 pixels with a translucent corner.
fn checkers() -> Image {
    let mut pixels = Vec::with_capacity(8 * 8 * 4);
    for y in 0..8u8 {
        for x in 0..8u8 {
            let light = (x / 2 + y / 2) % 2 == 0;
            let value = if light { 230 } else { 40 };
            let alpha = if x < 2 && y < 2 { 128 } else { 255 };
            pixels.extend_from_slice(&[value, value / 2 + 60, 200 - value / 2, alpha]);
        }
    }
    Image::new(8, 8, pixels, Alpha::Straight).expect("an 8 by 8 image")
}

/// A window: its shadow, a title bar with a gradient, gray text, a list,
/// an icon, a picture, a focus ring, a translucent blended badge, a
/// blurred disc and a row faded out by a mask.
fn window(painter: &mut Painter<'_>) {
    painter.fill(&whole(), Color::hex("#eef0f4"));
    let frame = RoundedRect::new(rect(20.0, 16.0, 260.0, 168.0), 10.0);
    painter.shadow(
        &frame,
        &Shadow::new(Vector::new(0.0, 4.0), 16.0, Color::srgb(0.0, 0.0, 0.0).with_alpha(0.3)),
    );
    painter.fill(&frame, Color::hex("#ffffff"));
    painter.clip(&frame, |p| {
        let bar = Gradient::linear(
            Point::new(0.0, 16.0),
            Point::new(0.0, 48.0),
            [(0.0, Color::hex("#e9ebf2")), (1.0, Color::hex("#d3d8e4"))],
        )
        .interpolate(ColorSpace::Oklab);
        p.fill(&rect(20.0, 16.0, 260.0, 32.0), bar);
        p.glyphs(
            &words("Files", 13.0, Point::new(36.5, 37.0)),
            Color::hex("#202124"),
            Antialias::Gray,
        );
        for (n, color) in ["#ff5f57", "#febc2e", "#28c840"].into_iter().enumerate() {
            let x = 236.0 + 14.0 * n as f64;
            p.fill(&Circle::new(Point::new(x, 32.0), 5.5), Color::hex(color));
        }
        for (n, name) in ["Documents", "Pictures", "Music", "Downloads"].into_iter().enumerate() {
            let y = 48.0 + 26.0 * n as f64;
            if n % 2 == 1 {
                p.fill(&rect(20.0, y, 260.0, 26.0), Color::hex("#f6f7f9"));
            }
            let mut folder = Path::new();
            folder.move_to(Point::new(32.0, y + 8.0));
            folder.line_to(Point::new(38.0, y + 8.0));
            folder.line_to(Point::new(40.0, y + 10.0));
            folder.line_to(Point::new(48.0, y + 10.0));
            folder.line_to(Point::new(48.0, y + 20.0));
            folder.line_to(Point::new(32.0, y + 20.0));
            folder.close();
            p.fill(&folder, Color::hex("#f0b429"));
            p.stroke(&folder, Color::hex("#b7791f"), &StrokeStyle::new(1.0).join(Join::Round));
            let row = words(name, 12.0, Point::new(56.0, y + 17.5));
            if n == 3 {
                let fade = Gradient::linear(
                    Point::new(56.0, 0.0),
                    Point::new(140.0, 0.0),
                    [
                        (0.0, Color::srgb(1.0, 1.0, 1.0)),
                        (1.0, Color::srgb(1.0, 1.0, 1.0).with_alpha(0.0)),
                    ],
                );
                p.layer(1.0, Some(Mask::gradient(fade)), |p| {
                    p.glyphs(&row, Color::hex("#3c4043"), Antialias::Gray);
                });
            } else {
                p.glyphs(&row, Color::hex("#3c4043"), Antialias::Gray);
            }
        }
        p.image(&checkers(), rect(200.0, 60.0, 50.0, 50.0));
        let ring = RoundedRect::new(rect(196.5, 56.5, 57.0, 57.0), 6.0);
        p.stroke(
            &ring,
            Color::hex("#3b82f6"),
            &StrokeStyle::new(2.0).dashes(&[6.0, 3.0]).cap(Cap::Round),
        );
        p.blend(BlendMode::Multiply, |p| {
            p.opacity(0.8, |p| {
                p.fill(&Circle::new(Point::new(120.0, 70.0), 14.0), Color::hex("#ef4444"));
            });
        });
        p.blur(4.0, |p| {
            p.fill(&Circle::new(Point::new(230.0, 150.0), 16.0), Color::hex("#8b5cf6"));
        });
        p.transform(
            Transform::rotate(-0.2).then(&Transform::translate(Vector::new(150.0, 160.0))),
            |p| {
                p.glyphs(
                    &words("turned", 11.0, Point::new(0.0, 0.0)),
                    Color::hex("#0f766e"),
                    Antialias::Gray,
                );
            },
        );
    });
}

/// Gradients in each color space and a dark ramp, strokes of each cap and
/// join, and the sixteen blend modes.
fn paint(painter: &mut Painter<'_>) {
    painter.fill(&whole(), Color::hex("#ffffff"));
    let ends = [(0.0, Color::hex("#ff0040")), (1.0, Color::hex("#0050ff"))];
    for (n, space) in
        [ColorSpace::Srgb, ColorSpace::LinearSrgb, ColorSpace::Oklab].into_iter().enumerate()
    {
        let y = 8.0 + 18.0 * n as f64;
        let gradient =
            Gradient::linear(Point::new(8.0, 0.0), Point::new(148.0, 0.0), ends).interpolate(space);
        painter.fill(&rect(8.0, y, 140.0, 14.0), gradient);
    }
    let dark = Gradient::linear(
        Point::new(8.0, 0.0),
        Point::new(148.0, 0.0),
        [(0.0, Color::hex("#101418")), (1.0, Color::hex("#1c2026"))],
    );
    painter.fill(&rect(8.0, 64.0, 140.0, 20.0), dark);
    let glow = Gradient::radial(
        Point::new(225.0, 45.0),
        40.0,
        [
            (0.0, Color::hex("#fde68a")),
            (0.6, Color::hex("#f59e0b")),
            (1.0, Color::hex("#f59e0b").with_alpha(0.0)),
        ],
    );
    painter.fill(&Circle::new(Point::new(225.0, 45.0), 40.0), glow);
    let caps = [Cap::Butt, Cap::Round, Cap::Square];
    let joins = [Join::Miter, Join::Round, Join::Bevel];
    for n in 0..3 {
        let x = 16.0 + 46.0 * n as f64;
        let mut zigzag = Path::new();
        zigzag.move_to(Point::new(x, 120.0));
        zigzag.line_to(Point::new(x + 14.0, 96.0));
        zigzag.line_to(Point::new(x + 28.0, 120.0));
        let style = StrokeStyle::new(6.0).cap(caps[n]).join(joins[n]);
        painter.stroke(&zigzag, Color::hex("#334155"), &style);
    }
    painter.stroke(
        &Line::new(Point::new(16.0, 134.5), Point::new(140.0, 134.5)),
        Color::hex("#64748b"),
        &StrokeStyle::new(1.0).dashes(&[4.0, 2.0, 1.0, 2.0]),
    );
    let mut arc = Path::new();
    arc.move_to(Point::new(16.0, 180.0));
    arc.cubic_to(Point::new(40.0, 140.0), Point::new(100.0, 200.0), Point::new(140.0, 150.0));
    painter.stroke(
        &arc,
        Color::hex("#db2777").with_alpha(0.7),
        &StrokeStyle::new(3.5).cap(Cap::Round),
    );
    let base = Gradient::linear(
        Point::new(160.0, 0.0),
        Point::new(292.0, 0.0),
        [(0.0, Color::hex("#22d3ee")), (1.0, Color::hex("#a3e635"))],
    );
    painter.fill(&rect(160.0, 96.0, 132.0, 96.0), base);
    let modes = [
        BlendMode::Normal,
        BlendMode::Multiply,
        BlendMode::Screen,
        BlendMode::Overlay,
        BlendMode::Darken,
        BlendMode::Lighten,
        BlendMode::ColorDodge,
        BlendMode::ColorBurn,
        BlendMode::SoftLight,
        BlendMode::HardLight,
        BlendMode::Difference,
        BlendMode::Exclusion,
        BlendMode::Hue,
        BlendMode::Saturation,
        BlendMode::Color,
        BlendMode::Luminosity,
    ];
    for (n, mode) in modes.into_iter().enumerate() {
        let (column, row) = ((n % 4) as f64, (n / 4) as f64);
        let cell = rect(164.0 + 32.0 * column, 100.0 + 23.0 * row, 28.0, 19.0);
        painter.blend(mode, |p| {
            p.fill(&RoundedRect::new(cell, 4.0), Color::hex("#9333ea").with_alpha(0.85));
        });
    }
}

/// LCD text on white and on a tint, at the sizes body text is set in.
fn lcd(painter: &mut Painter<'_>) {
    painter.fill(&whole(), Color::hex("#ffffff"));
    painter.fill(&rect(0.0, 120.0, WIDTH, 80.0), Color::hex("#eaf2ff"));
    let order = Antialias::Lcd(Subpixel::HorizontalRgb);
    for (n, size) in [10.0, 12.0, 14.0, 18.0].into_iter().enumerate() {
        let y = 22.0 + 26.0 * n as f64;
        let line = words("The quick brown fox jumps 0123", size, Point::new(10.25, y));
        painter.glyphs(&line, Color::hex("#111111"), order);
    }
    let tinted = words("Blue on a tint, BGR stripes", 13.0, Point::new(10.0, 150.0));
    painter.glyphs(&tinted, Color::hex("#1d4ed8"), Antialias::Lcd(Subpixel::HorizontalBgr));
    let mono =
        words("on whole pixels: iiiii lllll", 12.0, Point::new(10.6, 178.0)).on_whole_pixels();
    painter.glyphs(&mono, Color::hex("#111111"), order);
}

/// A sprite in every pose over a sky: as it is, turned, sized, tinted, faded
/// and as light; cut by a clip, and inside a faded group, where it goes
/// another way to its pixels.
fn sprites(painter: &mut Painter<'_>) {
    painter.backdrop("sky", |painter| {
        let sky = Gradient::linear(
            Point::new(0.0, 0.0),
            Point::new(0.0, HEIGHT),
            [(0.0, Color::hex("#0b1020")), (1.0, Color::hex("#39508c"))],
        );
        painter.fill(&whole(), sky);
    });
    let star = Sprite::draw(Size::new(48.0, 40.0), painter.scale(), |painter| {
        let glow = Gradient::radial(
            Point::new(24.0, 20.0),
            20.0,
            [(0.0, Color::hex("#ff9a3c").with_alpha(0.8)), (1.0, Color::hex("#ff9a3c00"))],
        );
        painter.fill(&painter.visible(), glow);
        painter.fill(&RoundedRect::new(rect(12.0, 14.0, 24.0, 12.0), 3.0), Color::hex("#ffe3a8"));
        painter.fill(&Circle::new(Point::new(31.0, 20.0), 3.0), Color::hex("#a03020"));
    });
    painter.fill(&rect(0.0, 90.0, WIDTH, 24.0), Color::hex("#e8e2d0"));
    for column in 0..6 {
        let (across, turn) = (f64::from(column) * 50.0 + 25.0, f64::from(column) * 0.5);
        let at = |y: f64| Pose::at(Point::new(across, y)).turned(turn);
        painter.sprite(&star, Point::new(across + 0.4, 24.0));
        painter.sprite(&star, at(66.0).sized(0.3 + 0.25 * f64::from(column)));
        painter.sprite(&star, at(102.0).tinted(Color::hex("#80c0ff")));
        painter.sprite(&star, at(138.0).as_light().faded(1.0 - 0.15 * column as f32));
    }
    painter.clip(&rect(10.0, 160.0, 130.0, 22.0), |painter| {
        painter.sprite(&star, Pose::at(Point::new(40.0, 170.0)).sized(1.4));
        painter.sprite(&star, Pose::at(Point::new(130.0, 170.0)).turned(-0.6));
    });
    painter.opacity(0.5, |painter| {
        painter.sprite(&star, Pose::at(Point::new(200.0, 172.0)).turned(0.3));
        painter.sprite(&star, Pose::at(Point::new(220.0, 176.0)).as_light());
        painter.fill(&Circle::new(Point::new(250.0, 172.0), 14.0), Color::hex("#50e0a0"));
    });
}

/// A few icons of each drawn size and kind, in a row for each size, placed
/// from the start of the window as a right-to-left window does when `rtl`,
/// with the pointing ones mirrored. None has a rotated part, so every
/// host's trigonometry gives the same bytes.
fn icons(painter: &mut Painter<'_>, rtl: bool) {
    static SET: std::sync::OnceLock<IconSet> = std::sync::OnceLock::new();
    let set = SET.get_or_init(IconSet::for_tests);
    painter.fill(&whole(), Color::hex("#f4f6f9"));
    let rows: [(&[&str], f64, f64); 4] = [
        (
            &["folder", "text-x-javascript", "user-trash", "audio-headphones", "dialog-warning"],
            48.0,
            8.0,
        ),
        (&["go-previous", "go-next", "edit-undo", "edit-redo", "folder-copy"], 32.0, 68.0),
        (
            &["go-previous", "go-next", "edit-find", "list-add", "document-save", "lock"],
            24.0,
            112.0,
        ),
        (
            &["go-previous", "go-next", "edit-find", "list-add", "document-save", "lock"],
            16.0,
            148.0,
        ),
    ];
    for (names, side, top) in rows {
        for (n, name) in names.iter().enumerate() {
            let icon = set.get(name).expect("the set has the icon");
            let step = side + 12.0;
            let along = 12.0 + step * n as f64;
            let left = if rtl { WIDTH - along - side } else { along };
            let place = rect(left, top, side, side);
            if rtl && icon.mirrors() {
                painter.icon_mirrored(icon, place);
            } else {
                painter.icon(icon, place);
            }
        }
    }
}

fn icons_left_to_right(painter: &mut Painter<'_>) {
    icons(painter, false);
}

fn icons_right_to_left(painter: &mut Painter<'_>) {
    icons(painter, true);
}

/// A line of color glyphs of the COLR test face, in the text's color (the
/// one that draws as itself where the glyph asks for it), beside plain
/// text: layers (version 0), linear, radial and sweep gradients, a
/// transform, clips, a composite mode and the text color as a paint.
fn color_text(painter: &mut Painter<'_>) {
    static COLOR: std::sync::OnceLock<Font> = std::sync::OnceLock::new();
    let font = COLOR
        .get_or_init(|| Font::new(Arc::new(COLOR_FONT_DATA), 0).expect("the color font parses"))
        .clone();
    let face = FontRef::new(COLOR_FONT_DATA).expect("the color font parses");
    let charmap = face.charmap();
    painter.fill(&whole(), Color::hex("#f4f1ea"));
    let rows: [(&[u32], f32, f64, f64); 3] = [
        (&[0xf0e00, 0xf0e01, 0xf0500, 0xf0503, 0xf0204, 0xf0b06], 40.0, 8.0, 46.0),
        (&[0xf0300, 0xf0600, 0xf0803, 0xf0a0d, 0xf0c04, 0xf0c0a, 0xf0d00], 28.0, 8.0, 96.0),
        (&[0xf0e00, 0xf0500, 0xf0b06, 0xf0e01], 17.0, 8.25, 134.0),
    ];
    for (codes, size, x, y) in rows {
        let mut pen = x;
        let glyphs = codes
            .iter()
            .map(|&code| {
                let id = charmap
                    .map(char::from_u32(code).expect("a code point"))
                    .expect("the color face has the glyph");
                let glyph = Glyph { id: id.to_u32(), x: pen as f32, y: y as f32 };
                pen += f64::from(size) * 1.1;
                glyph
            })
            .collect();
        painter.glyphs(
            &GlyphRun::new(font.clone(), size, glyphs),
            Color::hex("#1d4ed8"),
            Antialias::Gray,
        );
    }
    painter.glyphs(
        &words("Plain text beside color glyphs", 13.0, Point::new(8.0, 170.0)),
        Color::hex("#202124"),
        Antialias::Gray,
    );
    let lcd = words("LCD text takes gray strikes", 13.0, Point::new(8.0, 190.0));
    painter.glyphs(&lcd, Color::hex("#202124"), Antialias::Lcd(Subpixel::HorizontalRgb));
}

type Draw = fn(&mut Painter<'_>);

/// Each scene, with the scales its golden images are taken at. LCD text
/// becomes gray at 1.5, which the window already shows.
const SCENES: [(&str, Draw, &[f64]); 7] = [
    ("window", window, &[1.0, 1.25, 1.5, 2.0]),
    ("paint", paint, &[1.0, 1.25, 1.5, 2.0]),
    ("lcd", lcd, &[1.0, 1.25]),
    ("sprites", sprites, &[1.0, 1.25, 2.0]),
    ("color-text", color_text, &[1.0, 1.25, 1.5, 2.0]),
    ("icons-ltr", icons_left_to_right, &[1.0, 2.0]),
    ("icons-rtl", icons_right_to_left, &[1.0, 2.0]),
];

/// The scene `draw` paints at `scale`.
fn scene_of(draw: Draw, scale: f64) -> Scene {
    let mut scene = Scene::new(scale);
    draw(&mut Painter::new(&mut scene, whole()));
    scene
}

#[test]
fn scenes_match_their_golden_images() {
    let mut golden = Golden::new(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden"),
        env!("CARGO_TARGET_TMPDIR"),
    );
    for (name, draw, scales) in SCENES {
        for &scale in scales {
            let name = format!("{name}@{scale}x");
            golden.check(&name, &scene_of(draw, scale), (WIDTH, HEIGHT), &[8]);
        }
    }
    golden.finish();
}

#[test]
fn the_machines_simd_path_stays_within_a_step_of_the_scalar_path() {
    let (scalar, simd) = (Renderer::with_level(Level::fallback()), Renderer::new());
    for (name, draw, _) in SCENES {
        let scene = scene_of(draw, 1.25);
        let expected = golden::draw(&scene, WIDTH, HEIGHT, &scalar, &CallingThread).data;
        let got = golden::draw(&scene, WIDTH, HEIGHT, &simd, &CallingThread).data;
        let worst = expected.iter().zip(&got).map(|(a, b)| a.abs_diff(*b)).max().unwrap_or(0);
        assert!(worst <= 1, "{name}: a channel differs by {worst}");
    }
}
