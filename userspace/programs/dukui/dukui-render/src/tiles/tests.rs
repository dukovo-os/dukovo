// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use vello_common::color::{AlphaColor, Srgb};
use vello_common::fearless_simd::Level;
use vello_common::kurbo::{BezPath, Circle, Point, Rect, RoundedRect, Shape as _};
use vello_common::peniko::{self, Fill as FillRule};

use super::{PixelRect, Pixels, Renderer, TILE, TileWorkers};
use crate::glyph::tests::run;
use crate::glyph::{Antialias, Subpixel};
use crate::scene::{BlendMode, Bounds, Brush, Fill, Geometry, GroupKind, Scene, Shadow};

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
    scene.fill(solid(Geometry::Rect(Rect::new(0.0, 0.0, 700.0, 530.0)), AlphaColor::WHITE));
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

fn draw(scene: &Scene, workers: &dyn TileWorkers, damage: Option<PixelRect>, base: u8) -> Vec<u8> {
    let (width, height, stride) = (700u16, 530u16, 700 * 4 + 64);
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
fn damage_redraws_the_tiles_it_touches_and_no_other() {
    let scene = gallery();
    let whole = draw(&scene, &Threads(1), None, 0);
    let damage = PixelRect { x: 300, y: 200, width: 10, height: 20 };
    let part = draw(&scene, &Threads(2), Some(damage), 7);
    let stride = 700 * 4 + 64;
    let tile = usize::from(TILE);
    for y in 0..530 {
        for x in 0..700 {
            let at = y * stride + x * 4;
            let drawn = (tile..2 * tile).contains(&x) && y < tile;
            if drawn {
                assert_eq!(part[at..at + 4], whole[at..at + 4], "({x}, {y})");
            } else {
                assert_eq!(part[at..at + 4], [7; 4], "({x}, {y})");
            }
        }
    }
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
