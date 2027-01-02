// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::sync::Barrier;
use std::thread;

use skrifa::instance::LocationRef;
use vello_common::peniko::Fill as FillRule;

use super::*;
use crate::scene::{Brush, Fill, Geometry, GroupKind, Item, Scene};
use crate::tiles::{CallingThread, Pixels, Renderer};

static DATA: &[u8] = include_bytes!("../../testdata/NotoSans-Ascii.ttf");

/// Noto Sans' printable ASCII letters, as the golden images use: one font
/// for every test, so they share its glyphs.
pub(crate) fn font() -> Font {
    static FONT: std::sync::OnceLock<Font> = std::sync::OnceLock::new();
    FONT.get_or_init(|| Font::new(Arc::new(DATA), 0).expect("the test font parses")).clone()
}

/// `text` laid out on one line from (`x`, `y`) by the font's advances, as
/// a layout without kerning would.
pub(crate) fn line(font: &Font, size: f32, text: &str, x: f32, y: f32) -> Vec<Glyph> {
    let face = font.face();
    let charmap = face.charmap();
    let metrics = face.glyph_metrics(Size::new(size), LocationRef::default());
    let mut pen = x;
    text.chars()
        .map(|letter| {
            let id = charmap.map(letter).expect("the test font has the letter");
            let glyph = Glyph { id: id.to_u32(), x: pen, y };
            pen += metrics.advance_width(id).unwrap_or(0.0);
            glyph
        })
        .collect()
}

pub(crate) fn run(text: &str, x: f32, y: f32, antialias: Antialias) -> Run {
    let font = font();
    let glyphs = line(&font, 16.0, text, x, y);
    Run {
        font,
        size: 16.0,
        coords: Arc::from([]),
        glyphs: glyphs.into(),
        one_position: false,
        color: AlphaColor::BLACK,
        antialias,
        spelled: None,
    }
}

fn cache() -> GlyphCache {
    GlyphCache::new(Level::fallback())
}

#[test]
fn a_font_that_does_not_parse_is_refused() {
    assert_eq!(Font::new(Arc::new(vec![0u8; 64]), 0).err(), Some(FontError));
    assert_eq!(Font::new(Arc::new(DATA), 1).err(), Some(FontError), "the file holds one face");
}

#[test]
fn fonts_are_equal_only_to_themselves() {
    let first = font();
    let second = Font::new(Arc::new(DATA), 0).unwrap();
    assert_eq!(first, first.clone());
    assert_ne!(first, second, "fonts made apart are cached apart");
}

#[test]
fn a_glyph_is_rasterized_once_and_shared() {
    let cache = cache();
    let run = run("H", 10.0, 20.0, Antialias::Gray);
    let (once, again) = (cache.place(&run, 1.0), cache.place(&run, 1.0));
    assert!(Arc::ptr_eq(&once[0].coverage, &again[0].coverage));
    let coverage = &once[0].coverage;
    assert_eq!(coverage.depth, 1);
    assert_eq!(coverage.values.len(), usize::from(coverage.width) * usize::from(coverage.height));
    assert!(coverage.values.contains(&255), "hinting sets the stems on whole pixels");
    assert!(coverage.values.contains(&0));
}

#[test]
fn quarter_pixel_positions_are_cached_apart() {
    let cache = cache();
    let at = |x: f32, one_position: bool| {
        let mut run = run("o", x, 20.0, Antialias::Gray);
        run.one_position = one_position;
        cache.place(&run, 1.0).remove(0)
    };
    let (whole, quarter, next) = (at(10.0, false), at(10.25, false), at(11.0, false));
    assert!(!Arc::ptr_eq(&whole.coverage, &quarter.coverage));
    assert!(Arc::ptr_eq(&whole.coverage, &next.coverage), "a whole pixel along is the same glyph");
    assert_eq!(next.x, whole.x + 1);
    let on_whole_pixels = at(10.25, true);
    assert!(Arc::ptr_eq(&whole.coverage, &on_whole_pixels.coverage));
    assert_eq!(on_whole_pixels.x, whole.x);
}

#[test]
fn a_space_has_no_coverage() {
    let placed = cache().place(&run(" ", 0.0, 20.0, Antialias::Gray), 1.0);
    assert_eq!((placed[0].coverage.width, placed[0].coverage.height), (0, 0));
}

