// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use vello_common::fearless_simd::Level;

use super::*;
use crate::color::Color;
use crate::geometry::{Circle, Point, Rect, RoundedRect, Size, Transform, Vector};
use crate::painter::Painter;
use crate::scene::{BlendMode, Item, Scene};
use crate::sprite::{Pose, Sprite};
use crate::tiles::tests::by_chance::Dice;
use crate::tiles::{CallingThread, Content, Piece, PixelRect, Pixels, Renderer};

/// More than a tile each way, so that sprites lie across its side.
const SIDES: (u16, u16) = (300, 270);

const RED: Color = Color::hex("#e05030");

fn all() -> Rect {
    let (width, height) = (f64::from(SIDES.0), f64::from(SIDES.1));
    Rect::new(Point::new(0.0, 0.0), Size::new(width, height))
}

fn scene(draw: impl FnOnce(&mut Painter<'_>)) -> Scene {
    let mut scene = Scene::new(1.0);
    draw(&mut Painter::new(&mut scene, all()));
    scene
}

/// The pixels of `scene` drawn over those of `data` where `damage` is.
fn draw_over(scene: &Scene, data: &mut [u8], damage: &[PixelRect], level: Level) {
    let mut pixels = Pixels::new(data, SIDES.0, SIDES.1, usize::from(SIDES.0) * 4).unwrap();
    let content = Content::Scene { scene, at: (0, 0) };
    let piece = Piece { content, clip: None, opacity: 1.0 };
    Renderer::with_level(level).draw_stack(&[piece], &mut pixels, damage, &CallingThread);
}

fn drawn(scene: &Scene, level: Level) -> Vec<u8> {
    let mut data = vec![9; usize::from(SIDES.0) * usize::from(SIDES.1) * 4];
    draw_over(scene, &mut data, &[PixelRect::sized(SIDES.0, SIDES.1)], level);
    data
}

/// The largest difference between a channel of two pictures.
fn off(one: &[u8], other: &[u8]) -> u8 {
    one.iter().zip(other).map(|(one, other)| one.abs_diff(*other)).max().unwrap_or(0)
}

/// What every sprite here draws: shapes that fade, meet its sides and
/// leave some of it clear.
fn drawing(painter: &mut Painter<'_>) {
    let all = Rect::new(Point::new(0.0, 0.0), Size::new(41.0, 33.0));
    painter.fill(&RoundedRect::new(all, 9.0), Color::hex("#2050c0"));
    painter.fill(&Circle::new(Point::new(20.0, 16.0), 11.0), RED.with_alpha(0.6));
}

fn sprite() -> Sprite {
    Sprite::draw(Size::new(41.0, 33.0), 1.0, drawing)
}

fn ground(painter: &mut Painter<'_>) {
    painter.fill(&all(), Color::hex("#30363d"));
    painter.fill(&Circle::new(Point::new(150.0, 130.0), 100.0), Color::hex("#e8d8a0"));
}

#[test]
fn a_sprite_on_whole_pixels_shows_what_its_shapes_do_there() {
    let sprite = sprite();
    let corner = Point::new(240.0, 250.0);
    let shown = scene(|painter| painter.sprite(&sprite, Pose::from_corner(corner)));
    let shapes = scene(|painter| {
        let by = Transform::translate(Vector::new(corner.x, corner.y));
        painter.transform(by, drawing);
    });
    let (shown, shapes) = [shown, shapes].map(|scene| drawn(&scene, Level::fallback())).into();
    assert!(off(&shown, &shapes) <= 1, "{}", off(&shown, &shapes));
    assert!(shown.iter().any(|byte| *byte != 0));
}

/// Scenes of sprites in every pose, over a ground and with shapes between.
fn poses() -> Scene {
    let sprite = sprite();
    let small = Sprite::draw(Size::new(41.0, 33.0), 2.0, drawing);
    scene(|painter| {
        ground(painter);
        for number in 0..24 {
            let step = f64::from(number);
            let middle = Point::new(11.3 * step + 17.1, 21.7 * (step % 12.0) + 12.4);
            let pose = Pose::at(middle).turned(0.37 * (step % 9.0));
            let pose = match number % 4 {
                0 => pose,
                1 => pose.sized(0.4 + step / 9.0).faded(0.7),
                2 => pose.tinted(Color::hex("#80ffc0")).as_light(),
                _ => Pose::at(middle).as_light(),
            };
            painter.sprite(if number % 5 == 0 { &small } else { &sprite }, pose);
            if number % 3 == 0 {
                painter.fill(&Circle::new(middle, 7.0), RED.with_alpha(0.5));
            }
        }
    })
}

#[test]
fn the_pixels_beside_an_opaque_sprite_stay_as_they_are() {
    let square = Rect::new(Point::default(), Size::new(80.0, 40.0));
    let opaque = Sprite::draw(square.size, 1.0, |painter| painter.fill(&square, RED));
    // Across the side of a tile, so that neither tile has all its columns.
    let corner = Point::new(210.0, 120.0);
    let shown = scene(|painter| {
        ground(painter);
        painter.sprite(&opaque, Pose::from_corner(corner));
    });
    let shapes = scene(|painter| {
        ground(painter);
        painter.fill(&Rect::new(corner, square.size), RED);
    });
    for level in [Level::fallback(), Level::new()] {
        assert!(drawn(&shown, level) == drawn(&shapes, level));
    }
}

#[test]
fn every_part_of_a_picture_is_drawn_as_the_whole_is_and_alike_on_every_processor() {
    let scene = poses();
    let whole = drawn(&scene, Level::fallback());
    // The ground and the shapes may be a step off; the sprites add none.
    assert!(off(&whole, &drawn(&scene, Level::new())) <= 1);
    let mut parts = drawn(&Scene::new(1.0), Level::fallback());
    for row in 0..SIDES.1.div_ceil(36) {
        let across: Vec<PixelRect> = (0..SIDES.0.div_ceil(52))
            .map(|column| PixelRect { x: column * 52, y: row * 36, width: 52, height: 36 })
            .collect();
        // Two draws of parts beside one another, each of several in a tile.
        for turn in 0..2 {
            let every_other: Vec<_> = across.iter().copied().skip(turn).step_by(2).collect();
            draw_over(&scene, &mut parts, &every_other, Level::fallback());
        }
    }
    assert!(parts == whole);
}

#[test]
fn a_sprite_in_a_group_looks_as_it_does_outside_one() {
    let sprite = sprite();
    let place = |painter: &mut Painter<'_>| {
        painter.sprite(&sprite, Pose::at(Point::new(250.4, 60.0)).turned(0.8));
        painter.sprite(&sprite, Pose::at(Point::new(120.2, 90.7)).sized(1.7).as_light());
        painter.sprite(&sprite, Pose::at(Point::new(60.0, 200.5)).tinted(RED).faded(0.6));
    };
    let outside = drawn(
        &scene(|painter| {
            ground(painter);
            place(painter);
        }),
        Level::fallback(),
    );
    // A blend of what lies beneath with itself, and a clip that leaves all.
    let round = Circle::new(Point::new(150.0, 135.0), 400.0);
    let inside = drawn(
        &scene(|painter| {
            painter.blend(BlendMode::Normal, |painter| {
                ground(painter);
                painter.clip(&round, |painter| place(painter));
            });
        }),
        Level::fallback(),
    );
    assert!(off(&outside, &inside) <= 2, "{}", off(&outside, &inside));
}

