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
//! message.
#![forbid(unsafe_code)]

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use dukui_render::color::{Color, ColorSpace};
use dukui_render::geometry::{
    Circle, Line, Path, Point, Rect, RoundedRect, Size, Transform, Vector,
};
use dukui_render::glyph::{Antialias, Font, Glyph, GlyphRun, Subpixel};
use dukui_render::gradient::Gradient;
use dukui_render::image::{Alpha, Image};
use dukui_render::painter::{Mask, Painter, Shadow};
use dukui_render::scene::{BlendMode, Scene};
use dukui_render::stroke::{Cap, Join, StrokeStyle};
use dukui_render::tiles::{CallingThread, Pixels, Renderer, TileWorkers};
use skrifa::instance::{LocationRef, Size as FontSize};
use skrifa::{FontRef, MetadataProvider as _};
use vello_common::fearless_simd::Level;

/// The logical size every scene is drawn at.
const WIDTH: f64 = 300.0;
const HEIGHT: f64 = 200.0;

/// `count` threads taking tiles in turn.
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

static FONT_DATA: &[u8] = include_bytes!("../testdata/NotoSans-Ascii.ttf");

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

type Draw = fn(&mut Painter<'_>);

/// Each scene, with the scales its golden images are taken at. LCD text
/// becomes gray at 1.5, which the window already shows.
const SCENES: [(&str, Draw, &[f64]); 3] = [
    ("window", window, &[1.0, 1.25, 1.5, 2.0]),
    ("paint", paint, &[1.0, 1.25, 1.5, 2.0]),
    ("lcd", lcd, &[1.0, 1.25]),
];

/// The scene `draw` paints at `scale`, drawn by `renderer` on `workers`.
fn drawn(
    draw: Draw,
    scale: f64,
    renderer: &Renderer,
    workers: &dyn TileWorkers,
) -> (u16, u16, Vec<u8>) {
    let mut scene = Scene::new(scale);
    draw(&mut Painter::new(&mut scene, whole()));
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a few hundred pixels"
    )]
    let (width, height) = ((WIDTH * scale).ceil() as u16, (HEIGHT * scale).ceil() as u16);
    let mut data = vec![0; usize::from(width) * usize::from(height) * 4];
    let mut pixels =
        Pixels::new(&mut data, width, height, usize::from(width) * 4).expect("room for the pixels");
    renderer.draw(&scene, &mut pixels, None, workers);
    (width, height, data)
}

fn golden_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden").join(format!("{name}.png"))
}

fn write_png(path: &std::path::Path, width: u16, height: u16, data: &[u8]) {
    let file =
        std::fs::File::create(path).unwrap_or_else(|why| panic!("{}: {why}", path.display()));
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), width.into(), height.into());
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::High);
    encoder
        .write_header()
        .and_then(|mut writer| writer.write_image_data(data))
        .expect("the PNG is written");
}

fn read_png(path: &std::path::Path) -> Option<(u16, u16, Vec<u8>)> {
    let file = std::fs::File::open(path).ok()?;
    let mut reader = png::Decoder::new(std::io::BufReader::new(file)).read_info().ok()?;
    let mut data = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut data).ok()?;
    assert_eq!((info.color_type, info.bit_depth), (png::ColorType::Rgba, png::BitDepth::Eight));
    data.truncate(info.buffer_size());
    Some((u16::try_from(info.width).ok()?, u16::try_from(info.height).ok()?, data))
}

#[test]
fn scenes_match_their_golden_images() {
    let renderer = Renderer::with_level(Level::fallback());
    let bless = std::env::var_os("DUKUI_BLESS").is_some_and(|value| value == "1");
    let mut failures = Vec::new();
    for (name, draw, scales) in SCENES {
        for &scale in scales {
            let name = format!("{name}@{scale}x");
            let (width, height, one) = drawn(draw, scale, &renderer, &CallingThread);
            let (_, _, eight) = drawn(draw, scale, &renderer, &Threads(8));
            assert!(one == eight, "{name}: eight threads drew other bytes than one");
            let path = golden_path(&name);
            if bless {
                write_png(&path, width, height, &one);
                continue;
            }
            if read_png(&path) == Some((width, height, one.clone())) {
                continue;
            }
            let kept = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}.png"));
            write_png(&kept, width, height, &one);
            failures.push(format!(
                "{name}: drawn as {}, not as {}",
                kept.display(),
                path.display()
            ));
        }
    }
    assert!(failures.is_empty(), "{}\nDUKUI_BLESS=1 writes the images again", failures.join("\n"));
}

#[test]
fn the_machines_simd_path_stays_within_a_step_of_the_scalar_path() {
    let (scalar, simd) = (Renderer::with_level(Level::fallback()), Renderer::new());
    for (name, draw, _) in SCENES {
        let (_, _, expected) = drawn(draw, 1.25, &scalar, &CallingThread);
        let (_, _, got) = drawn(draw, 1.25, &simd, &CallingThread);
        let worst = expected.iter().zip(&got).map(|(a, b)| a.abs_diff(*b)).max().unwrap_or(0);
        assert!(worst <= 1, "{name}: a channel differs by {worst}");
    }
}