#[test]
fn lcd_coverage_is_red_green_and_blue_whatever_the_stripes_order() {
    let cache = cache();
    let coverage = |order| cache.place(&run("l", 10.0, 20.0, Antialias::Lcd(order)), 1.0).remove(0);
    let (rgb, bgr) = (coverage(Subpixel::HorizontalRgb), coverage(Subpixel::HorizontalBgr));
    assert_eq!(rgb.coverage.depth, 3);
    assert_eq!((rgb.x, rgb.coverage.width), (bgr.x, bgr.coverage.width));
    for (a, b) in rgb.coverage.values.chunks(3).zip(bgr.coverage.values.chunks(3)) {
        assert_eq!([a[0], a[1], a[2]], [b[2], b[1], b[0]], "the stripes mirrored");
    }
    let gray = cache.place(&run("l", 10.0, 20.0, Antialias::Gray), 1.0).remove(0);
    assert!(rgb.coverage.width >= gray.coverage.width, "the filter reaches past the outline");
    let vertical = coverage(Subpixel::VerticalRgb);
    assert_eq!(
        vertical.coverage.values.len(),
        usize::from(vertical.coverage.width) * usize::from(vertical.coverage.height) * 3
    );
}

#[test]
fn the_lcd_filter_spreads_a_stripe_over_its_neighbors() {
    // Three pixels across; only the middle pixel's green stripe is lit.
    let mut fine = [0u8; 9];
    fine[4] = 255;
    let out = filter(&fine, 9, 1, Subpixel::HorizontalRgb);
    let tap = |weight: u32| u8::try_from((weight * 255 + 128) >> 8).unwrap();
    assert_eq!(out, [0, 0, tap(8), tap(77), tap(86), tap(77), tap(8), 0, 0]);
    // A lit row stays fully lit inside.
    let out = filter(&[255u8; 15], 15, 1, Subpixel::HorizontalRgb);
    assert_eq!(out[6..9], [255, 255, 255]);
    // Vertical stripes filter down the rows.
    let mut fine = [0u8; 9];
    fine[4] = 255;
    let out = filter(&fine, 1, 9, Subpixel::VerticalBgr);
    assert_eq!(out[3..6], [tap(77), tap(86), tap(77)], "blue on top, written red first");
}

#[test]
fn threads_asking_for_one_glyph_wait_for_one_rasterization() {
    let cache = cache();
    let run = run("W", 3.0, 20.0, Antialias::Gray);
    let start = Barrier::new(8);
    let placed: Vec<Arc<Coverage>> = thread::scope(|scope| {
        let threads: Vec<_> = (0..8)
            .map(|_| {
                scope.spawn(|| {
                    start.wait();
                    cache.place(&run, 1.0).remove(0).coverage
                })
            })
            .collect();
        threads.into_iter().map(|thread| thread.join().unwrap()).collect()
    });
    assert!(placed.iter().all(|coverage| Arc::ptr_eq(coverage, &placed[0])));
}

#[test]
fn a_rasterization_that_ends_without_its_coverage_wakes_those_waiting() {
    let cache = cache();
    let run = run("A", 0.0, 20.0, Antialias::Gray);
    let key = Key {
        font: run.font.inner.id,
        glyph: run.glyphs[0].id,
        size: run.size.to_bits(),
        coords: Arc::clone(&run.coords),
        phase: 0,
        antialias: Antialias::Gray,
        color: false,
        foreground: None,
    };
    let shard = cache.shard(&key);
    shard.state.lock().unwrap().entries.insert(key.clone(), Entry::Pending);
    let waiting = thread::scope(|scope| {
        let waiter = scope.spawn(|| cache.place(&run, 1.0).remove(0).coverage);
        // As a thread that panicked while rasterizing would, the guard
        // takes the pending entry out; the waiter then rasterizes it.
        thread::sleep(std::time::Duration::from_millis(20));
        drop(PendingGuard { shard, key: Some(key.clone()) });
        waiter.join().unwrap()
    });
    assert!(waiting.width > 0);
    assert!(matches!(shard.state.lock().unwrap().entries.get(&key), Some(Entry::Ready { .. })));
}

