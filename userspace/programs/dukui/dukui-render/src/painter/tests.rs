// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use vello_common::fearless_simd::Level;

use super::*;
use crate::color::ColorSpace;
use crate::geometry::{Circle, Line, RoundedRect, Size};
use crate::scene::Item;
use crate::stroke::Cap;
use crate::tiles::{CallingThread, Pixels, Renderer};

const BLACK: Color = Color::srgb(0.0, 0.0, 0.0);
const RED: Color = Color::srgb(1.0, 0.0, 0.0);

fn rect(x: f64, y: f64, width: f64, height: f64) -> Rect {
    Rect::new(Point::new(x, y), Size::new(width, height))
}

/// Premultiplied RGBA8 of `scene` over transparency, `side` pixels square.
fn drawn(scene: &Scene, side: u16) -> Vec<u8> {
    let mut data = vec![0u8; usize::from(side) * usize::from(side) * 4];
    let mut pixels = Pixels::new(&mut data, side, side, usize::from(side) * 4).unwrap();
    Renderer::with_level(Level::fallback()).draw(scene, &mut pixels, None, &CallingThread);
    data
}

fn pixel(data: &[u8], side: u16, x: usize, y: usize) -> [u8; 4] {
    let at = (y * usize::from(side) + x) * 4;
    data[at..at + 4].try_into().unwrap()
}

fn fill_of(item: &Item) -> &Fill {
    let Item::Fill(fill, _) = item else { panic!("a fill, not {item:?}") };
    fill
}

#[test]
fn a_rect_at_a_scale_of_one_and_a_half_records_device_coordinates() {
    let mut scene = Scene::new(1.5);
    let mut painter = Painter::new(&mut scene, rect(0.0, 0.0, 100.0, 100.0));
    painter.fill(&rect(10.0, 20.0, 30.0, 40.0), RED);
    let Geometry::Rect(device) = &fill_of(&scene.items()[0]).geometry else {
        panic!("a rectangle")
    };
    assert_eq!(*device, kurbo::Rect::new(15.0, 30.0, 60.0, 90.0));
}

#[test]
fn a_painter_says_how_much_larger_things_show() {
    let mut scene = Scene::new(2.0);
    let mut painter = Painter::new(&mut scene, rect(0.0, 0.0, 100.0, 100.0));
    assert_eq!(painter.magnified(), 1.0, "the screen's scale is not counted");
    painter.transform(Transform::scale(3.0), |painter| {
        painter.transform(Transform::rotate(0.7), |painter| {
            assert!((painter.magnified() - 3.0).abs() < 1e-9);
        });
    });
}

#[test]
fn a_translated_rect_stays_a_rect_and_a_rotated_one_becomes_a_path() {
    let mut scene = Scene::new(1.0);
    let mut painter = Painter::new(&mut scene, rect(0.0, 0.0, 100.0, 100.0));
    let square = rect(0.0, 0.0, 10.0, 10.0);
    painter.transform(Transform::translate(Vector::new(5.0, 6.0)), |p| p.fill(&square, RED));
    painter.transform(Transform::rotate(0.5), |p| p.fill(&square, RED));
    let items = scene.items();
    let Geometry::Rect(moved) = &fill_of(&items[0]).geometry else { panic!("a rectangle") };
    assert_eq!(*moved, kurbo::Rect::new(5.0, 6.0, 15.0, 16.0));
    assert!(matches!(fill_of(&items[1]).geometry, Geometry::Path(_)));
}

#[test]
fn a_stroke_of_a_line_at_width_two_covers_the_pixels_beside_it() {
    let mut scene = Scene::new(1.0);
    let mut painter = Painter::new(&mut scene, rect(0.0, 0.0, 16.0, 16.0));
    let line = Line::new(Point::new(2.0, 8.0), Point::new(12.0, 8.0));
    painter.stroke(&line, BLACK, &StrokeStyle::new(2.0).cap(Cap::Butt));
    let data = drawn(&scene, 16);
    for x in 2..12 {
        assert_eq!(pixel(&data, 16, x, 7), [0, 0, 0, 255], "above the line at {x}");
        assert_eq!(pixel(&data, 16, x, 8), [0, 0, 0, 255], "below the line at {x}");
        assert_eq!(pixel(&data, 16, x, 6), [0; 4], "two above at {x}");
        assert_eq!(pixel(&data, 16, x, 9), [0; 4], "two below at {x}");
    }
    assert_eq!(pixel(&data, 16, 1, 8), [0; 4]);
    assert_eq!(pixel(&data, 16, 12, 8), [0; 4]);
}