#[test]
fn a_group_blends_with_the_sprites_beneath_it() {
    let sprite = sprite();
    let scene_of = |place: &dyn Fn(&mut Painter<'_>, Point)| {
        scene(|painter| {
            ground(painter);
            for number in 0..4 {
                let corner = Point::new(60.0 * f64::from(number) + 20.0, 110.0);
                place(painter, corner);
                let mode =
                    if number % 2 == 0 { BlendMode::Multiply } else { BlendMode::Difference };
                painter.blend(mode, |painter| {
                    let middle = Point::new(corner.x + 40.0, corner.y + 15.0);
                    painter.fill(&Circle::new(middle, 30.0), Color::hex("#c0a040"));
                });
            }
        })
    };
    let laid = scene_of(&|painter, corner| painter.sprite(&sprite, Pose::from_corner(corner)));
    let shapes = scene_of(&|painter, corner| {
        painter.transform(Transform::translate(Vector::new(corner.x, corner.y)), drawing);
    });
    let (laid, shapes) = (drawn(&laid, Level::fallback()), drawn(&shapes, Level::fallback()));
    assert!(off(&laid, &shapes) <= 2, "{}", off(&laid, &shapes));
}

#[test]
fn a_clip_cuts_a_sprite_at_whole_pixels_and_at_a_curve() {
    let sprite = sprite();
    let pose = Pose::at(Point::new(100.0, 100.0));
    let within = Rect::new(Point::new(90.0, 95.0), Size::new(20.0, 100.0));
    let free = drawn(&scene(|painter| painter.sprite(&sprite, pose)), Level::fallback());
    let cut = drawn(
        &scene(|painter| painter.clip(&within, |painter| painter.sprite(&sprite, pose))),
        Level::fallback(),
    );
    for (index, (cut, free)) in cut.chunks(4).zip(free.chunks(4)).enumerate() {
        let (x, y) = (index % usize::from(SIDES.0), index / usize::from(SIDES.0));
        let shows = (90..110).contains(&x) && (95..195).contains(&y);
        assert_eq!(cut, if shows { free } else { &[0; 4] }, "at ({x}, {y})");
    }
    let round = Circle::new(Point::new(100.0, 100.0), 8.0);
    let round = drawn(
        &scene(|painter| painter.clip(&round, |painter| painter.sprite(&sprite, pose))),
        Level::fallback(),
    );
    let at = |x: usize, y: usize| &round[(y * usize::from(SIDES.0) + x) * 4..][..4];
    assert!(at(100, 100)[3] == 255 && at(115, 100) == [0; 4]);
}