#[test]
fn the_cache_keeps_to_its_budget_and_glyphs_in_use_stay_whole() {
    let cache = GlyphCache::with_budget(Level::fallback(), 64 << 10);
    let held = cache.place(&run("M", 0.0, 40.0, Antialias::Gray), 1.0).remove(0);
    let copy = held.coverage.values.clone();
    for size in 0..60u8 {
        let mut run = run("M", 0.0, 40.0, Antialias::Gray);
        run.size = 30.0 + f32::from(size);
        cache.place(&run, 1.0);
    }
    for shard in &cache.shards {
        assert!(shard.state.lock().unwrap().bytes <= (64 << 10) / SHARDS);
    }
    assert_eq!(held.coverage.values, copy, "a placed glyph keeps its coverage");
    let again = cache.place(&run("M", 0.0, 40.0, Antialias::Gray), 1.0).remove(0);
    assert_eq!(again.coverage.values, copy, "an evicted glyph comes back the same");
    cache.trim();
    assert!(cache.shards.iter().all(|shard| shard.state.lock().unwrap().bytes == 0));
    let again = cache.place(&run("M", 0.0, 40.0, Antialias::Gray), 1.0).remove(0);
    assert_eq!(again.coverage.values, copy, "a trimmed one too");
}

/// The union of `placed` glyphs' coverage over a `width` by `height`
/// target, `depth` values a pixel.
fn union_of(placed: &[Placed], width: usize, height: usize, depth: usize) -> Vec<u8> {
    let mut out = vec![0u8; width * height * depth];
    for glyph in placed {
        let coverage = &glyph.coverage;
        for row in 0..usize::from(coverage.height) {
            for column in 0..usize::from(coverage.width) {
                let x = usize::try_from(glyph.x).unwrap() + column;
                let y = usize::try_from(glyph.y).unwrap() + row;
                for value in 0..depth {
                    let a = u32::from(out[(y * width + x) * depth + value]);
                    let b = u32::from(
                        coverage.values
                            [(row * usize::from(coverage.width) + column) * depth + value],
                    );
                    let both = (a * b + 128 + ((a * b + 128) >> 8)) >> 8;
                    out[(y * width + x) * depth + value] = u8::try_from(a + b - both).unwrap();
                }
            }
        }
    }
    out
}

/// Draws black `antialias` text over white across the tiles' edge at
/// x 256, and checks each pixel's channels against the glyphs' coverage.
fn check_text_on_white(antialias: Antialias) {
    let (width, height) = (512u16, 48u16);
    let text = run("Hamburgefonstiv quick", 203.6, 30.0, antialias);
    let mut scene = Scene::new(1.0);
    let white = Brush::Solid(AlphaColor::WHITE);
    let ground = vello_common::kurbo::Rect::new(0.0, 0.0, f64::from(width), f64::from(height));
    scene.fill(Fill { geometry: Geometry::Rect(ground), rule: FillRule::NonZero, brush: white });
    scene.glyphs(text.clone());
    let mut data = vec![0u8; usize::from(width) * usize::from(height) * 4];
    let mut pixels = Pixels::new(&mut data, width, height, usize::from(width) * 4).unwrap();
    Renderer::with_level(Level::fallback()).draw(&scene, &mut pixels, None, &CallingThread);

    let depth = if antialias == Antialias::Gray { 1 } else { 3 };
    let placed = cache().place(&text, 1.0);
    assert!(
        placed.iter().any(|glyph| glyph.x < 256 && glyph.x + i32::from(glyph.coverage.width) > 256)
    );
    let mask = union_of(&placed, usize::from(width), usize::from(height), depth);
    for (at, pixel) in data.chunks(4).enumerate() {
        for channel in 0..3 {
            let coverage = mask[at * depth + if depth == 1 { 0 } else { channel }];
            let expected = 255 - i32::from(coverage);
            let got = i32::from(pixel[channel]);
            assert!(
                (got - expected).abs() <= 1,
                "pixel {at} channel {channel}: {got}, not {expected}"
            );
        }
        assert_eq!(pixel[3], 255);
    }
}

#[test]
fn gray_text_is_its_glyphs_coverage_across_tiles() {
    check_text_on_white(Antialias::Gray);
}

#[test]
fn lcd_text_covers_each_stripe_on_its_own() {
    check_text_on_white(Antialias::Lcd(Subpixel::HorizontalRgb));
}