#[test]
fn a_stroke_with_no_width_or_dashes_that_add_to_nothing_draws_nothing() {
    let mut scene = Scene::new(1.0);
    let mut painter = Painter::new(&mut scene, rect(0.0, 0.0, 16.0, 16.0));
    let line = Line::new(Point::new(2.0, 8.0), Point::new(12.0, 8.0));
    painter.stroke(&line, BLACK, &StrokeStyle::new(0.0));
    painter.stroke(&line, BLACK, &StrokeStyle::new(2.0).dashes(&[0.0, 0.0]));
    assert!(scene.is_empty());
}

#[test]
fn nested_clip_transform_and_opacity_restore_the_transform_and_balance_the_groups() {
    let mut scene = Scene::new(1.0);
    let mut painter = Painter::new(&mut scene, rect(0.0, 0.0, 100.0, 100.0));
    let square = rect(0.0, 0.0, 10.0, 10.0);
    painter.clip(&rect(0.0, 0.0, 50.0, 50.0), |p| {
        p.transform(Transform::translate(Vector::new(20.0, 0.0)), |p| {
            p.opacity(0.5, |p| {
                p.fill(&square, RED);
                assert_eq!(p.visible(), rect(-20.0, 0.0, 100.0, 100.0));
            });
            p.fill(&square, RED);
        });
        p.fill(&square, RED);
    });
    painter.fill(&square, RED);
    assert_eq!(painter.visible(), rect(0.0, 0.0, 100.0, 100.0));
    let kinds: Vec<&str> = scene
        .items()
        .iter()
        .map(|item| match item {
            Item::Fill(..) => "fill",
            Item::Sprite(..) => "sprite",
            Item::Live(..) => "live",
            Item::Begin(group) => match group.kind {
                GroupKind::Clip(_) => "clip",
                GroupKind::Layer { .. } => "layer",
                GroupKind::Blur { .. } => "blur",
                GroupKind::Moved { .. } => "moved",
                GroupKind::Part { .. } => "part",
            },
            Item::End => "end",
            Item::Shadow(..) => "shadow",
            Item::Glyphs(..) => "glyphs",
        })
        .collect();
    assert_eq!(kinds, ["clip", "layer", "fill", "end", "fill", "fill", "end", "fill"]);
    let Geometry::Rect(inner) = &fill_of(&scene.items()[2]).geometry else { panic!("a rectangle") };
    assert_eq!(inner.x0, 20.0);
    let Geometry::Rect(outer) = &fill_of(&scene.items()[5]).geometry else { panic!("a rectangle") };
    assert_eq!(outer.x0, 0.0);
}

#[test]
fn a_group_that_records_nothing_is_dropped_and_still_ended_once() {
    let mut scene = Scene::new(1.0);
    let mut painter = Painter::new(&mut scene, rect(0.0, 0.0, 100.0, 100.0));
    painter.clip(&rect(0.0, 0.0, 50.0, 50.0), |_| {});
    painter.blur(3.0, |_| {});
    painter.blend(BlendMode::Multiply, |_| {});
    assert!(scene.is_empty());
}

#[test]
fn opacity_zero_records_nothing_and_does_not_call_the_closure() {
    let mut scene = Scene::new(1.0);
    let mut painter = Painter::new(&mut scene, rect(0.0, 0.0, 100.0, 100.0));
    painter.opacity(0.0, |_| panic!("not drawn"));
    painter.opacity(-1.0, |_| panic!("not drawn"));
    painter.opacity(f32::NAN, |_| panic!("not drawn"));
    assert!(scene.is_empty());
}

