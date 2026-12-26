// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The pixels of a picture, by a thumbnail written to a file.

use dukui::image::{Alpha, Image, ImageError, ImageKind, PixelFormat, Profile};

#[test]
fn a_picture_is_written_as_a_file() -> Result<(), ImageError> {
    let pixels = vec![128; 64 * 64 * 3];
    // ANCHOR: image-Image
    // ANCHOR: PixelFormat
    // ANCHOR: Profile
    let photo = Image::from_pixels(64, 64, PixelFormat::Rgb8, Profile::Srgb, pixels)?;
    // ANCHOR_END: Profile
    // ANCHOR_END: PixelFormat
    // ANCHOR: ImageKind
    let file: Vec<u8> = photo.thumbnail(32).encode(ImageKind::Png)?;
    // ANCHOR_END: ImageKind
    // ANCHOR_END: image-Image
    assert!(file.starts_with(b"\x89PNG"));
    Ok(())
}

#[test]
fn pixels_that_do_not_fill_the_picture_are_refused() {
    // ANCHOR: ImageError
    // ANCHOR: Alpha
    let refused = Image::new(2, 2, vec![255; 4], Alpha::Premultiplied);
    // ANCHOR_END: Alpha
    assert!(matches!(refused, Err(ImageError::Length { expected: 16, actual: 4 })));
    // ANCHOR_END: ImageError
}