#[test]
fn lcd_text_is_gray_at_large_scales_and_inside_layers_and_blurs() {
    let lcd = Antialias::Lcd(Subpixel::HorizontalRgb);
    let kept = |scene: &Scene| {
        scene.items().iter().find_map(|item| match item {
            Item::Glyphs(run, _) => Some(run.antialias),
            _ => None,
        })
    };
    let mut scene = Scene::new(1.25);
    scene.glyphs(run("a", 0.0, 20.0, lcd));
    assert_eq!(kept(&scene), Some(lcd));
    let mut scene = Scene::new(1.5);
    scene.glyphs(run("a", 0.0, 20.0, lcd));
    assert_eq!(kept(&scene), Some(Antialias::Gray));
    for kind in [
        GroupKind::Layer { opacity: 0.5, blend: crate::scene::BlendMode::Normal, mask: None },
        GroupKind::Blur { sigma: 2.0 },
    ] {
        let mut scene = Scene::new(1.0);
        scene.begin(kind);
        scene.glyphs(run("a", 0.0, 20.0, lcd));
        scene.end();
        assert_eq!(kept(&scene), Some(Antialias::Gray));
    }
    let mut scene = Scene::new(1.0);
    scene.begin(GroupKind::Clip(Geometry::Rect(vello_common::kurbo::Rect::new(
        0.0, 0.0, 50.0, 50.0,
    ))));
    scene.glyphs(run("a", 0.0, 20.0, lcd));
    scene.end();
    assert_eq!(kept(&scene), Some(lcd), "a clip keeps the ground opaque");
}

/// Eight threads placing glyphs at once, in a cache small enough that it
/// evicts all the while, each get every glyph exactly as one thread alone
/// rasterizes it.
#[test]
fn the_cache_under_contention_and_eviction_gives_every_thread_the_same_glyphs() {
    let runs: Vec<Run> = (0..24u8)
        .map(|n| {
            let antialias =
                if n % 3 == 0 { Antialias::Lcd(Subpixel::HorizontalRgb) } else { Antialias::Gray };
            let mut run = run("gRaphs", 0.25 * f32::from(n % 4), 30.0, antialias);
            run.size = 11.0 + f32::from(n);
            run
        })
        .collect();
    let alone = cache();
    let expected: Vec<Vec<Box<[u8]>>> = runs
        .iter()
        .map(|run| {
            alone.place(run, 1.0).iter().map(|glyph| glyph.coverage.values.clone()).collect()
        })
        .collect();
    let shared = GlyphCache::with_budget(Level::fallback(), 32 << 10);
    let start = Barrier::new(8);
    thread::scope(|scope| {
        for thread in 0..8usize {
            let (runs, expected, shared, start) = (&runs, &expected, &shared, &start);
            scope.spawn(move || {
                start.wait();
                for round in 0..6 {
                    for at in 0..runs.len() {
                        let pick = (at * 7 + thread * 5 + round) % runs.len();
                        let placed = shared.place(&runs[pick], 1.0);
                        for (glyph, values) in placed.iter().zip(&expected[pick]) {
                            assert_eq!(&glyph.coverage.values, values, "run {pick}");
                        }
                    }
                }
            });
        }
    });
    for shard in &shared.shards {
        let state = shard.state.lock().unwrap();
        assert!(state.entries.values().all(|entry| matches!(entry, Entry::Ready { .. })));
    }
}

#[test]
fn the_largest_cached_size_still_draws_its_glyphs() {
    let mut run = run("Wg", 0.0, 300.0, Antialias::Gray);
    run.size = 256.0;
    let placed = cache().place(&run, 1.0);
    assert!(placed.iter().all(|glyph| glyph.coverage.width > 100 && glyph.coverage.height > 100));
}

#[test]
fn hinting_instances_are_kept_within_their_count() {
    let cache = cache();
    for size in 0..(HINTING_KEPT as u16 + 8) {
        let mut run = run("a", 0.0, 30.0, Antialias::Gray);
        run.size = 8.0 + f32::from(size);
        cache.place(&run, 1.0);
    }
    assert_eq!(cache.hinting.lock().unwrap().instances.len(), HINTING_KEPT);
}

#[test]
fn the_budget_stops_growing_at_the_largest_scale() {
    let cache = cache();
    cache.place(&run("a", 0.0, 30.0, Antialias::Gray), f64::INFINITY);
    assert_eq!(f32::from_bits(cache.largest_scale.load(Ordering::Relaxed)), LARGEST_SCALE);
    cache.place(&run("a", 0.0, 30.0, Antialias::Gray), f64::NAN);
    assert_eq!(f32::from_bits(cache.largest_scale.load(Ordering::Relaxed)), LARGEST_SCALE);
}

static COLOR_DATA: &[u8] = include_bytes!("../../testdata/ColrV1-TestGlyphs.ttf");

/// The COLR test face: its glyphs sit in a 1000-unit em, one pixel to
/// ten units at the size the tests draw it.
fn color_font() -> Font {
    static FONT: std::sync::OnceLock<Font> = std::sync::OnceLock::new();
    FONT.get_or_init(|| Font::new(Arc::new(COLOR_DATA), 0).expect("the color font parses")).clone()
}