#[test]
fn opacity_one_draws_with_no_layer() {
    let mut scene = Scene::new(1.0);
    let mut painter = Painter::new(&mut scene, rect(0.0, 0.0, 100.0, 100.0));
    painter.opacity(3.0, |p| p.fill(&rect(0.0, 0.0, 10.0, 10.0), RED));
    assert_eq!(scene.items().len(), 1);
}

#[test]
fn a_gradients_stops_are_srgb_and_pad() {
    let mut scene = Scene::new(2.0);
    let mut painter = Painter::new(&mut scene, rect(0.0, 0.0, 100.0, 100.0));
    let gradient = Gradient::linear(
        Point::new(0.0, 0.0),
        Point::new(10.0, 0.0),
        [(0.0, Color::srgb(1.0, 0.0, 0.0)), (1.0, Color::srgb(0.0, 0.0, 1.0))],
    )
    .interpolate(ColorSpace::Srgb);
    painter.fill(&rect(0.0, 0.0, 10.0, 10.0), gradient);
    let Brush::Gradient(recorded, transform) = &fill_of(&scene.items()[0]).brush else {
        panic!("a gradient")
    };
    assert_eq!(recorded.interpolation_cs, ColorSpaceTag::Srgb);
    assert_eq!(recorded.extend, Extend::Pad);
    assert_eq!(*transform, kurbo::Affine::scale(2.0));
    let first = recorded.stops.first().unwrap();
    let last = recorded.stops.last().unwrap();
    assert_eq!(first.color.to_alpha_color::<Srgb>().components, [1.0, 0.0, 0.0, 1.0]);
    assert_eq!(last.color.to_alpha_color::<Srgb>().components, [0.0, 0.0, 1.0, 1.0]);
}

#[test]
fn a_gradient_fills_from_one_stop_to_the_other() {
    let mut scene = Scene::new(1.0);
    let mut painter = Painter::new(&mut scene, rect(0.0, 0.0, 16.0, 16.0));
    let gradient = Gradient::linear(
        Point::new(0.0, 0.0),
        Point::new(16.0, 0.0),
        [(0.0, Color::srgb(1.0, 0.0, 0.0)), (1.0, Color::srgb(0.0, 0.0, 1.0))],
    )
    .interpolate(ColorSpace::Srgb);
    painter.transform(Transform::translate(Vector::new(0.0, 0.0)), |p| {
        p.fill(&rect(0.0, 0.0, 16.0, 16.0), gradient);
    });
    let data = drawn(&scene, 16);
    let left = pixel(&data, 16, 0, 8);
    let right = pixel(&data, 16, 15, 8);
    assert!(left[0] > 230 && left[2] < 25, "{left:?}");
    assert!(right[2] > 230 && right[0] < 25, "{right:?}");
}

#[test]
fn a_shadow_darkens_outside_the_rect_up_to_about_three_deviations() {
    let mut scene = Scene::new(1.0);
    let mut painter = Painter::new(&mut scene, rect(0.0, 0.0, 120.0, 120.0));
    // A blur of 8 is a standard deviation of 4, so the shadow ends near 12 beyond the rect.
    let shadow = Shadow::new(Vector::new(0.0, 0.0), 8.0, BLACK);
    painter.shadow(&rect(40.0, 40.0, 40.0, 40.0), &shadow);
    let data = drawn(&scene, 120);
    assert_eq!(pixel(&data, 120, 60, 60)[3], 255);
    let near = pixel(&data, 120, 82, 60)[3];
    assert!(near > 0 && near < 128, "{near}");
    assert_eq!(pixel(&data, 120, 80 + 13, 60), [0; 4]);
    assert_eq!(pixel(&data, 120, 60, 40 - 14), [0; 4]);
}

