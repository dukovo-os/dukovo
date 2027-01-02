// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use moxcms::ColorProfile;

use super::*;

fn display_p3() -> Profile {
    Profile::Icc(ColorProfile::new_display_p3().encode().unwrap().into())
}

fn picture(pixels: &[[u8; 4]], alpha: Alpha) -> Image {
    let bytes = pixels.concat();
    Image::new(u16::try_from(pixels.len()).unwrap(), 1, bytes, alpha).unwrap()
}

fn drawn(image: &Image) -> Vec<[u8; 4]> {
    image.pixmap().data_as_u8_slice().as_chunks::<4>().0.to_vec()
}

#[test]
fn a_picture_needs_a_size_and_four_bytes_a_pixel() {
    assert_eq!(Image::new(0, 1, vec![], Alpha::Straight).unwrap_err(), ImageError::Empty);
    assert_eq!(Image::new(3, 0, vec![], Alpha::Straight).unwrap_err(), ImageError::Empty);
    assert_eq!(
        Image::new(2, 2, vec![0; 15], Alpha::Straight).unwrap_err(),
        ImageError::Length { expected: 16, actual: 15 }
    );
    assert!(Image::new(2, 2, vec![0; 16], Alpha::Premultiplied).is_ok());
}

#[test]
fn straight_srgb_is_premultiplied_and_premultiplied_srgb_is_kept() {
    let straight =
        picture(&[[200, 100, 50, 128], [10, 20, 30, 0], [9, 8, 7, 255]], Alpha::Straight);
    assert_eq!(drawn(&straight), [[100, 50, 25, 128], [0, 0, 0, 0], [9, 8, 7, 255]]);
    let premultiplied =
        picture(&[[100, 50, 25, 128], [0, 0, 0, 0], [9, 8, 7, 255]], Alpha::Premultiplied);
    assert_eq!(drawn(&premultiplied), drawn(&straight));
    assert_eq!(premultiplied.profile_used(), Profile::Srgb);
}

#[test]
fn a_picture_shrinks_in_its_shape_and_never_grows() {
    let colors = [[200, 100, 50, 255]; 32];
    let wide = Image::new(8, 4, colors.concat(), Alpha::Premultiplied).unwrap();
    let small = wide.shrunk_within(4, 4);
    assert_eq!((small.width(), small.height()), (4, 2));
    assert_eq!(drawn(&small), [[200, 100, 50, 255]; 8]);
    let same = wide.shrunk_within(100, 100);
    assert_eq!((same.width(), same.height()), (8, 4));
    // What shows through is counted once.
    let half = Image::new(2, 1, [[100, 50, 25, 128]; 2].concat(), Alpha::Premultiplied).unwrap();
    assert_eq!(drawn(&half.shrunk_within(1, 1)), [[100, 50, 25, 128]]);
}

#[test]
fn a_channel_above_its_alpha_is_held_to_it() {
    let image = picture(&[[255, 3, 0, 100]], Alpha::Premultiplied);
    assert_eq!(drawn(&image), [[100, 3, 0, 100]]);
}

#[test]
fn display_p3_red_clips_to_srgb_red_and_gray_stays_gray() {
    let image = picture(
        &[[255, 0, 0, 255], [128, 128, 128, 255], [0, 0, 0, 255], [255; 4]],
        Alpha::Straight,
    )
    .with_profile(display_p3());
    let pixels = drawn(&image);
    assert_eq!(pixels[0], [255, 0, 0, 255]);
    assert_eq!(pixels[2], [0, 0, 0, 255]);
    assert_eq!(pixels[3], [255; 4]);
    for channel in &pixels[1][..3] {
        assert!(channel.abs_diff(128) <= 1, "{pixels:?}");
    }
    assert!(matches!(image.profile_used(), Profile::Icc(_)));
}

#[test]
fn a_display_p3_color_is_more_saturated_in_srgb_numbers() {
    let image = picture(&[[153, 77, 77, 255]], Alpha::Straight).with_profile(display_p3());
    let [r, g, b, a] = drawn(&image)[0];
    assert!(r > 153 && g < 77 && b < 77 && a == 255, "{r} {g} {b}");
}

