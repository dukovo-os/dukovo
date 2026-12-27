// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use vello_common::color::{AlphaColor, Srgb};
use vello_common::fearless_simd::Level;
use vello_common::kurbo::{BezPath, Circle, Point, Rect, RoundedRect, Shape as _};
use vello_common::peniko::{self, Fill as FillRule};

use super::{Areas, PixelRect, Pixels, Renderer, TILE, TileWorkers, needed, parts_of};
use crate::glyph::tests::run;
use crate::glyph::{Antialias, Subpixel};
use crate::scene::{BlendMode, Bounds, Brush, Fill, Geometry, GroupKind, Scene, Shadow};

pub(super) mod by_chance;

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

const RED: AlphaColor<Srgb> = AlphaColor::new([0.9, 0.1, 0.1, 1.0]);
const BLUE: AlphaColor<Srgb> = AlphaColor::new([0.1, 0.2, 0.9, 0.6]);

fn solid(geometry: Geometry, color: AlphaColor<Srgb>) -> Fill {
    Fill { geometry, rule: FillRule::NonZero, brush: Brush::Solid(color) }
}

fn circle(x: f64, y: f64, radius: f64) -> Geometry {
    Geometry::Path(Arc::new(Circle::new(Point::new(x, y), radius).to_path(0.1)))
}

/// A scene with a little of everything, crossing tile edges at fractions:
/// LCD text across a tile corner, and gray text in a layer and a blur.
fn gallery() -> Scene {
    let mut scene = Scene::new(1.0);
    scene.fill(solid(Geometry::Rect(Rect::new(0.0, 0.0, 702.0, 530.0)), AlphaColor::WHITE));
    scene.shadow(Shadow {
        geometry: Geometry::Rect(Rect::new(40.5, 60.25, 330.0, 300.0)),
        color: AlphaColor::new([0.0, 0.0, 0.0, 0.4]),
        sigma: 6.0,
    });
    scene.fill(solid(circle(255.3, 257.7, 120.4), RED));
    let gradient = peniko::Gradient::new_linear((100.0, 0.0), (600.0, 500.0)).with_stops([
        AlphaColor::<Srgb>::new([1.0, 0.8, 0.0, 1.0]),
        AlphaColor::new([0.0, 0.5, 1.0, 1.0]),
    ]);
    scene.begin(GroupKind::Clip(circle(450.0, 300.0, 180.0)));
    scene.fill(Fill {
        geometry: Geometry::Rect(Rect::new(250.0, 100.0, 650.0, 520.0)),
        rule: FillRule::NonZero,
        brush: Brush::Gradient(Arc::new(gradient), vello_common::kurbo::Affine::IDENTITY),
    });
    scene.end();
    scene.glyphs(run("Hamburgefonstiv", 230.3, 262.0, Antialias::Lcd(Subpixel::HorizontalRgb)));
    scene.begin(GroupKind::Layer {
        opacity: 0.7,
        blend: BlendMode::Multiply,
        mask: Some(solid(circle(500.0, 150.0, 90.0), AlphaColor::WHITE)),
    });
    scene.fill(solid(Geometry::Rect(Rect::new(380.0, 40.0, 690.0, 260.0)), BLUE));
    scene.glyphs(run("in a layer", 420.7, 130.0, Antialias::Gray));
    scene.end();
    scene.begin(GroupKind::Blur { sigma: 3.0 });
    scene.fill(solid(circle(120.0, 440.0, 50.0), BLUE));
    scene.glyphs(run("blurred", 90.2, 445.0, Antialias::Gray));
    scene.end();
    scene
}

/// The target's size, neither side of which is a whole number of blocks.
const WIDTH: u16 = 702;
const HEIGHT: u16 = 530;
const STRIDE: usize = WIDTH as usize * 4 + 64;

fn draw(scene: &Scene, workers: &dyn TileWorkers, damage: Option<PixelRect>, base: u8) -> Vec<u8> {
    let (width, height, stride) = (WIDTH, HEIGHT, STRIDE);
    let mut data = vec![base; stride * usize::from(height)];
    let mut pixels = Pixels::new(&mut data, width, height, stride).unwrap();
    Renderer::with_level(Level::fallback()).draw(scene, &mut pixels, damage, workers);
    data
}