/// A run of the one glyph the color font maps `code` to, 100 pixels an em,
/// its origin at (10, 150).
fn color_run(code: u32, color: AlphaColor<Srgb>) -> Run {
    let font = color_font();
    let face = font.face();
    let id = face
        .charmap()
        .map(char::from_u32(code).unwrap())
        .expect("the color font has the glyph")
        .to_u32();
    Run {
        font,
        size: 100.0,
        coords: Arc::from([]),
        glyphs: Arc::from([Glyph { id, x: 10.0, y: 150.0 }]),
        one_position: false,
        color,
        antialias: Antialias::Gray,
        spelled: None,
    }
}

/// The strike's pixel at the font point (`x`, `y`), in units of a
/// thousandth of an em, y up, for a glyph placed by `color_run`.
fn at_point(placed: &Placed, x: f64, y: f64) -> [u8; 4] {
    let pixmap = placed.coverage.rgba.as_ref().expect("a color strike");
    let (px, py) = (10.0 + x / 10.0 - f64::from(placed.x), 150.0 - y / 10.0 - f64::from(placed.y));
    assert!(px >= 0.0 && py >= 0.0, "({x}, {y}) lies outside the strike");
    let pixel = pixmap.sample(px.floor() as u16, py.floor() as u16);
    [pixel.r, pixel.g, pixel.b, pixel.a]
}

fn near(got: [u8; 4], want: [u8; 4], by: u8) {
    assert!(got.iter().zip(want).all(|(a, b)| a.abs_diff(b) <= by), "{got:?}, not {want:?}");
}

const BLACK: AlphaColor<Srgb> = AlphaColor::BLACK;

#[test]
fn a_color_glyph_is_an_untinted_strike_of_its_layers() {
    let cache = cache();
    // colored_circles_v0: rings around (500, 600), red from 300 to 350
    // units out, orange from 250 to 300, yellow from 200 to 250 (COLRv0).
    let placed = cache.place(&color_run(0xf0e00, BLACK), 1.0).remove(0);
    assert_eq!(placed.coverage.depth, 4);
    assert!(placed.coverage.values.is_empty());
    near(at_point(&placed, 500.0 + 325.0, 600.0), [255, 0, 0, 255], 0);
    near(at_point(&placed, 500.0, 600.0 + 275.0), [255, 165, 0, 255], 0);
    near(at_point(&placed, 500.0 - 225.0, 600.0), [255, 255, 0, 255], 0);
    let outside = placed.coverage.rgba.as_ref().unwrap().sample(0, 0);
    assert_eq!(outside.a, 0, "the strike is cropped to the circles, which leave its corner empty");

    // The same glyph as a COLRv1 paint graph.
    let v1 = cache.place(&color_run(0xf0e01, BLACK), 1.0).remove(0);
    near(at_point(&v1, 500.0 + 325.0, 600.0), [255, 0, 0, 255], 0);
}

#[test]
fn a_linear_gradient_glyph_blends_its_stops_and_pads_past_them() {
    // Green at x = 0, white at 153, red from 307 on, along the x axis.
    let placed = cache().place(&color_run(0xf0500, BLACK), 1.0).remove(0);
    near(at_point(&placed, 10.0, 500.0), [25, 140, 25, 255], 6);
    near(at_point(&placed, 153.0, 500.0), [255, 255, 255, 255], 8);
    near(at_point(&placed, 230.0, 500.0), [255, 128, 128, 255], 10);
    near(at_point(&placed, 700.0, 500.0), [255, 0, 0, 255], 0);
    near(at_point(&placed, 990.0, 990.0), [255, 0, 0, 255], 0);
}

#[test]
fn text_color_is_the_foreground_of_a_glyph_that_asks_for_it() {
    let cache = cache();
    let blue = AlphaColor::new([0.0, 0.0, 1.0, 1.0]);
    let green = AlphaColor::new([0.0, 1.0, 0.0, 1.0]);
    let (first, second) = (
        cache.place(&color_run(0xf0b06, blue), 1.0).remove(0),
        cache.place(&color_run(0xf0b06, green), 1.0).remove(0),
    );
    near(at_point(&first, 500.0, 500.0), [0, 0, 255, 255], 0);
    near(at_point(&second, 500.0, 500.0), [0, 255, 0, 255], 0);
    assert!(!Arc::ptr_eq(&first.coverage, &second.coverage), "kept apart by color");
}