#[test]
fn the_conversion_matches_a_reference_within_the_dither_and_its_bytes_are_pinned() {
    let pixels: Vec<[u8; 4]> = (0..8u8).map(|i| [i * 36, 255 - i * 30, i * 9 + 40, 255]).collect();
    let image = picture(&pixels, Alpha::Straight).with_profile(display_p3());
    assert_eq!(
        drawn(&image),
        [
            [0, 255, 0, 255],
            [0, 229, 0, 255],
            [0, 198, 7, 255],
            [89, 167, 48, 255],
            [145, 134, 66, 255],
            [192, 100, 80, 255],
            [234, 59, 90, 255],
            [255, 0, 100, 255],
        ]
    );
}

#[test]
fn cicp_bt709_with_the_srgb_curve_is_the_identity() {
    let pixels = [[200, 100, 50, 128], [1, 2, 3, 255]];
    let plain = picture(&pixels, Alpha::Straight);
    let coded = picture(&pixels, Alpha::Straight).with_profile(Profile::Cicp {
        primaries: 1,
        transfer: 13,
        matrix: 0,
        full_range: true,
    });
    assert_eq!(drawn(&coded), drawn(&plain));
    assert!(matches!(coded.profile_used(), Profile::Cicp { primaries: 1, .. }));
}

#[test]
fn cicp_display_p3_converts_and_other_code_points_are_refused() {
    let cicp =
        |primaries, transfer| Profile::Cicp { primaries, transfer, matrix: 0, full_range: true };
    let plain = picture(&[[255, 0, 0, 255]], Alpha::Straight);
    let p3 = picture(&[[255, 0, 0, 255]], Alpha::Straight).with_profile(cicp(12, 13));
    assert_eq!(drawn(&p3), [[255, 0, 0, 255]]);
    let mild = picture(&[[153, 77, 77, 255]], Alpha::Straight).with_profile(cicp(12, 13));
    assert!(drawn(&mild)[0][0] > 153);
    // PQ is high dynamic range and primaries 200 is reserved.
    for refused in [cicp(12, 16), cicp(200, 13)] {
        let image = picture(&[[255, 0, 0, 255]], Alpha::Straight).with_profile(refused);
        assert_eq!(image.profile_used(), Profile::Srgb);
        assert_eq!(drawn(&image), drawn(&plain));
    }
}

#[test]
fn a_profile_that_cannot_be_read_leaves_the_picture_srgb() {
    let plain = picture(&[[10, 200, 30, 255]], Alpha::Straight);
    let garbage = Profile::Icc(Arc::from(&b"this is not an ICC profile at all"[..]));
    let mut cut = ColorProfile::new_display_p3().encode().unwrap();
    cut.truncate(60);
    for broken in [garbage, Profile::Icc(cut.into()), Profile::Icc(Arc::from(&[][..]))] {
        let image = picture(&[[10, 200, 30, 255]], Alpha::Straight).with_profile(broken);
        assert_eq!(image.profile_used(), Profile::Srgb);
        assert_eq!(drawn(&image), drawn(&plain));
    }
}

#[test]
fn the_converted_copy_is_made_once_and_shared_by_clones() {
    let image = picture(&[[1, 2, 3, 255]], Alpha::Straight).with_profile(display_p3());
    let first = image.pixmap();
    assert!(Arc::ptr_eq(&first, &image.pixmap()));
    assert!(Arc::ptr_eq(&first, &image.clone().pixmap()));
    let recoded = image.with_profile(Profile::Srgb);
    assert!(!Arc::ptr_eq(&first, &recoded.pixmap()));
}

#[test]
fn a_profile_with_any_byte_spoiled_converts_or_leaves_the_picture_srgb() {
    let bytes = ColorProfile::new_display_p3().encode().unwrap();
    for at in 0..bytes.len() {
        for spoiled in [0x00, 0x7f, 0xff] {
            let mut profile = bytes.clone();
            profile[at] = spoiled;
            let image = picture(&[[10, 120, 240, 200]], Alpha::Straight)
                .with_profile(Profile::Icc(profile.into()));
            let used = image.profile_used();
            assert!(matches!(used, Profile::Srgb | Profile::Icc(_)), "byte {at}");
            assert_eq!(drawn(&image).len(), 1);
        }
    }
}