#[test]
fn a_shadow_moves_by_its_offset_in_the_painters_space() {
    let mut scene = Scene::new(2.0);
    let mut painter = Painter::new(&mut scene, rect(0.0, 0.0, 60.0, 60.0));
    painter.shadow(&rect(10.0, 10.0, 10.0, 10.0), &Shadow::new(Vector::new(10.0, 0.0), 0.0, BLACK));
    let data = drawn(&scene, 120);
    assert_eq!(pixel(&data, 120, 25, 30)[3], 0);
    assert_eq!(pixel(&data, 120, 45, 30)[3], 255);
    assert_eq!(pixel(&data, 120, 70, 30)[3], 0);
}

#[test]
fn a_blur_of_a_small_shape_spreads_it() {
    let mut scene = Scene::new(1.0);
    let mut painter = Painter::new(&mut scene, rect(0.0, 0.0, 64.0, 64.0));
    painter.blur(3.0, |p| p.fill(&rect(28.0, 28.0, 8.0, 8.0), BLACK));
    let data = drawn(&scene, 64);
    let middle = pixel(&data, 64, 32, 32)[3];
    assert!(middle > 0 && middle < 255, "{middle}");
    let beside = pixel(&data, 64, 24, 32)[3];
    assert!(beside > 0 && beside < middle, "{beside}");
    assert_eq!(pixel(&data, 64, 32, 32 + 4 + 10), [0; 4]);
    for channel in 0..3 {
        assert!(pixel(&data, 64, 30, 30)[channel] <= pixel(&data, 64, 30, 30)[3]);
    }
}

#[test]
fn a_blur_of_zero_draws_its_contents_unblurred() {
    let mut scene = Scene::new(1.0);
    let mut painter = Painter::new(&mut scene, rect(0.0, 0.0, 16.0, 16.0));
    painter.blur(0.0, |p| p.fill(&rect(4.0, 4.0, 8.0, 8.0), BLACK));
    assert_eq!(scene.items().len(), 1);
}

#[test]
fn a_blur_scales_with_the_transform() {
    let mut scene = Scene::new(2.0);
    let mut painter = Painter::new(&mut scene, rect(0.0, 0.0, 64.0, 64.0));
    painter.transform(Transform::scale(1.5), |p| {
        p.blur(2.0, |p| p.fill(&rect(1.0, 1.0, 2.0, 2.0), RED));
    });
    let Item::Begin(group) = &scene.items()[0] else { panic!("a group") };
    let GroupKind::Blur { sigma } = group.kind else { panic!("a blur") };
    assert!((sigma - 6.0).abs() < 1e-12, "{sigma}");
}

#[test]
fn a_mask_cuts_a_layer_to_a_circle() {
    let mut scene = Scene::new(1.0);
    let mut painter = Painter::new(&mut scene, rect(0.0, 0.0, 40.0, 40.0));
    let circle = Circle::new(Point::new(20.0, 20.0), 10.0);
    painter.layer(1.0, Some(Mask::shape(&circle)), |p| p.fill(&rect(0.0, 0.0, 40.0, 40.0), BLACK));
    let data = drawn(&scene, 40);
    assert_eq!(pixel(&data, 40, 20, 20), [0, 0, 0, 255]);
    assert_eq!(pixel(&data, 40, 2, 2), [0; 4]);
    assert_eq!(pixel(&data, 40, 37, 20), [0; 4]);
}

#[test]
fn a_gradient_mask_fades_a_layer() {
    let mut scene = Scene::new(1.0);
    let mut painter = Painter::new(&mut scene, rect(0.0, 0.0, 32.0, 8.0));
    let fade = Gradient::linear(
        Point::new(0.0, 0.0),
        Point::new(32.0, 0.0),
        [(0.0, Color::srgb(1.0, 1.0, 1.0)), (1.0, Color::srgb(1.0, 1.0, 1.0).with_alpha(0.0))],
    )
    .interpolate(ColorSpace::Srgb);
    painter.layer(1.0, Some(Mask::gradient(fade)), |p| p.fill(&rect(0.0, 0.0, 32.0, 8.0), BLACK));
    let data = drawn(&scene, 32);
    let (start, end) = (pixel(&data, 32, 1, 4)[3], pixel(&data, 32, 30, 4)[3]);
    assert!(start > 230 && end < 25, "{start} to {end}");
}

