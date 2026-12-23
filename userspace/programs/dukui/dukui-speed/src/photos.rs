// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The photos `speed-pictures` lists: files of a camera's size, made where
//! the rows run so that none is kept in the tree. PNG and lossless WebP are
//! written by DukUI's own encoders. It has none for JPEG, so `photos/jpeg.rs`
//! is a small one.

mod jpeg;

use std::fs;
use std::path::Path;

use dukui::image::{Image, ImageKind, PixelFormat, Profile};

/// A photo's size: 12 megapixels, as a phone's camera takes them.
pub const SIZE: (u16, u16) = (4000, 3000);

/// The photos that differ from one another. The rest of a list are other
/// names of these files, which an app reads and decodes apart all the same.
const DIFFERENT: usize = 6;

/// Which files the photos are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// JPEG, as a camera writes.
    Jpeg,
    /// PNG and lossless WebP, one after the other.
    PngAndWebp,
}

/// Makes `count` photos of `size` pixels in `folder`, which is made too,
/// named so that they sort in the order of their numbers.
///
/// # Errors
///
/// When a file cannot be written.
pub fn make(folder: &Path, format: Format, count: usize, size: (u16, u16)) -> Result<(), String> {
    let at = |path: &Path, why: std::io::Error| format!("{}: {why}", path.display());
    fs::create_dir_all(folder).map_err(|why| at(folder, why))?;
    let mut made = Vec::new();
    for number in 0..count {
        let variant = number % DIFFERENT;
        let extension = match format {
            Format::Jpeg => "jpg",
            Format::PngAndWebp if variant.is_multiple_of(2) => "png",
            Format::PngAndWebp => "webp",
        };
        let path = folder.join(format!("{number:03}.{extension}"));
        match made.get(variant) {
            // A filesystem without links gets a copy of its own.
            Some(first) => fs::hard_link(first, &path)
                .or_else(|_| fs::copy(first, &path).map(drop))
                .map_err(|why| at(&path, why))?,
            None => {
                fs::write(&path, file(extension, variant, size)?).map_err(|why| at(&path, why))?;
                made.push(path);
            }
        }
    }
    Ok(())
}

/// The bytes of the photo `variant` as a file of the kind `extension` names.
fn file(extension: &str, variant: usize, size: (u16, u16)) -> Result<Vec<u8>, String> {
    let (width, height) = size;
    let pixel = |x, y| pixel(variant, x, y);
    let kind = match extension {
        "jpg" => return Ok(jpeg::encode(width, height, pixel)),
        "png" => ImageKind::Png,
        _ => ImageKind::WebP,
    };
    let pixels = (0..height).flat_map(|y| (0..width).flat_map(move |x| pixel(x, y))).collect();
    let image = Image::from_pixels(width, height, PixelFormat::Rgb8, Profile::Srgb, pixels);
    image.and_then(|image| image.encode(kind)).map_err(|why| why.to_string())
}

/// One pixel: smooth light, a pattern with edges and a little grain, so that
/// a file is neither flat nor noise, as a photo is neither.
fn pixel(variant: usize, x: u16, y: u16) -> [u8; 3] {
    let (x, y) = (u32::from(x), u32::from(y));
    let shift = u32::try_from(variant).unwrap_or_default() * 43;
    let tile = u32::from((x / 200 + y / 200).is_multiple_of(2)) * 40;
    let grain = (x.wrapping_mul(7919) ^ y.wrapping_mul(104_729)).wrapping_mul(2_654_435_761) >> 28;
    let channel = |value: u32| u8::try_from((value % 200) + tile + grain).unwrap_or(u8::MAX);
    [channel(x / 24 + shift), channel(y / 18 + shift * 2), channel((x + y) / 40 + shift * 3)]
}

#[cfg(test)]
mod tests {
    use dukui::image::Image;

    use super::*;

    #[test]
    fn each_file_is_a_picture_of_the_size_asked_for_under_its_own_name() {
        for (format, extensions) in
            [(Format::Jpeg, ["jpg", "jpg"]), (Format::PngAndWebp, ["png", "webp"])]
        {
            let folder = std::env::temp_dir()
                .join(format!("speed-photos-{}-{format:?}", std::process::id()));
            make(&folder, format, 8, (70, 50)).unwrap();
            for number in 0..8 {
                let path = folder.join(format!("{number:03}.{}", extensions[number % 2]));
                let image = Image::decode_within(&fs::read(&path).unwrap(), 70, 50).unwrap();
                assert_eq!((image.width(), image.height()), (70, 50), "{path:?}");
            }
            fs::remove_dir_all(&folder).unwrap();
        }
    }
}