#[test]
fn a_glyph_without_color_layers_stays_coverage() {
    let placed = cache().place(&run("H", 10.0, 20.0, Antialias::Gray), 1.0).remove(0);
    assert!(placed.coverage.rgba.is_none());
    assert_eq!(placed.coverage.depth, 1);
    let color_face = font();
    assert!(!color_face.in_colors(3));
    assert!(
        color_font().in_colors(color_font().face().charmap().map('\u{f0e00}').unwrap().to_u32())
    );
}

#[test]
fn a_color_strike_counts_its_four_bytes_a_pixel_against_the_budget() {
    let cache = cache();
    let placed = cache.place(&color_run(0xf0500, BLACK), 1.0).remove(0);
    let coverage = &placed.coverage;
    let pixels = usize::from(coverage.width) * usize::from(coverage.height);
    assert!(pixels > 1000, "a glyph a hundred pixels across");
    assert_eq!(coverage.bytes(), pixels * 4 + std::mem::size_of::<Coverage>());
    let kept: usize = cache.shards.iter().map(|shard| shard.state.lock().unwrap().bytes).sum();
    assert_eq!(kept, coverage.bytes());
}

#[test]
fn color_strikes_are_evicted_by_the_same_budget() {
    let cache = GlyphCache::with_budget(Level::fallback(), 256 << 10);
    let first = cache.place(&color_run(0xf0500, BLACK), 1.0).remove(0);
    let first_pixels = first.coverage.rgba.as_ref().unwrap().data_as_u8_slice().to_vec();
    for size in 0..40u8 {
        let mut run = color_run(0xf0500, BLACK);
        run.size = 60.0 + f32::from(size);
        cache.place(&run, 1.0);
    }
    for shard in &cache.shards {
        assert!(shard.state.lock().unwrap().bytes <= (256 << 10) / SHARDS);
    }
    let again = cache.place(&color_run(0xf0500, BLACK), 1.0).remove(0);
    assert_eq!(again.coverage.rgba.as_ref().unwrap().data_as_u8_slice(), first_pixels);
}

#[test]
fn a_color_glyph_is_drawn_untinted_across_tiles_and_over_other_text() {
    let (width, height) = (320u16, 180u16);
    let mut scene = Scene::new(1.0);
    let white = Brush::Solid(AlphaColor::WHITE);
    let ground = vello_common::kurbo::Rect::new(0.0, 0.0, f64::from(width), f64::from(height));
    scene.fill(Fill { geometry: Geometry::Rect(ground), rule: FillRule::NonZero, brush: white });
    let mut text = color_run(0xf0e00, BLACK);
    text.glyphs = Arc::from([Glyph { id: text.glyphs[0].id, x: 190.0, y: 150.0 }]);
    scene.glyphs(text.clone());
    let mut data = vec![0u8; usize::from(width) * usize::from(height) * 4];
    let mut pixels = Pixels::new(&mut data, width, height, usize::from(width) * 4).unwrap();
    Renderer::with_level(Level::fallback()).draw(&scene, &mut pixels, None, &CallingThread);

    let placed = cache().place(&text, 1.0).remove(0);
    assert!(placed.x < 256 && placed.x + i32::from(placed.coverage.width) > 256, "across a tile");
    let strike = placed.coverage.rgba.as_ref().unwrap();
    let at = |x: i32, y: i32| {
        let from = (y as usize * usize::from(width) + x as usize) * 4;
        [data[from], data[from + 1], data[from + 2], data[from + 3]]
    };
    for row in 0..i32::from(placed.coverage.height) {
        for column in 0..i32::from(placed.coverage.width) {
            let pixel = strike.sample(column as u16, row as u16);
            // Over white: premultiplied color plus what the white shows through.
            let behind = 255 - u32::from(pixel.a);
            let want =
                [pixel.r, pixel.g, pixel.b].map(|c| u8::try_from(u32::from(c) + behind).unwrap());
            let got = at(placed.x + column, placed.y + row);
            near(got, [want[0], want[1], want[2], 255], 1);
        }
    }
    near(at(placed.x + 5, 5), [255, 255, 255, 255], 0);
}