fn picture(side: u16, pixels: &[[u8; 4]]) -> Image {
    Image::new(side, side, pixels.concat(), crate::image::Alpha::Premultiplied).unwrap()
}

fn quadrants() -> Image {
    picture(2, &[[255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255], [90, 90, 0, 90]])
}

fn flat(side: u16, color: [u8; 4]) -> Image {
    picture(side, &vec![color; usize::from(side) * usize::from(side)])
}

#[test]
fn a_picture_at_a_whole_pixel_place_and_its_own_size_gives_its_pixels_back() {
    let pixels: Vec<[u8; 4]> = (0..16u8).map(|i| [i * 9, i * 3, i, i * 9 + 100]).collect();
    let image = picture(4, &pixels);
    let mut scene = Scene::new(1.0);
    Painter::new(&mut scene, rect(0.0, 0.0, 16.0, 16.0)).image(&image, rect(5.0, 3.0, 4.0, 4.0));
    let data = drawn(&scene, 16);
    for (i, expected) in pixels.iter().enumerate() {
        assert_eq!(&pixel(&data, 16, 5 + i % 4, 3 + i / 4), expected, "pixel {i}");
    }
    assert_eq!(pixel(&data, 16, 4, 3), [0; 4]);
    assert_eq!(pixel(&data, 16, 9, 3), [0; 4]);
}

#[test]
fn a_stretched_picture_covers_its_rect_with_its_colors() {
    let mut scene = Scene::new(1.0);
    Painter::new(&mut scene, rect(0.0, 0.0, 32.0, 32.0))
        .image(&quadrants(), rect(0.0, 0.0, 32.0, 32.0));
    let data = drawn(&scene, 32);
    assert_eq!(pixel(&data, 32, 2, 2), [255, 0, 0, 255]);
    assert_eq!(pixel(&data, 32, 29, 2), [0, 255, 0, 255]);
    assert_eq!(pixel(&data, 32, 2, 29), [0, 0, 255, 255]);
    assert_eq!(pixel(&data, 32, 29, 29), [90, 90, 0, 90]);
}

#[test]
fn scaling_a_flat_picture_up_or_down_changes_only_its_size() {
    let color = [40, 120, 200, 255];
    for (side, device) in [(8.0, 32.0), (40.0, 4.0), (8.0, 11.5)] {
        let mut scene = Scene::new(1.0);
        let mut painter = Painter::new(&mut scene, rect(0.0, 0.0, 48.0, 48.0));
        painter.image(&flat(side as u16, color), rect(0.0, 0.0, device, device));
        let data = drawn(&scene, 48);
        for (x, y) in [(0, 0), (1, 1), (device as usize - 2, device as usize / 2)] {
            let found = pixel(&data, 48, x, y);
            assert!(
                found.iter().zip(color).all(|(f, c)| f.abs_diff(c) <= 1),
                "{found:?} at {x},{y}"
            );
        }
        assert_eq!(pixel(&data, 48, device as usize + 2, 0), [0; 4]);
    }
}

#[test]
fn an_image_paint_places_the_picture_at_its_natural_size_and_pads_its_edges() {
    let mut scene = Scene::new(1.0);
    let mut painter = Painter::new(&mut scene, rect(0.0, 0.0, 16.0, 16.0));
    painter.fill(&rect(0.0, 0.0, 6.0, 6.0), quadrants());
    let data = drawn(&scene, 16);
    assert_eq!(pixel(&data, 16, 0, 0), [255, 0, 0, 255]);
    assert_eq!(pixel(&data, 16, 1, 0), [0, 255, 0, 255]);
    assert_eq!(pixel(&data, 16, 5, 0), [0, 255, 0, 255]);
    assert_eq!(pixel(&data, 16, 0, 5), [0, 0, 255, 255]);
    assert_eq!(pixel(&data, 16, 5, 5), [90, 90, 0, 90]);
}