#[test]
fn a_clone_is_the_same_picture_and_one_that_looks_alike_is_not() {
    let one = picture(&[[1, 2, 3, 255]], Alpha::Straight);
    let alike = picture(&[[1, 2, 3, 255]], Alpha::Straight);
    assert!(one.is_clone_of(&one.clone()));
    assert!(!one.is_clone_of(&alike));
    assert!(!one.is_clone_of(&one.clone().with_profile(display_p3())));
}

fn gradient(width: u16, height: u16) -> Image {
    let mut bytes = Vec::new();
    for y in 0..height {
        for x in 0..width {
            bytes.extend_from_slice(&[(x * 7) as u8, (y * 5) as u8, 90, 200 + (x % 50) as u8]);
        }
    }
    Image::new(width, height, bytes, Alpha::Straight).unwrap()
}

#[test]
fn pixels_make_a_picture_in_either_layout_and_wrong_lengths_are_refused() {
    let rgb = Image::from_pixels(2, 1, PixelFormat::Rgb8, Profile::Srgb, vec![1, 2, 3, 4, 5, 6]);
    assert_eq!(drawn(&rgb.unwrap()), [[1, 2, 3, 255], [4, 5, 6, 255]]);
    let rgba = Image::from_pixels(1, 1, PixelFormat::Rgba8, display_p3(), vec![9, 8, 7, 255]);
    assert_eq!(rgba.unwrap().width(), 1);
    assert_eq!(
        Image::from_pixels(2, 1, PixelFormat::Rgb8, Profile::Srgb, vec![0; 8]).unwrap_err(),
        ImageError::Length { expected: 6, actual: 8 }
    );
    assert_eq!(
        Image::from_pixels(0, 1, PixelFormat::Rgb8, Profile::Srgb, vec![]).unwrap_err(),
        ImageError::Empty
    );
}

#[test]
fn a_thumbnail_keeps_the_shape_within_the_largest_side_and_never_enlarges() {
    let image = gradient(200, 100);
    let small = image.thumbnail(50);
    assert_eq!((small.width(), small.height()), (50, 25));
    let tall = gradient(30, 90).thumbnail(45);
    assert_eq!((tall.width(), tall.height()), (15, 45));
    assert!(image.thumbnail(500).is_clone_of(&image));
    let thin = gradient(500, 3).thumbnail(10);
    assert_eq!((thin.width(), thin.height()), (10, 1));
}

#[test]
fn png_and_webp_files_decode_to_the_pixels_they_were_made_from() {
    let image = gradient(40, 30);
    for kind in [ImageKind::Png, ImageKind::WebP] {
        let bytes = image.encode(kind).unwrap();
        let back = Image::decode(&bytes).unwrap();
        assert_eq!((back.width(), back.height()), (40, 30), "{kind:?}");
        assert_eq!(drawn(&back), drawn(&image), "{kind:?}");
    }
}

#[test]
fn a_picture_keeps_its_icc_profile_when_it_is_written() {
    let image = gradient(8, 8).with_profile(display_p3());
    for kind in [ImageKind::Png, ImageKind::WebP] {
        let back = Image::decode(&image.encode(kind).unwrap()).unwrap();
        assert!(matches!(back.profile, Profile::Icc(_)), "{kind:?}");
        assert_eq!(drawn(&back), drawn(&image), "{kind:?}");
    }
}

#[test]
fn a_cicp_picture_is_written_as_the_srgb_it_is_drawn_in() {
    let cicp = Profile::Cicp { primaries: 12, transfer: 13, matrix: 0, full_range: true };
    let image = gradient(8, 8).with_profile(cicp);
    let back = Image::decode(&image.encode(ImageKind::Png).unwrap()).unwrap();
    assert_eq!(back.profile, Profile::Srgb);
    let (made, read) = (drawn(&image), drawn(&back));
    for (a, b) in made.iter().zip(&read) {
        for (x, y) in a.iter().zip(b) {
            assert!(x.abs_diff(*y) <= 2, "{a:?} {b:?}");
        }
    }
}

#[test]
fn a_premultiplied_picture_is_written_straight() {
    let image = picture(&[[100, 50, 25, 128]], Alpha::Premultiplied);
    let back = Image::decode(&image.encode(ImageKind::Png).unwrap()).unwrap();
    assert_eq!(drawn(&back), drawn(&image));
}