#[test]
fn a_sweep_gradient_turns_counterclockwise_as_the_font_draws_it() {
    // sweep_45_90_pad_narrow around (500, 600): linen up to 56 degrees
    // counterclockwise from east, slate from 79 degrees on, which pads
    // round the rest of the circle.
    let placed = cache().place(&color_run(0xf0204, BLACK), 1.0).remove(0);
    let on_circle = |degrees: f64| {
        let radians = degrees.to_radians();
        at_point(&placed, 500.0 + 250.0 * radians.cos(), 600.0 + 250.0 * radians.sin())
    };
    near(on_circle(20.0), [250, 240, 230, 255], 2);
    near(on_circle(-20.0), [47, 79, 79, 255], 2);
    near(on_circle(120.0), [47, 79, 79, 255], 2);
}

/// How a paint graph is broken.
#[derive(Clone, Copy)]
enum Damage {
    /// The root paint's format is unknown.
    UnknownFormat,
    /// The root is a list of layers that starts past the layer list.
    LayersPastTheList,
}

/// A copy of the color face whose paint graph for `glyph` skrifa refuses.
fn color_data_with_broken_graph(glyph: u32, damage: Damage) -> Vec<u8> {
    use skrifa::raw::TableProvider as _;
    let mut data = COLOR_DATA.to_vec();
    let face = FontRef::from_index(COLOR_DATA, 0).unwrap();
    let colr = face.colr().unwrap();
    let list = colr.base_glyph_list().unwrap().unwrap();
    let record = list
        .base_glyph_paint_records()
        .iter()
        .find(|record| record.glyph_id().to_u32() == glyph)
        .expect("the glyph has a paint graph");
    let table_at = face
        .table_directory()
        .table_records()
        .iter()
        .find(|record| record.tag() == skrifa::raw::types::Tag::new(b"COLR"))
        .unwrap()
        .offset() as usize;
    let list_at = table_at + colr.base_glyph_list_offset().unwrap().offset().to_u32() as usize;
    let root = list_at + record.paint_offset().to_u32() as usize;
    match damage {
        Damage::UnknownFormat => data[root] = 0xFF,
        Damage::LayersPastTheList => {
            assert_eq!(data[root], 1, "the glyph's root is a list of layers");
            data[root + 2..root + 6].copy_from_slice(&[0xFF, 0xFF, 0xFF, 0xF0]);
        }
    }
    data
}

#[test]
fn a_glyph_whose_paint_graph_skrifa_refuses_is_drawn_from_its_outline() {
    let font = color_font();
    let id = font.face().charmap().map('\u{f0e01}').unwrap().to_u32();
    for damage in [Damage::UnknownFormat, Damage::LayersPastTheList] {
        let broken = Font::new(Arc::new(color_data_with_broken_graph(id, damage)), 0).unwrap();
        assert!(!broken.in_colors(id));
        let mut run = color_run(0xf0e01, BLACK);
        run.font = broken;
        let placed = cache().place(&run, 1.0).remove(0);
        assert!(placed.coverage.rgba.is_none());
        assert_eq!(placed.coverage.depth, 1);
        assert!(placed.coverage.values.iter().any(|&c| c > 0), "the outline has coverage");
    }
    // The sound face still draws the glyph in color.
    assert!(cache().place(&color_run(0xf0e01, BLACK), 1.0)[0].coverage.rgba.is_some());
}

#[test]
fn a_glyphs_paint_graph_is_walked_once_for_all_its_placements() {
    let font = Font::new(Arc::new(COLOR_DATA), 0).unwrap();
    let cache = cache();
    let mut color = color_run(0xf0e01, BLACK);
    color.font = font.clone();
    let id = color.glyphs[0].id;
    // A glyph of the same face with no paint graph is remembered too.
    let mut plain = color.clone();
    plain.glyphs = Arc::from([Glyph { id: 1, x: 0.0, y: 50.0 }]);
    assert!(font.face().color_glyphs().get(GlyphId::new(1)).is_none());
    for _ in 0..3 {
        cache.place(&color, 1.0);
        cache.place(&plain, 1.0);
        let mut moved = color.clone();
        moved.glyphs = Arc::from([Glyph { id, x: 33.5, y: 150.0 }]);
        cache.place(&moved, 1.0);
    }
    assert_eq!(font.inner.walks.load(Ordering::Relaxed), 2);
}

