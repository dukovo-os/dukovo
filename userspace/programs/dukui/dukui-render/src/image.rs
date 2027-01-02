// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Pictures with their color profiles (section 36.3 of the DukUI design).
//!
//! An [`Image`] holds decoded 8-bit pixels and the profile they are coded
//! in. The renderer draws sRGB only, so the first time a picture is drawn,
//! or when [`Image::prepare`] asks, its pixels are converted once to
//! premultiplied sRGB and kept.
//!
//! [`Image::decode`] reads PNG, JPEG, GIF, WebP, SVG, TIFF, BMP, ICO and QOI
//! files, and [`Frames`] the frames of the animated ones, each checked against [`Limits`] before any pixel is decoded. Pictures come
//! upright from their Exif orientation, and shrunk to the size they are
//! shown at where [`Image::decode_within`] says it.
//!
//! The conversion is in `convert`: it never takes a path that depends on
//! the processor, so a picture has the same bytes everywhere. A profile that
//! cannot be used makes the picture sRGB; [`Image::profile_used`] says so.

use std::error::Error;
use std::fmt;
use std::sync::{Arc, OnceLock};
use std::vec::Vec;

use vello_common::peniko::ImageAlphaType;
use vello_common::pixmap::{PixelMetadata, Pixmap};

use crate::effects;

mod bmp;
#[cfg(test)]
mod broken;
mod convert;
mod decode;
mod encode;
mod exif;
mod frames;
mod ico;
mod qoi;
mod scale;
mod tiff_file;

use convert::Route;
pub use decode::{Format, Header, Limits, probe, probe_tiff};
pub use encode::{ImageKind, PixelFormat};
pub use frames::{Frame, Frames, Plays};

/// Says how a picture's color channels relate to its alpha.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Alpha {
    /// Each color channel is the color's own, whatever the alpha.
    Straight,
    /// Each color channel is already multiplied by the alpha.
    Premultiplied,
}

/// Says how a picture's pixels encode color.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
#[non_exhaustive]
pub enum Profile {
    /// Standard sRGB, which a picture without a profile has too.
    #[default]
    Srgb,
    /// An ICC profile, as the bytes of the file's profile.
    Icc(Arc<[u8]>),
    /// Code points of ITU-T H.273. The pixels are RGB already, so the matrix
    /// and range of a video encoding do not change the conversion.
    Cicp {
        /// Color primaries, such as 1 for BT.709 and 12 for Display P3.
        primaries: u8,
        /// Transfer characteristics, such as 13 for sRGB.
        transfer: u8,
        /// Matrix coefficients.
        matrix: u8,
        /// Whether the signal spans the whole range of its bit depth.
        full_range: bool,
    },
}

/// Says why pixels do not make a picture.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum ImageError {
    /// The width or the height is 0.
    Empty,
    /// The pixels are not `width * height * 4` bytes.
    Length {
        /// The bytes a picture of that size takes.
        expected: usize,
        /// The bytes given.
        actual: usize,
    },
    /// The file is in no format DukUI reads.
    Unknown,
    /// The file is in a format that needs the extra codecs, such as AVIF,
    /// HEIC or JPEG XL.
    ExtraCodecs,
    /// The file is damaged or cut short.
    Damaged,
    /// The picture is past the [`Limits`].
    TooLarge,
}

impl fmt::Display for ImageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("a picture needs a width and a height of at least 1 pixel"),
            Self::Length { expected, actual } => {
                write!(f, "pixels are {actual} bytes, but the picture's size takes {expected}")
            }
            Self::Unknown => f.write_str("the file is not a picture in a format DukUI reads"),
            Self::ExtraCodecs => f.write_str("the picture's format needs the extra codecs"),
            Self::Damaged => f.write_str("the picture's file is damaged"),
            Self::TooLarge => f.write_str("the picture is larger than pictures may be"),
        }
    }
}

impl Error for ImageError {}

/// Holds a decoded picture. Cloning shares the pixels and the converted copy.
///
/// ```
/// use dukui_render::image::{Alpha, Image};
///
/// let pixels = vec![255, 0, 0, 255];
/// let image = Image::new(1, 1, pixels, Alpha::Straight).unwrap();
/// assert_eq!(image.width(), 1);
/// ```
#[derive(Clone, Debug)]
pub struct Image {
    width: u16,
    height: u16,
    pixels: Arc<[u8]>,
    alpha: Alpha,
    profile: Profile,
    converted: Arc<OnceLock<Converted>>,
}

/// A picture as the renderer draws it, and the profile that made it.
#[derive(Debug)]
struct Converted {
    pixmap: Arc<Pixmap>,
    used: Profile,
}

impl Image {
    /// A picture of `width` by `height` pixels from `pixels`, RGBA with 8 bits
    /// a channel, rows from the top, in sRGB.
    ///
    /// # Errors
    ///
    /// [`ImageError::Empty`] where a side is 0, and [`ImageError::Length`]
    /// where `pixels` is not 4 bytes a pixel.
    pub fn new(width: u16, height: u16, pixels: Vec<u8>, alpha: Alpha) -> Result<Self, ImageError> {
        if width == 0 || height == 0 {
            return Err(ImageError::Empty);
        }
        let expected = usize::from(width) * usize::from(height) * 4;
        if pixels.len() != expected {
            return Err(ImageError::Length { expected, actual: pixels.len() });
        }
        Ok(Self {
            width,
            height,
            pixels: pixels.into(),
            alpha,
            profile: Profile::Srgb,
            converted: Arc::default(),
        })
    }