#[test]
fn any_number_of_workers_draws_the_same_bytes() {
    let scene = gallery();
    let one = draw(&scene, &Threads(1), None, 0);
    assert!(one.iter().any(|&byte| byte != 0 && byte != 255), "the gallery draws something");
    for count in [2, 8] {
        assert!(draw(&scene, &Threads(count), None, 0) == one, "{count} workers");
    }
}

#[test]
fn a_clip_whose_round_corner_a_tiles_edge_cuts_is_drawn() {
    let mut scene = Scene::new(1.0);
    let corners = RoundedRect::new(72.5, -22.0, 264.0, 225.0, 8.0);
    scene.begin(GroupKind::Clip(Geometry::Path(Arc::new(corners.to_path(0.1)))));
    scene.fill(solid(Geometry::Rect(Rect::new(118.0, 190.0, 409.5, 257.5)), RED));
    scene.end();
    let drawn = draw(&scene, &Threads(1), None, 0);
    let covered = |x: usize, y: usize| drawn[y * STRIDE + x * 4 + 3];
    // On both sides of the edge, and beyond the corner.
    assert_eq!([covered(255, 200), covered(256, 200), covered(265, 200)], [255, 255, 0]);
    assert_eq!([covered(255, 224), covered(263, 224)], [255, 0]);
}

#[test]
fn damage_draws_its_pixels_as_a_whole_draw_does_and_only_the_blocks_around() {
    let scene = gallery();
    let whole = draw(&scene, &Threads(1), None, 0);
    // Within a tile, across four, of one pixel, and to the target's edges,
    // which end amid a block.
    let cases = [
        ((300, 201, 10, 20), (300..312, 200..224)),
        ((250, 250, 13, 9), (248..264, 248..260)),
        ((130, 77, 1, 1), (128..132, 76..80)),
        ((511, 300, 191, 230), (508..702, 300..530)),
    ];
    for ((x, y, width, height), (columns, rows)) in cases {
        let damage = PixelRect { x, y, width, height };
        let part = draw(&scene, &Threads(2), Some(damage), 7);
        for (y, x) in (0..530).flat_map(|y| (0..702).map(move |x| (y, x))) {
            let at = y * STRIDE + x * 4;
            let drawn = columns.contains(&x) && rows.contains(&y);
            let wanted = if drawn { &whole[at..at + 4] } else { &[7; 4] };
            assert_eq!(&part[at..at + 4], wanted, "({x}, {y}) of {damage:?}");
        }
    }
}

#[test]
fn damage_is_cut_into_the_tiles_parts() {
    let rect = |x, y, width, height| PixelRect { x, y, width, height };
    let areas = |damage: &[PixelRect]| -> Vec<PixelRect> {
        parts_of(damage, 600, 300).iter().map(|part| part.area).collect()
    };
    assert_eq!(areas(&[rect(0, 0, 600, 300)]).len(), 6, "the tiles of the whole target");
    assert_eq!(areas(&[rect(5, 5, 0, 9), rect(600, 0, 9, 9)]), []);
    // Two places of a tile are two parts, and two that touch are one.
    assert_eq!(
        areas(&[rect(200, 200, 4, 4), rect(8, 8, 4, 4)]),
        [rect(8, 8, 4, 4), rect(200, 200, 4, 4)]
    );
    assert_eq!(areas(&[rect(8, 8, 4, 4), rect(12, 8, 4, 4)]), [rect(8, 8, 8, 4)]);
    assert_eq!(areas(&[rect(250, 0, 10, 4)]), [rect(248, 0, 8, 4), rect(256, 0, 4, 4)]);
}

#[test]
fn nothing_is_made_for_what_is_between_the_places_that_changed() {
    let mut scene = Scene::new(1.0);
    for corner in [20.0, 250.0, 480.0_f32] {
        scene.begin(GroupKind::Blur { sigma: 3.0 });
        scene.glyphs(run("halo", corner, corner, Antialias::Gray));
        scene.end();
        scene.glyphs(run("halo", corner, corner, Antialias::Gray));
    }
    let blurs_and_runs = |damage: &[PixelRect], shown: Bounds| {
        let areas = Areas::of(&parts_of(damage, WIDTH, HEIGHT), shown, |area| area);
        let needed = needed((scene.items(), (0, 0), false), &areas);
        (needed.blurs.len(), needed.runs.len())
    };
    let all = Bounds { x0: 0, y0: 0, x1: WIDTH.into(), y1: HEIGHT.into() };
    let [first, last] = [10, 470].map(|at| PixelRect { x: at, y: at, width: 30, height: 20 });
    assert_eq!(blurs_and_runs(&[PixelRect::sized(WIDTH, HEIGHT)], all), (3, 6));
    assert_eq!(blurs_and_runs(&[first, last], all), (2, 4));
    // Nor for what the view of a scroll cuts off.
    assert_eq!(blurs_and_runs(&[first, last], Bounds { y1: 300, ..all }), (1, 2));
    assert_eq!(blurs_and_runs(&[first], Bounds { y0: 300, ..all }), (0, 0));
}