#[test]
fn an_image_mask_cuts_a_layer_to_the_pictures_alpha() {
    let halves =
        Image::new(2, 1, [[0, 0, 0, 255], [0, 0, 0, 0]].concat(), crate::image::Alpha::Straight)
            .unwrap();
    let mut scene = Scene::new(1.0);
    let mut painter = Painter::new(&mut scene, rect(0.0, 0.0, 16.0, 8.0));
    let mask = Mask::image(&halves, rect(0.0, 0.0, 16.0, 8.0));
    painter.layer(1.0, Some(mask), |p| p.fill(&rect(0.0, 0.0, 16.0, 8.0), RED));
    let data = drawn(&scene, 16);
    assert_eq!(pixel(&data, 16, 2, 4), [255, 0, 0, 255]);
    assert_eq!(pixel(&data, 16, 13, 4), [0; 4]);
}

#[test]
fn a_picture_is_sampled_as_finely_as_its_mapping_needs() {
    let low = |a: f64, d: f64, e: f64| sampling(&Affine::new([a, 0.0, 0.0, d, e, 2.0]));
    assert_eq!(low(1.0, 1.0, 5.0), ImageQuality::Low);
    assert_eq!(low(1.0, 1.0, 5.5), ImageQuality::Medium);
    assert_eq!(low(2.0, 2.0, 0.0), ImageQuality::Medium);
    assert_eq!(low(0.5, 0.5, 0.0), ImageQuality::Medium);
    assert_eq!(low(0.49, 1.0, 0.0), ImageQuality::High);
    assert_eq!(low(1.0, 0.25, 0.0), ImageQuality::High);
}

fn glyph_run(size: f32) -> GlyphRun {
    let font = crate::glyph::tests::font();
    let glyphs = crate::glyph::tests::line(&font, size, "Tx", 10.0, 20.0);
    GlyphRun::new(font, size, glyphs)
}

#[test]
fn text_moved_and_scaled_evenly_is_drawn_from_the_glyph_cache_in_device_pixels() {
    let mut scene = Scene::new(2.0);
    let mut painter = Painter::new(&mut scene, rect(0.0, 0.0, 100.0, 100.0));
    let run = glyph_run(12.0);
    painter.transform(Transform::translate(Vector::new(5.0, 0.5)), |p| {
        p.glyphs(&run, BLACK, Antialias::Lcd(crate::glyph::Subpixel::HorizontalRgb));
    });
    let [Item::Glyphs(drawn, _)] = scene.items() else { panic!("one run") };
    assert_eq!(drawn.size, 24.0);
    assert_eq!((drawn.glyphs[0].x, drawn.glyphs[0].y), (30.0, 41.0));
    assert_eq!(drawn.antialias, Antialias::Gray, "LCD text is gray at scale 2");
}

#[test]
fn rotated_and_very_large_text_is_filled_from_outlines() {
    for (transform, size) in [(Transform::rotate(0.3), 12.0), (Transform::identity(), 300.0)] {
        let mut scene = Scene::new(1.0);
        let mut painter = Painter::new(&mut scene, rect(0.0, 0.0, 100.0, 100.0));
        painter.transform(transform, |p| p.glyphs(&glyph_run(size), BLACK, Antialias::Gray));
        assert_eq!(scene.items().len(), 2, "two glyphs");
        assert!(scene.items().iter().all(|item| matches!(item, Item::Fill(..))));
    }
}

#[test]
fn invisible_text_records_nothing() {
    let mut scene = Scene::new(1.0);
    let mut painter = Painter::new(&mut scene, rect(0.0, 0.0, 100.0, 100.0));
    painter.glyphs(&glyph_run(12.0), BLACK.with_alpha(0.0), Antialias::Gray);
    assert!(scene.is_empty());
}