#[test]
fn light_brightens_what_is_beneath_and_never_covers_it() {
    let white = Sprite::draw(Size::new(20.0, 20.0), 1.0, |painter| {
        painter.fill(&painter.visible(), Color::hex("#ffffff"));
    });
    let blue = Color::hex("#0040a0");
    let pixel = |pose: Pose| {
        let data = drawn(
            &scene(|painter| {
                painter.fill(&all(), blue);
                painter.sprite(&white, pose);
            }),
            Level::new(),
        );
        <[u8; 4]>::try_from(&data[(50 * usize::from(SIDES.0) + 50) * 4..][..4]).unwrap()
    };
    let pose = Pose::at(Point::new(50.0, 50.0));
    assert_eq!(pixel(pose), [255; 4]);
    let half = pixel(pose.faded(0.5).as_light());
    assert!(half[0].abs_diff(127) <= 1 && half[1].abs_diff(159) <= 1, "{half:?}");
    assert_eq!(pixel(pose.tinted(Color::hex("#000000")).as_light()), [0, 0x40, 0xa0, 255]);
}

#[test]
fn a_backdrop_hides_all_beneath_it_and_a_sprite_squeezed_flat_draws_nothing() {
    let sky = Sprite::draw(all().size, 1.0, |painter| {
        painter.fill(&all(), Color::hex("#101830"));
    });
    let posed = |pose: Pose| {
        let scene = scene(|painter| painter.sprite(&sky, pose));
        // Its pixels are made as it is first drawn.
        drawn(&scene, Level::fallback());
        let Some(Item::Sprite(posed, _)) = scene.items().first() else { panic!("a sprite") };
        posed.clone()
    };
    let tile = Bounds { x0: 0, y0: 0, x1: 256, y1: 256 };
    let corner = Pose::from_corner(Point::new(0.0, 0.0));
    let covers = |posed: &Posed, area| covers(posed, area, Level::fallback());
    assert!(covers(&posed(corner), tile));
    assert!(!covers(&posed(corner), tile.shifted(100, 0)), "past its right side");
    assert!(!covers(&posed(Pose::from_corner(Point::new(0.5, 0.0))), tile));
    let beside = |by: f64| covers(&posed(Pose::from_corner(Point::new(by, -by))), tile);
    assert!(beside(1e-9) && beside(-1e-9), "a corner whose last bits are off is on the pixel");
    assert!(!beside(0.01) && !beside(-0.01), "sampling tells this from the pixel");
    assert!(!covers(&posed(corner.faded(0.9)), tile) && !covers(&posed(corner.as_light()), tile));
    let flat = scene(|painter| {
        painter.transform(Transform::new(1.0, 1.0, 1.0, 1.0, 0.0, 0.0), |painter| {
            painter.sprite(&sprite(), Point::new(60.0, 60.0));
        });
    });
    assert!(drawn(&flat, Level::fallback()).iter().all(|byte| *byte == 0));
}

#[test]
fn a_sprite_shown_much_smaller_is_the_average_of_its_pixels() {
    let stripes = Sprite::draw(Size::new(160.0, 160.0), 1.0, |painter| {
        for column in 0..80 {
            let at = Point::new(f64::from(column) * 2.0, 0.0);
            painter.fill(&Rect::new(at, Size::new(1.0, 160.0)), Color::hex("#ffffff"));
        }
    });
    let pose = Pose::at(Point::new(50.0, 50.0)).sized(0.125);
    let data = drawn(&scene(|painter| painter.sprite(&stripes, pose)), Level::fallback());
    for x in 43..57 {
        let [.., alpha] = data[(50 * usize::from(SIDES.0) + x) * 4..][..4] else { panic!("four") };
        assert!(alpha.abs_diff(128) <= 1, "{alpha} at {x}");
    }
}

