// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use super::*;
use crate::tiles::CallingThread;

const WHITE: Color = Color::hex("#ffffff");

fn filled(width: f64, height: f64, scale: f64) -> Sprite {
    Sprite::draw(Size::new(width, height), scale, |painter| {
        painter.fill(&painter.visible(), WHITE);
    })
}

#[test]
fn a_sprite_has_the_pixels_its_box_touches_at_its_scale() {
    assert_eq!(filled(40.0, 10.0, 1.0).pixels(), (40, 10));
    assert_eq!(filled(40.0, 10.1, 1.25).pixels(), (50, 13));
    // 1.1 times 30 is a little over 33 in binary.
    assert_eq!(filled(30.0, 0.0, 1.1).pixels(), (33, 1));
    assert_eq!(filled(f64::INFINITY, f64::NAN, 1.0).pixels().0, LARGEST);
}

#[test]
fn its_pixels_are_made_once_and_a_copy_shares_them() {
    let sprite = filled(5.0, 3.0, 1.0);
    let copy = sprite.clone();
    let (renderer, level) = (Renderer::new(), Renderer::new().level());
    assert!(sprite.texels(0, level).is_none());
    sprite.make(2, &renderer, &CallingThread);
    let texels = copy.texels(0, level).unwrap();
    assert!(texels.opaque && copy.is(&sprite) && !copy.is(&filled(5.0, 3.0, 1.0)));
    // A ring of clear pixels is around them.
    assert_eq!((texels.width, texels.height), (7, 5));
    assert!(texels.row(0).iter().chain(texels.row(4)).all(|pixel| *pixel == [0; 4]));
    assert_eq!(texels.row(2)[0], [0; 4]);
    assert_eq!(texels.row(2)[1..6], [[255; 4]; 5]);
    // The last column of half its size is half clear, and so is its last row.
    let half = copy.texels(1, level).unwrap();
    assert_eq!((half.width, half.height), (5, 4));
    assert_eq!(half.row(1)[1..4], [[255; 4], [255; 4], [128; 4]]);
    assert_eq!(half.row(2)[1..4], [[128; 4], [128; 4], [64; 4]]);
    assert_eq!(copy.texels(2, level).map(|texels| texels.width), Some(4));
}

#[test]
fn a_sprite_of_pixels_shows_them_as_they_are() {
    let (blue, half_red) = ([255, 0, 0, 255], [0, 0, 128, 128]);
    let rows = [[blue, half_red].concat(), [half_red, blue].concat(), [blue, blue].concat()];
    let made = |size| Sprite::from_rows(size, 2.0, rows.iter().map(Vec::as_slice));
    let sprite = made((2, 3)).unwrap();
    assert_eq!((sprite.pixels(), sprite.size()), ((2, 3), Size::new(1.0, 1.5)));
    let level = Renderer::new().level();
    let texels = sprite.texels(0, level).unwrap();
    assert!(!texels.opaque);
    assert_eq!(texels.row(1), [[0; 4], [0, 0, 255, 255], [128, 0, 0, 128], [0; 4]]);

    // Drawn where its pixels lie on the target's, it is copied.
    let mut scene = Scene::new(2.0);
    let all = Rect::new(Point::new(0.0, 0.0), Size::new(4.0, 4.0));
    Painter::new(&mut scene, all).sprite(&sprite, Pose::from_corner(Point::new(1.0, 1.0)));
    let mut pixels = vec![0; 8 * 8 * 4];
    let mut target = Pixels::new(&mut pixels, 8, 8, 32).unwrap();
    Renderer::new().draw(&scene, &mut target, None, &CallingThread);
    let pixel = |x: usize, y: usize| &pixels[(y * 8 + x) * 4..][..4];
    assert_eq!((pixel(2, 2), pixel(3, 2)), (&[0, 0, 255, 255][..], &[128, 0, 0, 128][..]));
    assert_eq!((pixel(1, 2), pixel(4, 2), pixel(2, 5)), (&[0; 4][..], &[0; 4][..], &[0; 4][..]));

    // Halved, it is the average of its own.
    sprite.make(1, &Renderer::new(), &CallingThread);
    assert_eq!(sprite.texels(1, level).unwrap().row(1)[1], [64, 0, 128, 192]);
}