#[test]
fn a_strike_that_never_uses_the_text_color_is_kept_once() {
    let cache = cache();
    let blue = AlphaColor::new([0.0, 0.0, 1.0, 1.0]);
    let green = AlphaColor::new([0.0, 1.0, 0.0, 1.0]);
    // Rings from palette colors only.
    let (first, second) = (
        cache.place(&color_run(0xf0e00, blue), 1.0).remove(0),
        cache.place(&color_run(0xf0e00, green), 1.0).remove(0),
    );
    assert!(Arc::ptr_eq(&first.coverage, &second.coverage));
    let entries = |cache: &GlyphCache| -> usize {
        cache.shards.iter().map(|shard| shard.state.lock().unwrap().entries.len()).sum()
    };
    assert_eq!(entries(&cache), 1);
    // One that does is kept for each color.
    cache.place(&color_run(0xf0b06, blue), 1.0);
    cache.place(&color_run(0xf0b06, green), 1.0);
    assert_eq!(entries(&cache), 3);
}

#[test]
fn a_strike_past_the_largest_side_is_not_drawn() {
    let cache = cache();
    let mut run = color_run(0xf0e00, BLACK);
    run.size = 400.0;
    let placed = cache.place(&run, 1.0).remove(0);
    assert!(placed.coverage.rgba.is_none());
    assert_eq!((placed.coverage.width, placed.coverage.height), (0, 0));
    assert!(placed.coverage.bytes() < 1024, "an empty entry holds no pixels");
    // Below it the glyph is drawn.
    run.size = 100.0;
    assert!(cache.place(&run, 1.0)[0].coverage.rgba.is_some());
}

/// Draws the color face's glyph `code` at 100 pixels an em into a strike
/// of its face's box, allowing the fills and layers `limit` pixels.
fn strike_within(code: u32, limit: f64) -> (bool, f64) {
    let cache = cache();
    let font = color_font();
    let id = font.face().charmap().map(char::from_u32(code).unwrap()).unwrap().to_u32();
    let [left, top, right, bottom] = font.extent(100.0);
    let (left, top, right, bottom) = (left.floor(), top.floor(), right.ceil(), bottom.ceil());
    let (width, height) = ((right - left) as u16, (bottom - top) as u16);
    let (mut context, mut resources, _) = cache.take_context(width, height);
    let drawn = strike::draw(
        &mut context,
        &mut resources,
        &font.face(),
        id,
        &strike::Place {
            size: 100.0,
            coords: &[],
            origin: (f64::from(-left), f64::from(-top)),
            width,
            height,
            foreground: [0, 0, 0, 255],
            painted_at_most: limit,
        },
    );
    (drawn.is_some(), f64::from(width) * f64::from(height))
}

#[test]
fn fills_cover_the_glyphs_clip_and_the_strike_has_a_bound_on_all_of_them() {
    let (_, canvas) = strike_within(0xf0e00, f64::INFINITY);
    // Three rings, each filled inside its own clip: all of them together
    // cover less than the strike once, where whole-strike fills would
    // cover it three times.
    assert!(strike_within(0xf0e00, canvas).0);
    // A bound below what the glyph needs leaves it to its outline.
    assert!(!strike_within(0xf0e00, 100.0).0);
}

/// `data` cut short, and with bytes of its table list and tables changed.
fn broken(data: &[u8]) -> impl Iterator<Item = Vec<u8>> {
    let cuts = [0, 3, 12, 50, data.len() / 8, data.len() / 2, data.len() - 1];
    let cut = cuts.into_iter().map(|end| data[..end].to_vec());
    let changed = (1..64).map(|step| {
        let mut bytes = data.to_vec();
        // Every place in the list of tables, and places all over the rest.
        for at in (step * 5..bytes.len()).step_by(step * 97 + 1) {
            bytes[at] ^= 0xff;
        }
        bytes
    });
    let torn = (1..24).map(|step| {
        let mut bytes = data.to_vec();
        let at = step * data.len() / 24;
        let end = (at + 2_000).min(bytes.len());
        bytes[at..end].fill(0xff);
        bytes
    });
    cut.chain(changed).chain(torn)
}

#[test]
fn a_cut_or_hostile_font_draws_what_it_can_and_never_stops_the_program() {
    let cache = cache();
    for bytes in broken(COLOR_DATA) {
        let Ok(font) = Font::new(Arc::new(bytes), 0) else { continue };
        for code in [0xf0e00, 0xf0e01, 0xf0500, u32::from('a')] {
            let mut run = color_run(0xf0e00, BLACK);
            let id = char::from_u32(code).and_then(|code| font.face().charmap().map(code));
            run.glyphs =
                Arc::from([Glyph { id: id.map_or(1, skrifa::GlyphId::to_u32), x: 10.0, y: 150.0 }]);
            run.font = font.clone();
            cache.place(&run, 1.0);
        }
    }
}
