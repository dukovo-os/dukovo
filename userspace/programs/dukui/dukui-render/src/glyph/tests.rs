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