#[test]
fn rows_that_are_no_picture_make_none() {
    let row = [0_u8; 8];
    let of = |size, rows: usize| Sprite::from_rows(size, 1.0, std::iter::repeat_n(&row[..], rows));
    assert!(of((2, 3), 3).is_some());
    for (size, rows) in [((2, 3), 2), ((2, 3), 4), ((3, 3), 3), ((1, 3), 3), ((0, 0), 0)] {
        assert!(of(size, rows).is_none(), "{size:?} of {rows} rows");
    }
    // A color brighter than its alpha allows is held to it.
    let sprite = Sprite::from_rows((1, 1), 1.0, [&[255, 9, 100, 64][..]]).unwrap();
    assert_eq!(sprite.texels(0, Level::fallback()).unwrap().row(1)[1], [64, 9, 64, 64]);
}

/// A golden image looks the same whatever drew its sprites before it.
#[test]
fn a_renderer_with_no_instructions_of_the_machine_has_pixels_of_its_own() {
    let sprite = filled(5.0, 3.0, 1.0);
    let plain = Renderer::with_level(Level::fallback());
    sprite.make(0, &plain, &CallingThread);
    assert!(sprite.texels(0, Level::fallback()).is_some());
    let own = Renderer::new().level();
    assert_eq!(sprite.texels(0, own).is_some(), own.is_fallback());
}

#[test]
fn it_is_sampled_from_pixels_no_smaller_than_those_it_shows_on() {
    let expected = [(3.0, 0), (1.0, 0), (0.51, 0), (0.5, 1), (0.26, 1), (0.25, 2), (0.001, 4)];
    for (scale, halvings) in expected {
        assert_eq!(halvings_for(scale), halvings, "at {scale}");
    }
}

#[test]
fn a_pose_moves_turns_and_sizes_about_the_middle() {
    let size = Size::new(10.0, 6.0);
    let near = |one: Point, other: Point| {
        assert!((one.x - other.x).abs() < 1e-9 && (one.y - other.y).abs() < 1e-9, "{one:?}");
    };
    let to = |pose: Pose, x, y| pose.transform(size).apply(Point::new(x, y));
    let at = Pose::at(Point::new(100.0, 50.0));
    near(to(at, 5.0, 3.0), Point::new(100.0, 50.0));
    near(to(at, 0.0, 0.0), Point::new(95.0, 47.0));
    near(to(Pose::from_corner(Point::new(8.0, 9.0)), 0.0, 0.0), Point::new(8.0, 9.0));
    // A quarter turn takes the right side down.
    let turned = at.turned(std::f64::consts::FRAC_PI_2);
    near(to(turned, 10.0, 3.0), Point::new(100.0, 55.0));
    near(to(turned.sized(2.0), 10.0, 3.0), Point::new(100.0, 60.0));
    near(to(turned.sized(2.0), 5.0, 3.0), Point::new(100.0, 50.0));
}

#[test]
fn a_tint_and_a_fade_multiply_each_channel() {
    let pose = Pose::from(Point::new(0.0, 0.0));
    assert_eq!(pose.factors(), [256; 4]);
    assert_eq!(pose.faded(0.5).factors(), [128; 4]);
    let red = Color::rgb8(255, 0, 0).with_alpha(0.5);
    assert_eq!(pose.tinted(red).factors(), [128, 0, 0, 128]);
    assert_eq!(pose.tinted(red).faded(0.5).factors(), [64, 0, 0, 64]);
    assert_eq!(pose.faded(7.0).factors(), [256; 4]);
    assert_eq!(pose.faded(f32::NAN).factors(), [0; 4]);
}