#[test]
fn a_sprite_touches_little_more_than_what_it_draws_does() {
    let speck = Sprite::draw(Size::new(80.0, 61.0), 1.0, |painter| {
        painter.fill(&Circle::new(Point::new(51.3, 20.4), 5.2), RED);
    });
    let at = Pose::at(Point::new(150.4, 130.7));
    let turned = [0.0, 0.7, 2.0].map(|angle| at.turned(angle));
    let sizes = [0.07, 0.24, 0.45, 0.9, 1.0, 2.3];
    let poses = turned.iter().flat_map(|pose| sizes.map(|size| (size, pose.sized(size))));
    for (size, pose) in poses.chain([(1.0, Pose::from_corner(Point::new(100.0, 90.0)))]) {
        let scene = scene(|painter| painter.sprite(&speck, pose));
        let data = drawn(&scene, Level::new());
        let Some(Item::Sprite(posed, bounds)) = scene.items().first() else { panic!("a sprite") };
        let area = Bounds { x0: 0, y0: 0, x1: SIDES.0.into(), y1: SIDES.1.into() };
        let mut whole = vec![[0; 4]; usize::from(SIDES.0) * usize::from(SIDES.1)];
        lay((posed, posed.whole()), area, (area, &mut whole), Level::new());
        assert_eq!(whole.as_flattened(), data, "{pose:?}");
        // The box of the dot with its smooth edge, turned, and some room.
        let most = 14.0 * 1.5 * size + 9.0;
        let sides = [bounds.x1 - bounds.x0, bounds.y1 - bounds.y0].map(f64::from);
        assert!(sides.iter().all(|side| *side <= most), "{sides:?} of {most} in {pose:?}");
    }
}

#[test]
fn steps_within_are_those_whose_places_are() {
    for step in [-9_i64, -4, -1, 0, 1, 3, 7] {
        for at in -30_i64..30 {
            let within = steps_within(at, step, 12, 16);
            let expected: Vec<usize> =
                (0..16).filter(|n| (0..12).contains(&(at + step * *n as i64))).collect();
            assert!(within.clone().eq(expected.iter().copied()), "{at} by {step}: {within:?}");
        }
    }
}

/// `posed` over the pixels of `area`, one at a time and one channel after
/// another: what [`lay`] gives, as its module describes it.
fn laid_slowly(posed: &Posed, area: Bounds, pixels: &mut [[u8; 4]], level: Level) {
    let (whole, halvings) = (posed.whole(), posed.halvings());
    let texels = posed.sprite.texels(halvings, level).unwrap();
    let walk = Walk::over(posed.to_scene, whole, halvings).unwrap();
    let texel = |column: i64, row: i64, channel: usize| {
        let [column, row] = [column, row].map(|at| usize::try_from(at).unwrap_or(usize::MAX));
        let within = column < texels.width && row < texels.height;
        u32::from(if within { texels.row(row)[column][channel] } else { 0 })
    };
    let across = usize::try_from(area.x1 - area.x0).unwrap();
    for (y, row) in (area.y0..).zip(pixels.chunks_exact_mut(across)) {
        for (x, to) in (area.x0..).zip(row) {
            let (u, v) = walk.line(x - whole.x0, y - whole.y0).at;
            let part = |place: i64| (place.rem_euclid(ONE) * 256 / ONE) as u32;
            let (column, line) = (u.div_euclid(ONE), v.div_euclid(ONE));
            let between = |one, other, part| (one * (256 - part) + other * part) / 256;
            let sample: [u32; 4] = std::array::from_fn(|channel| {
                let of_row = |row| {
                    let pair = [column, column + 1].map(|column| texel(column, row, channel));
                    between(pair[0], pair[1], part(u))
                };
                let sample = between(of_row(line), of_row(line + 1), part(v));
                sample * u32::from(posed.factors[channel]) / 256
            });
            for (channel, to) in to.iter_mut().enumerate() {
                let hides = if posed.light { sample[channel] } else { sample[3] };
                let left = (u32::from(*to) * (255 - hides)).div_ceil(256);
                *to = u8::try_from(left + sample[channel]).unwrap();
            }
        }
    }
}