/// A shadow, a blurred group, a clip, a gradient and a mask, 40 by 30 from
/// `corner` on.
fn draw_everything(painter: &mut Painter<'_>, corner: Point) {
    let at = |x: f64, y: f64, width: f64, height: f64| {
        Rect::new(Point::new(corner.x + x, corner.y + y), Size::new(width, height))
    };
    let blue = Color::hex("#336699");
    painter.shadow(&at(4.0, 4.0, 30.0, 20.0), &Shadow::new(Vector::new(1.0, 2.0), 6.0, blue));
    painter.blur(1.5, |painter| painter.fill(&at(10.0, 6.0, 8.0, 8.0), Color::hex("#CC3300")));
    let round = RoundedRect::new(at(2.0, 2.0, 24.0, 24.0), 9.0);
    let across = Gradient::linear(
        Point::new(corner.x, corner.y),
        Point::new(corner.x + 26.0, corner.y),
        [(0.0, blue), (1.0, Color::hex("#FFEE88"))],
    );
    painter.clip(&round, |painter| {
        painter.opacity(0.7, |painter| painter.fill(&at(0.0, 0.0, 40.0, 14.0), across));
    });
    painter.stroke(&round, blue, &StrokeStyle::new(1.5));
}

#[test]
fn what_is_drawn_again_elsewhere_has_the_pixels_of_drawing_it_there() {
    let drawn_in = |scale: f64, draw: &dyn Fn(&mut Painter<'_>)| {
        let mut scene = Scene::new(scale);
        let visible = Rect::new(Point::new(0.0, 0.0), Size::new(300.0, 300.0));
        draw(&mut Painter::new(&mut scene, visible));
        drawn(&scene, 300)
    };
    for scale in [1.0, 1.5] {
        // Across the edges of the renderer's tiles, and moved twice.
        let place = Point::new(108.0, 160.0);
        let there = drawn_in(scale, &|painter| draw_everything(painter, place));
        let again = drawn_in(scale, &|painter| {
            let first = Point::new(8.0, 4.0);
            let mut apart = Scene::new(scale);
            let mut early = Painter::new(&mut apart, painter.visible());
            let at = |corner| Rect::new(corner, Size::new(150.0, 100.0));
            let kept = early.keep(at(first), |painter| draw_everything(painter, first));
            let second = Point::new(20.0, 40.0);
            let kept = early.keep(at(second), |painter| assert!(painter.draw_again(&kept, second)));
            assert!(painter.draw_again(&kept, place));
        });
        assert!(there == again, "at {scale}");
    }
}

#[test]
fn what_would_look_other_than_before_is_not_drawn_again() {
    let mut scene = Scene::new(1.0);
    let visible = Rect::new(Point::new(0.0, 0.0), Size::new(100.0, 100.0));
    let mut painter = Painter::new(&mut scene, visible);
    let corner = Point::new(10.0, 10.0);
    let place = Rect::new(corner, Size::new(150.0, 100.0));
    let drawn = painter.keep(place, |painter| draw_everything(painter, corner));
    assert!(painter.draw_again(&drawn, corner));
    assert!(painter.draw_again(&drawn, Point::new(10.0 + 1e-9, 12.0)));
    assert!(!painter.draw_again(&drawn, Point::new(10.5, 10.0)), "a part of a pixel");
    painter.transform(Transform::scale(2.0), |painter| {
        assert!(!painter.draw_again(&drawn, corner), "at another scale");
    });
    painter.opacity(0.5, |painter| {
        assert!(!painter.draw_again(&drawn, corner), "where LCD text is gray");
    });
}

#[test]
fn what_is_kept_is_drawn_whole_however_little_of_it_is_in_view() {
    let mut scene = Scene::new(1.0);
    let visible = Rect::new(Point::new(0.0, 0.0), Size::new(100.0, 100.0));
    let mut painter = Painter::new(&mut scene, visible);
    painter.transform(Transform::translate(Vector::new(50.0, 0.0)), |painter| {
        let place = Rect::new(Point::new(40.0, 90.0), Size::new(80.0, 30.0));
        painter.keep(place, |painter| {
            let seen = painter.visible();
            assert_eq!(seen, Rect::from_points(Point::new(-50.0, 0.0), Point::new(120.0, 120.0)));
        });
        assert_eq!(painter.visible().right(), 50.0, "and only while it is drawn");
    });
}
