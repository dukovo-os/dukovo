// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Making a picture from pixels, a smaller copy of it, and writing it as a
//! file (section 22.5): PNG and lossless WebP, each with the picture's
//! profile.
//!
//! JPEG and lossy WebP wait for safe encoders in the tree
//! (docs/deferred.md). A profile given as CICP code points is written as
//! the picture drawn in sRGB, since `png` has no cICP chunk to write; an
//! ICC profile is kept as it is. `from_pixels` checks the length of its
//! pixels against the size it is given before it makes a buffer, so an
//! encoder only ever reads a picture whose bytes match its size.

use std::vec::Vec;

use super::scale::Pixels;
use super::{Alpha, Image, ImageError, Profile, straighten};

/// Says how the bytes of the pixels given to [`Image::from_pixels`] are laid
/// out.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum PixelFormat {
    /// Red, green, blue and alpha, 8 bits each, alpha not multiplied in.
    Rgba8,
    /// Red, green and blue, 8 bits each, opaque.
    Rgb8,
}

/// Names a file format that [`Image::encode`] writes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum ImageKind {
    /// PNG.
    Png,
    /// WebP, lossless.
    WebP,
}

impl Image {
    /// A picture of `width` by `height` pixels from `pixels` laid out as
    /// `format` says, in `profile`.
    ///
    /// # Errors
    ///
    /// [`ImageError::Empty`] where a side is 0, and [`ImageError::Length`]
    /// where `pixels` is not the size the format takes.
    pub fn from_pixels(
        width: u16,
        height: u16,
        format: PixelFormat,
        profile: Profile,
        pixels: Vec<u8>,
    ) -> Result<Image, ImageError> {
        let image = match format {
            PixelFormat::Rgba8 => Image::new(width, height, pixels, Alpha::Straight)?,
            PixelFormat::Rgb8 => {
                let expected = usize::from(width) * usize::from(height) * 3;
                if width == 0 || height == 0 {
                    return Err(ImageError::Empty);
                }
                if pixels.len() != expected {
                    return Err(ImageError::Length { expected, actual: pixels.len() });
                }
                let rgba = pixels
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .flat_map(|&[r, g, b]| [r, g, b, 255])
                    .collect();
                Image::new(width, height, rgba, Alpha::Straight)?
            }
        };
        Ok(image.with_profile(profile))
    }

    /// A copy no larger than `max` on either side, in the shape of this
    /// picture; this picture itself where it is that small already.
    #[must_use]
    pub fn thumbnail(&self, max: u16) -> Image {
        let max = usize::from(max.max(1));
        let (width, height) = (usize::from(self.width), usize::from(self.height));
        if width <= max && height <= max {
            return self.clone();
        }
        let (new_width, new_height) = if width >= height {
            (max, (height * max).div_ceil(width).max(1))
        } else {
            ((width * max).div_ceil(height).max(1), max)
        };
        let shrunk =
            Pixels { width, height, bytes: self.straight_bytes() }.shrunk(new_width, new_height);
        // The sides are at most `max`, which is a `u16`.
        let side = |length: usize| u16::try_from(length).unwrap_or(u16::MAX);
        Image::new(side(shrunk.width), side(shrunk.height), shrunk.bytes, Alpha::Straight)
            .map_or_else(|_| self.clone(), |image| image.with_profile(self.profile.clone()))
    }

    /// The picture as a file of `kind`, with its profile.
    ///
    /// # Errors
    ///
    /// [`ImageError::Damaged`] where the encoder fails, which it does not
    /// for pictures within the limits.
    pub fn encode(&self, kind: ImageKind) -> Result<Vec<u8>, ImageError> {
        // CICP code points have no place in either file.
        let (bytes, icc) = match &self.profile {
            Profile::Srgb => (self.straight_bytes(), None),
            Profile::Icc(icc) if self.profile_used() == self.profile => {
                (self.straight_bytes(), Some(icc.to_vec()))
            }
            Profile::Icc(_) | Profile::Cicp { .. } => (self.srgb_straight_bytes(), None),
        };
        let (width, height) = (u32::from(self.width), u32::from(self.height));
        let mut out = Vec::new();
        match kind {
            ImageKind::Png => {
                let mut info = png::Info::with_size(width, height);
                info.color_type = png::ColorType::Rgba;
                info.bit_depth = png::BitDepth::Eight;
                info.icc_profile = icc.map(Into::into);
                let mut encoder =
                    png::Encoder::with_info(&mut out, info).map_err(|_| ImageError::Damaged)?;
                encoder.set_compression(png::Compression::Balanced);
                encoder
                    .write_header()
                    .and_then(|mut writer| writer.write_image_data(&bytes))
                    .map_err(|_| ImageError::Damaged)?;
            }
            ImageKind::WebP => {
                let mut encoder = image_webp::WebPEncoder::new(&mut out);
                if let Some(icc) = icc {
                    encoder.set_icc_profile(icc);
                }
                encoder
                    .encode(&bytes, width, height, image_webp::ColorType::Rgba8)
                    .map_err(|_| ImageError::Damaged)?;
            }
        }
        Ok(out)
    }

    /// The pixels with straight alpha, in the profile they are coded in.
    fn straight_bytes(&self) -> Vec<u8> {
        match self.alpha {
            Alpha::Straight => self.pixels.to_vec(),
            Alpha::Premultiplied => self
                .pixels
                .as_chunks::<4>()
                .0
                .iter()
                .flat_map(|&[r, g, b, a]| {
                    let [r, g, b] = straighten([r, g, b], a);
                    [r, g, b, a]
                })
                .collect(),
        }
    }

    /// The pixels as the renderer draws them, with straight alpha: sRGB.
    fn srgb_straight_bytes(&self) -> Vec<u8> {
        self.pixmap()
            .data_as_u8_slice()
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|&[r, g, b, a]| {
                let [r, g, b] = straighten([r, g, b], a);
                [r, g, b, a]
            })
            .collect()
    }
}