/// Sprites by chance in poses by chance, over pixels by chance: whole ones,
/// halved ones, turned about a quarter and by any angle, mirrored, cut to any
/// rectangle, and none of them a pixel off.
#[test]
fn a_sprite_laid_quickly_is_the_one_laid_a_pixel_at_a_time() {
    let mut dice = Dice(0x5a11);
    let sprites: Vec<Sprite> = [1.0, 1.25, 2.0]
        .into_iter()
        .flat_map(|scale| {
            let full = Sprite::draw(Size::new(41.0, 33.0), scale, |painter| {
                painter.fill(&painter.visible(), RED);
                painter.fill(&Circle::new(Point::new(20.0, 16.0), 11.0), Color::hex("#2050c0"));
            });
            let square = Rect::new(Point::new(12.0, 4.0), Size::new(9.0, 17.0));
            let speck = |painter: &mut Painter<'_>| painter.fill(&square, RED);
            [Sprite::draw(Size::new(41.0, 33.0), scale, drawing), full]
                .into_iter()
                .chain([Sprite::draw(Size::new(55.0, 47.0), scale, speck)])
        })
        .collect();
    let half = std::f64::consts::FRAC_PI_2;
    for round in 0..240 {
        let scale = dice.one_of(&[1.0, 1.25, 2.0]);
        let step = dice.one_of(&[1.0, 0.5, 0.0]);
        let mut place = || {
            let at = dice.between(-5.0, 90.0);
            if step > 0.0 { (at / step).round() * step / scale } else { at }
        };
        let at = Point::new(place(), place());
        let pose = if dice.below(3) == 0 { Pose::from_corner(at) } else { Pose::at(at) };
        let any = dice.between(0.0, 6.3);
        let any_size = dice.between(0.02, 3.0);
        let pose = pose
            .turned(dice.one_of(&[0.0, 0.0, 0.0, half, 2.0 * half, any]))
            .sized(dice.one_of(&[1.0, 1.0, 0.5, 0.25, any_size, any_size / 5.0]))
            .faded(dice.one_of(&[1.0, 1.0, 0.4]));
        let pose = if dice.below(3) == 0 { pose.tinted(Color::hex("#80ffc0")) } else { pose };
        let pose = if dice.below(3) == 0 { pose.as_light() } else { pose };
        let flat = Transform::new(dice.one_of(&[1.0, -1.0]), 0.0, 0.0, 1.0, 0.0, 0.0);
        let flat = flat.then(&Transform::translate(Vector::new(40.0, 0.0)));
        let sprite = &sprites[dice.below(sprites.len() as u64) as usize];
        let mut scene = Scene::new(scale);
        Painter::new(&mut scene, all()).transform(flat, |painter| painter.sprite(sprite, pose));
        let Some(Item::Sprite(posed, bounds)) = scene.items().first() else { continue };
        let mut edge = |most: u64| dice.below(most) as i32;
        let area = Bounds { x0: -edge(9), y0: -edge(9), x1: 40 + edge(280), y1: 30 + edge(60) };
        let clip = Bounds { x0: edge(40), y0: edge(30), x1: 40 + edge(280), y1: 30 + edge(60) };
        let clip = if round % 2 == 0 { area } else { clip };
        let across = usize::try_from(area.x1 - area.x0).unwrap();
        // Colors of ground, some of them clear, none with more than its alpha.
        let ground: Vec<[u8; 4]> = (0..across * usize::try_from(area.y1 - area.y0).unwrap())
            .map(|_| {
                let alpha = dice.one_of(&[255, 255, 0, 90]);
                let color = [0; 3].map(|_| dice.below(alpha + 1) as u8);
                [color[0], color[1], color[2], alpha as u8]
            })
            .collect();
        for level in [Level::fallback(), Level::new()] {
            let renderer = Renderer::with_level(level);
            posed.sprite.make(posed.halvings(), &renderer, &CallingThread);
            let (mut quick, mut slow) = (ground.clone(), ground.clone());
            lay((posed, *bounds), clip, (area, &mut quick), level);
            laid_slowly(posed, area, &mut slow, level);
            for (at, (quick, slow)) in quick.iter().zip(&slow).enumerate() {
                let (x, y) = (area.x0 + (at % across) as i32, area.y0 + (at / across) as i32);
                let in_clip = clip.meets(Bounds { x0: x, y0: y, x1: x + 1, y1: y + 1 });
                let expected = if in_clip { slow } else { &ground[at] };
                assert_eq!(quick, expected, "({x}, {y}) in round {round}: {pose:?} at {scale}");
            }
        }
    }
}