    /// The same pixels read as coded in `profile`.
    #[must_use]
    pub fn with_profile(self, profile: Profile) -> Self {
        Self { profile, converted: Arc::default(), ..self }
    }

    /// The width in pixels.
    #[must_use]
    pub fn width(&self) -> u16 {
        self.width
    }

    /// The height in pixels.
    #[must_use]
    pub fn height(&self) -> u16 {
        self.height
    }

    /// Whether `other` is this picture or a clone of it: the same pixels
    /// in the same profile. Pictures that only look alike are not.
    #[must_use]
    pub fn is_clone_of(&self, other: &Image) -> bool {
        Arc::ptr_eq(&self.pixels, &other.pixels)
            && self.profile == other.profile
            && self.alpha == other.alpha
            && (self.width, self.height) == (other.width, other.height)
    }

    /// The profile the picture is drawn with: the one it was given, or sRGB
    /// where that profile is unreadable or cannot be converted.
    #[must_use]
    pub fn profile_used(&self) -> Profile {
        self.converted().used.clone()
    }

    /// Converts the pixels for drawing now, on the calling thread, so the
    /// first draw need not; a decoder's worker calls it before handing a
    /// picture over.
    pub fn prepare(&self) {
        self.converted();
    }

    /// The bytes the picture holds once drawn: its pixels and the copy the
    /// renderer draws.
    #[must_use]
    pub fn bytes(&self) -> usize {
        self.pixels.len() * 2
    }

    /// The pixels as the renderer draws them, RGBA with premultiplied
    /// alpha in sRGB, rows from the top, for a program that scales or
    /// composes them itself. They are converted on the first call and kept.
    #[must_use]
    pub fn drawn_pixels(&self) -> &[u8] {
        self.converted().pixmap.data_as_u8_slice()
    }

    /// The picture at the largest size within `width` by `height` that keeps
    /// its shape, for one that takes more memory than the place it shows in
    /// needs. One that fits is not made larger.
    #[must_use]
    pub fn shrunk_within(&self, width: u16, height: u16) -> Image {
        let straight = self.drawn_pixels().as_chunks::<4>().0.iter().flat_map(|&[r, g, b, a]| {
            let [r, g, b] = straighten([r, g, b], a);
            [r, g, b, a]
        });
        // The pixels are as many as the sides say.
        Image::from_rgba_within(self.width, self.height, straight.collect(), (width, height))
            .unwrap_or_else(|_| self.clone())
    }

    /// The pixels as the renderer draws them: premultiplied sRGB, converted
    /// on the first call and shared by every later one and every clone.
    pub(crate) fn pixmap(&self) -> Arc<Pixmap> {
        Arc::clone(&self.converted().pixmap)
    }

    fn converted(&self) -> &Converted {
        self.converted.get_or_init(|| {
            let route = match &self.profile {
                Profile::Srgb => Some(Route::Standard),
                Profile::Icc(bytes) => convert::from_icc(bytes),
                Profile::Cicp { primaries, transfer, .. } => {
                    convert::from_cicp(*primaries, *transfer)
                }
            };
            let (route, used) = match route {
                Some(route) => (route, self.profile.clone()),
                None => (Route::Standard, Profile::Srgb),
            };
            let pixmap = Pixmap::from_parts(
                self.premultiplied_srgb(&route),
                self.width,
                self.height,
                PixelMetadata::new(ImageAlphaType::AlphaPremultiplied, true),
            );
            Converted { pixmap: Arc::new(pixmap), used }
        })
    }

    /// The bytes of the pixels in premultiplied sRGB, where a pixel's
    /// channels never exceed its alpha.
    fn premultiplied_srgb(&self, route: &Route) -> Vec<u8> {
        let width = usize::from(self.width);
        let mut out = Vec::with_capacity(self.pixels.len());
        for (place, pixel) in self.pixels.as_chunks::<4>().0.iter().enumerate() {
            let [r, g, b, a] = *pixel;
            let color = match (route, self.alpha) {
                (Route::Standard, Alpha::Premultiplied) => [r.min(a), g.min(a), b.min(a)],
                (Route::Standard, Alpha::Straight) => premultiply([r, g, b], a),
                (Route::Convert(conversion), alpha) => {
                    let straight = match alpha {
                        Alpha::Straight => [r, g, b],
                        Alpha::Premultiplied => straighten([r, g, b], a),
                    };
                    let threshold = effects::threshold(place % width, place / width);
                    premultiply(conversion.apply(straight, threshold), a)
                }
            };
            out.extend_from_slice(&[color[0], color[1], color[2], a]);
        }
        out
    }
}

/// `color` multiplied by `alpha`, rounded to the nearest byte.
fn premultiply(color: [u8; 3], alpha: u8) -> [u8; 3] {
    color.map(|channel| {
        let product = u16::from(channel) * u16::from(alpha);
        // The quotient is at most 255, so the cast cannot truncate.
        #[expect(clippy::cast_possible_truncation, reason = "see above")]
        let byte = ((product + 127) / 255) as u8;
        byte
    })
}

/// `color` divided by `alpha`, rounded to the nearest byte; black where the
/// pixel is transparent.
fn straighten(color: [u8; 3], alpha: u8) -> [u8; 3] {
    if alpha == 0 {
        return [0; 3];
    }
    color.map(|channel| {
        let quotient = (u32::from(channel) * 255 + u32::from(alpha) / 2) / u32::from(alpha);
        u8::try_from(quotient).unwrap_or(u8::MAX)
    })
}

#[cfg(test)]
mod tests;