#[test]
fn pixels_refuse_too_little_memory() {
    let mut data = vec![0; 40];
    assert!(Pixels::new(&mut data, 3, 4, 12).is_none());
    assert!(Pixels::new(&mut data, 4, 2, 12).is_none());
    assert!(Pixels::new(&mut data, 3, 3, 14).is_some());
}

#[test]
fn a_group_that_draws_nothing_is_dropped() {
    let mut scene = Scene::new(1.0);
    scene.begin(GroupKind::Clip(Geometry::Rect(Rect::new(0.0, 0.0, 10.0, 10.0))));
    scene.fill(solid(Geometry::Rect(Rect::new(20.0, 20.0, 30.0, 30.0)), RED));
    scene.end();
    assert!(scene.is_empty());
    scene.begin(GroupKind::Clip(Geometry::Rect(Rect::new(0.0, 0.0, 10.0, 10.0))));
    scene.fill(solid(Geometry::Rect(Rect::new(5.0, 5.0, 30.0, 30.0)), RED));
    scene.end();
    assert_eq!(scene.bounds(), Bounds { x0: 4, y0: 4, x1: 11, y1: 11 });
}

#[test]
fn bounds_round_out_and_hold_far_coordinates() {
    let far = Bounds::around(Rect::new(-1e300, 0.5, 1e300, 2.0));
    assert!(far.x0 < -1_000_000 && far.x1 > 1_000_000);
    assert_eq!((far.y0, far.y1), (-1, 3));
    assert!(Bounds::around(Rect::new(f64::NAN, 0.0, 1.0, 1.0)).is_empty());
    let path = BezPath::new();
    assert!(Bounds::around(path.bounding_box()).width() <= 2);
}

#[test]
fn blurs_and_shadows_spread_no_wider_than_the_largest_deviation() {
    let mut scene = Scene::new(1.0);
    for sigma in [1e9, f64::INFINITY] {
        scene.begin(GroupKind::Blur { sigma });
        scene.begin(GroupKind::Blur { sigma });
        scene.shadow(Shadow {
            geometry: Geometry::Rect(Rect::new(10.0, 10.0, 20.0, 20.0)),
            color: AlphaColor::BLACK,
            sigma,
        });
        scene.end();
        scene.end();
    }
    let reach = crate::scene::reach(crate::scene::LARGEST_SIGMA);
    assert!(scene.bounds().x0 >= 10 - 3 * reach - 3, "{:?}", scene.bounds());
    let drawn = draw(&scene, &Threads(2), None, 0);
    assert!(drawn.iter().any(|&byte| byte != 0));
}

#[test]
fn a_clip_that_begins_at_the_edge_of_a_tile_holds_another() {
    let edge = f64::from(TILE);
    let begins = RoundedRect::new(edge, 102.0, 600.0, 237.0, 4.0).to_path(0.1);
    let mut scene = Scene::new(1.0);
    scene.begin(GroupKind::Clip(Geometry::Path(Arc::new(begins))));
    scene.begin(GroupKind::Clip(Geometry::Rect(Rect::new(153.0, 103.0, 616.0, 361.5))));
    scene.fill(solid(Geometry::Rect(Rect::new(0.0, 0.0, 700.0, 400.0)), RED));
    scene.end();
    scene.end();
    let drawn = draw(&scene, &Threads(1), None, 0);
    let stride = drawn.len() / 530;
    let is_drawn = |x: usize| drawn[200 * stride + x * 4 + 3] != 0;
    assert_eq!([255, 256, 599, 600].map(is_drawn), [false, true, true, false]);
}
