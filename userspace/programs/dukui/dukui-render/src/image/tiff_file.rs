// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! TIFF files, by the `tiff` crate: the first page, in gray, a table of
//! colors, RGB or CMYK, with or without alpha, of up to 16 bits a sample,
//! or of 32-bit floating point numbers, which are scaled to the range they
//! have.
//!
//! The crate has no table of colors, so such a file is read as the gray one
//! it would be if its indices were shades, and the table is applied here.
//! JPEG inside TIFF is left out, as that reader would bring `unsafe` code.

use std::io::{self, Cursor, Read, Seek, SeekFrom};
use std::panic::{self, AssertUnwindSafe};

use ::tiff::decoder::{Decoder, DecodingResult, Limits as TiffLimits};
use ::tiff::tags::Tag;
use ::tiff::{ColorType, TiffError};

use super::decode::{self, Decoded};
use super::scale::{Orientation, Pixels};
use super::{Alpha, ImageError, Limits, Profile};

/// What `PhotometricInterpretation` says of black and of a table of colors.
const BLACK_IS_ZERO: u16 = 1;
const TABLE: u16 = 3;
const INTERPRETATION: u16 = 262;

/// Whether `bytes` begins as a TIFF or BigTIFF file does.
pub(super) fn is_one(bytes: &[u8]) -> bool {
    matches!(bytes.get(..4), Some(b"II*\0" | b"MM\0*" | b"II+\0" | b"MM\0+"))
}

/// The file, with two bytes read as others.
struct Patched<'a> {
    file: Cursor<&'a [u8]>,
    patch: Option<(u64, [u8; 2])>,
}

impl Read for Patched<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let from = self.file.position();
        let read = self.file.read(buffer)?;
        if let Some((at, value)) = self.patch {
            for (at, byte) in (at..).zip(value) {
                let place = at.checked_sub(from).and_then(|place| usize::try_from(place).ok());
                if let Some(place) = place.filter(|&place| place < read) {
                    buffer[place] = byte;
                }
            }
        }
        Ok(read)
    }
}

impl Seek for Patched<'_> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.file.seek(to)
    }
}

type Reader<'a> = Decoder<Patched<'a>>;

fn why(error: &TiffError) -> ImageError {
    match error {
        TiffError::LimitsExceeded => ImageError::TooLarge,
        TiffError::UnsupportedError(_) => ImageError::Unknown,
        _ => ImageError::Damaged,
    }
}

/// A reader of the first page of `bytes`, under limits from [`Limits`].
fn reader(bytes: &[u8], patch: Option<(u64, [u8; 2])>) -> Result<Reader<'_>, ImageError> {
    let mut limits = TiffLimits::default();
    limits.decoding_buffer_size = usize::try_from(Limits::PIXELS * 4).unwrap_or(usize::MAX);
    limits.intermediate_buffer_size = Limits::FILE_BYTES;
    // Room for where each of a large picture's strips is, too.
    limits.ifd_value_size = Limits::PROFILE_BYTES;
    let file = Patched { file: Cursor::new(bytes), patch };
    Ok(Decoder::new(file).map_err(|error| why(&error))?.with_limits(limits))
}

/// What `work` returns; a picture is damaged where the crate panics, as its
/// assertions may for a file of odd shapes.
fn unless_it_panics<T>(work: impl FnOnce() -> Result<T, ImageError>) -> Result<T, ImageError> {
    panic::catch_unwind(AssertUnwindSafe(work)).unwrap_or(Err(ImageError::Damaged))
}

/// The number that the page gives for `tag`, if it gives a sensible one.
fn number(reader: &mut Reader<'_>, tag: Tag) -> Option<u16> {
    reader.find_tag_unsigned(tag).ok().flatten()
}

/// The page's size and how it is turned.
fn page(reader: &mut Reader<'_>) -> Result<(u16, u16, Orientation), ImageError> {
    let (width, height) = reader.dimensions().map_err(|error| why(&error))?;
    let (width, height) = decode::checked(width, height, Limits::PIXELS)?;
    let orientation = number(reader, Tag::Orientation).and_then(Orientation::from_exif);
    Ok((width, height, orientation.unwrap_or(Orientation::Upright)))
}

/// The upright size of the picture of the TIFF file `bytes`.
pub(super) fn size(bytes: &[u8]) -> Result<(u16, u16), ImageError> {
    unless_it_panics(|| {
        let (width, height, orientation) = page(&mut reader(bytes, None)?)?;
        Ok(orientation.upright(width, height))
    })
}

/// The picture of the TIFF file `bytes`.
pub(super) fn decode(bytes: &[u8]) -> Result<Decoded, ImageError> {
    unless_it_panics(|| read(bytes))
}

/// The ICC profile of the page, if it is small enough.
fn profile(reader: &mut Reader<'_>) -> Profile {
    let mut read = || {
        let entry = reader.image_ifd().find_entry(Tag::IccProfile)?;
        let length = usize::try_from(entry.count()).ok()?;
        if length > Limits::PROFILE_BYTES {
            return None;
        }
        let mut bytes = vec![0; length];
        reader.image_ifd().find_tag_bytes(Tag::IccProfile, &mut bytes, 0).ok()??;
        Some(bytes)
    };
    decode::icc(read().as_deref())
}

/// Where the value of `PhotometricInterpretation` is in the first
/// directory of `bytes`, and the bytes that would say "black is zero".
fn shades_instead(bytes: &[u8]) -> Option<(u64, [u8; 2])> {
    let little = bytes.starts_with(b"II");
    let big = matches!(bytes.get(2..4), Some(b"+\0" | b"\0+"));
    let number = |at: usize, length: usize| -> Option<u64> {
        let part = bytes.get(at..at.checked_add(length)?)?;
        let push = |sum: u64, &byte: &u8| sum << 8 | u64::from(byte);
        Some(if little { part.iter().rev().fold(0, push) } else { part.iter().fold(0, push) })
    };
    let (first, count_length, entry, value) = if big { (8, 8, 20, 12) } else { (4, 4, 12, 8) };
    let directory = usize::try_from(number(first, count_length)?).ok()?;
    let count_length = if big { 8 } else { 2 };
    let count = usize::try_from(number(directory, count_length)?).ok()?;
    let start = directory.checked_add(count_length)?;
    // No more entries are looked at than the file has room for.
    let at = (0..count.min(bytes.len() / entry))
        .map_while(|index| start.checked_add(index * entry))
        .find(|&at| number(at, 2) == Some(INTERPRETATION.into()))?;
    let value = u64::try_from(at.checked_add(value)?).ok()?;
    let shades = if little { BLACK_IS_ZERO.to_le_bytes() } else { BLACK_IS_ZERO.to_be_bytes() };
    Some((value, shades))
}

/// How the samples of a pixel make its color.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Model {
    Gray,
    Table,
    Rgb,
    Cmyk,
}

/// The shape of the samples as they are decoded.
struct Shape {
    model: Model,
    /// How many bits each has.
    depth: u8,
    /// How many a pixel has, and whether the one after the color's is its
    /// alpha.
    samples: usize,
    alpha: Option<Alpha>,
}

/// The shape of the page's samples.
fn shape(reader: &mut Reader<'_>, has_table: bool) -> Result<Shape, ImageError> {
    let extra = reader.find_tag_unsigned_vec::<u16>(Tag::ExtraSamples).ok().flatten();
    // 1 is alpha that the colors are multiplied by, 2 alpha that they are not.
    let extra = match extra.as_deref().and_then(<[u16]>::first) {
        Some(1) => Some(Alpha::Premultiplied),
        Some(2) => Some(Alpha::Straight),
        _ => None,
    };
    let (model, depth, samples) = match reader.colortype().map_err(|error| why(&error))? {
        ColorType::Gray(depth) => (if has_table { Model::Table } else { Model::Gray }, depth, 1),
        ColorType::Multiband { bit_depth, num_samples } if !has_table => {
            (Model::Gray, bit_depth, usize::from(num_samples))
        }
        ColorType::GrayA(depth) => (Model::Gray, depth, 2),
        ColorType::RGB(depth) => (Model::Rgb, depth, 3),
        ColorType::RGBA(depth) => (Model::Rgb, depth, 4),
        ColorType::CMYK(depth) => (Model::Cmyk, depth, 4),
        ColorType::CMYKA(depth) => (Model::Cmyk, depth, 5),
        _ => return Err(ImageError::Unknown),
    };
    let colors = match model {
        Model::Gray | Model::Table => 1,
        Model::Rgb => 3,
        Model::Cmyk => 4,
    };
    // A fourth sample of RGB that is said to be nothing else is alpha.
    let alpha = extra.or((model == Model::Rgb && samples == 4).then_some(Alpha::Straight));
    let alpha = alpha.filter(|_| samples > colors);
    Ok(Shape { model, depth, samples, alpha })
}

fn read(bytes: &[u8]) -> Result<Decoded, ImageError> {
    let mut first = reader(bytes, None)?;
    let (width, height, orientation) = page(&mut first)?;
    let has_table = number(&mut first, Tag::PhotometricInterpretation) == Some(TABLE);
    let table = has_table.then(|| first.get_tag_u16_vec(Tag::ColorMap));
    let table = table.transpose().map_err(|error| why(&error))?.unwrap_or_default();
    let mut reader = if has_table { reader(bytes, shades_instead(bytes))? } else { first };
    // Each plane of its own would need the picture put together again.
    if number(&mut reader, Tag::PlanarConfiguration).is_some_and(|planar| planar != 1) {
        return Err(ImageError::Unknown);
    }
    let shape = shape(&mut reader, has_table)?;
    // A profile of ink says nothing of the colors that are made of it.
    let profile = match shape.model {
        Model::Cmyk | Model::Table => Profile::Srgb,
        Model::Gray | Model::Rgb => profile(&mut reader),
    };
    let samples = reader.read_image().map_err(|error| why(&error))?;
    let (width, height) = (usize::from(width), usize::from(height));
    let bytes = rgba(samples, &shape, &table, width, height)?;
    // The colors are straight from here on.
    let pixels = Pixels { width, height, bytes };
    Ok(Decoded { pixels, alpha: Alpha::Straight, orientation, profile })
}

/// The samples as RGBA of 8 bits with straight alpha.
fn rgba(
    samples: DecodingResult,
    shape: &Shape,
    table: &[u16],
    width: usize,
    height: usize,
) -> Result<Vec<u8>, ImageError> {
    let Shape { depth, samples: each, .. } = *shape;
    let count = width * height;
    // A row of packed samples begins at a whole byte.
    let row = width * each;
    match samples {
        DecodingResult::U8(bytes) if depth == 8 => {
            if bytes.len() < count * each {
                return Err(ImageError::Damaged);
            }
            Ok(colors(count, shape, table, |at| bytes[at]))
        }
        DecodingResult::U8(bytes) if matches!(depth, 1 | 2 | 4) => {
            let depth = usize::from(depth);
            let stride = (row * depth).div_ceil(8);
            if bytes.len() < stride * height {
                return Err(ImageError::Damaged);
            }
            let most = 0xff >> (8 - depth);
            // A table is asked by the index itself, a shade is scaled.
            let scale = if shape.model == Model::Table { 1 } else { 255 / most };
            Ok(colors(count, shape, table, |at| {
                let bit = (at % row) * depth;
                let byte = bytes[at / row * stride + bit / 8];
                ((byte >> (8 - depth - bit % 8)) & most) * scale
            }))
        }
        DecodingResult::U16(words) if depth == 16 && shape.model != Model::Table => {
            if words.len() < count * each {
                return Err(ImageError::Damaged);
            }
            Ok(colors(count, shape, table, |at| words[at].to_be_bytes()[0]))
        }
        DecodingResult::F32(numbers) if shape.model != Model::Table => {
            if numbers.len() < count * each {
                return Err(ImageError::Damaged);
            }
            let finite = numbers.iter().copied().filter(|number| number.is_finite());
            let (low, high) = finite.fold((f32::MAX, f32::MIN), |(low, high), number| {
                (low.min(number), high.max(number))
            });
            let span = if high > low { high - low } else { 1.0 };
            Ok(colors(count, shape, table, |at| {
                // Clamped to a byte's range, and what is no number is 0.
                #[expect(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "see above"
                )]
                let byte = ((numbers[at] - low) / span * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
                byte
            }))
        }
        _ => Err(ImageError::Unknown),
    }
}

/// `count` pixels of RGBA, whose samples `sample` gives by their place.
fn colors(count: usize, shape: &Shape, table: &[u16], sample: impl Fn(usize) -> u8) -> Vec<u8> {
    let mut out = Vec::with_capacity(count * 4);
    for at in (0..count).map(|pixel| pixel * shape.samples) {
        let (mut color, alpha_at) = match shape.model {
            Model::Gray => ([sample(at); 3], 1),
            Model::Rgb => ([sample(at), sample(at + 1), sample(at + 2)], 3),
            Model::Cmyk => {
                let black = u16::from(255 - sample(at + 3));
                let ink = |place| {
                    let light = u16::from(255 - sample(at + place)) * black / 255;
                    u8::try_from(light).unwrap_or(u8::MAX)
                };
                ([ink(0), ink(1), ink(2)], 4)
            }
            // The table has all reds, then all greens, then all blues.
            Model::Table => {
                let part = table.len() / 3;
                let index = usize::from(sample(at));
                let channel = |which: usize| {
                    let word = table.get(which * part + index).filter(|_| index < part);
                    word.map_or(0, |word| word.to_be_bytes()[0])
                };
                ([channel(0), channel(1), channel(2)], 1)
            }
        };
        let alpha = shape.alpha.map_or(255, |_| sample(at + alpha_at));
        if shape.alpha == Some(Alpha::Premultiplied) {
            color = super::straighten(color, alpha);
        }
        out.extend_from_slice(&[color[0], color[1], color[2], alpha]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::super::{Format, Image, ImageError, Profile, broken, probe};

    /// A TIFF file in the byte order of small numbers first: one page of one
    /// strip, with `entries` of a tag, a type and its values.
    fn file(entries: &[(u16, u16, Vec<u8>)], strip: &[u8]) -> Vec<u8> {
        let mut entries = entries.to_vec();
        // The strip follows the header.
        entries.push((273, 4, 8u32.to_le_bytes().to_vec()));
        entries.push((279, 4, u32::try_from(strip.len()).unwrap().to_le_bytes().to_vec()));
        entries.sort();
        let directory = (8 + strip.len()).next_multiple_of(2);
        let mut late_at = directory + 2 + entries.len() * 12 + 4;
        let mut out = b"II*\0".to_vec();
        out.extend(u32::try_from(directory).unwrap().to_le_bytes());
        out.extend(strip);
        out.resize(directory, 0);
        out.extend(u16::try_from(entries.len()).unwrap().to_le_bytes());
        let mut late = Vec::new();
        for (tag, kind, values) in entries {
            let size = match kind {
                3 => 2,
                4 => 4,
                _ => 1,
            };
            out.extend(tag.to_le_bytes());
            out.extend(kind.to_le_bytes());
            out.extend(u32::try_from(values.len() / size).unwrap().to_le_bytes());
            if values.len() <= 4 {
                out.extend(&values);
                out.extend(&[0; 4][values.len()..]);
            } else {
                out.extend(u32::try_from(late_at).unwrap().to_le_bytes());
                late_at += values.len();
                late.extend(values);
            }
        }
        out.extend([0; 4]);
        out.extend(late);
        out
    }

    fn shorts(numbers: &[u16]) -> Vec<u8> {
        numbers.iter().flat_map(|number| number.to_le_bytes()).collect()
    }

    /// A page of `width` by `height` pixels with `bits` of each sample, read
    /// as `interpretation` says, and what `more` entries add.
    fn page(
        (width, height): (u16, u16),
        bits: &[u16],
        interpretation: u16,
        more: &[(u16, u16, Vec<u8>)],
        strip: &[u8],
    ) -> Vec<u8> {
        let samples = u16::try_from(bits.len()).unwrap();
        let mut entries = vec![
            (256, 3, shorts(&[width])),
            (257, 3, shorts(&[height])),
            (258, 3, shorts(bits)),
            (262, 3, shorts(&[interpretation])),
            (277, 3, shorts(&[samples])),
            (278, 3, shorts(&[height])),
        ];
        entries.extend_from_slice(more);
        file(&entries, strip)
    }

    fn rgba(file: &[u8]) -> Vec<u8> {
        Image::decode(file).unwrap().pixels.to_vec()
    }

    #[test]
    fn gray_and_color_of_each_depth_are_read() {
        assert_eq!(rgba(&page((2, 1), &[8], 1, &[], &[0, 9])), [0, 0, 0, 255, 9, 9, 9, 255]);
        // White is zero.
        assert_eq!(rgba(&page((1, 1), &[8], 0, &[], &[9])), [246, 246, 246, 255]);
        assert_eq!(rgba(&page((2, 1), &[1], 1, &[], &[0x40])), [0, 0, 0, 255, 255, 255, 255, 255]);
        assert_eq!(
            rgba(&page((2, 1), &[4], 1, &[], &[0x1f])),
            [17, 17, 17, 255, 255, 255, 255, 255]
        );
        assert_eq!(rgba(&page((1, 1), &[8, 8, 8], 2, &[], &[1, 2, 3])), [1, 2, 3, 255]);
        let deep = shorts(&[0x1234, 0x5678, 0x9abc]);
        assert_eq!(rgba(&page((1, 1), &[16; 3], 2, &[], &deep)), [0x12, 0x56, 0x9a, 255]);
        let float = [(339, 3, shorts(&[3]))];
        let numbers = [-1.0f32, 3.0].map(f32::to_le_bytes).concat();
        assert_eq!(
            rgba(&page((2, 1), &[32], 1, &float, &numbers)),
            [0, 0, 0, 255, 255, 255, 255, 255]
        );
    }

    #[test]
    fn alpha_and_ink_are_read() {
        let straight = [(338, 3, shorts(&[2]))];
        assert_eq!(rgba(&page((1, 1), &[8, 8], 1, &straight, &[9, 7])), [9, 9, 9, 7]);
        let color = page((1, 1), &[8; 4], 2, &straight, &[1, 2, 3, 4]);
        assert_eq!(rgba(&color), [1, 2, 3, 4]);
        let multiplied = [(338, 3, shorts(&[1]))];
        let half = page((1, 1), &[8; 4], 2, &multiplied, &[64, 0, 0, 128]);
        assert_eq!(rgba(&half), [128, 0, 0, 128]);
        // No cyan, all magenta, no yellow, half black.
        assert_eq!(rgba(&page((1, 1), &[8; 4], 5, &[], &[0, 255, 0, 127])), [128, 0, 128, 255]);
    }

    fn table(bits: u16, strip: &[u8]) -> Vec<u8> {
        let count = 1 << bits;
        let mut map = vec![0; count * 3];
        // Color 1 is red, color 2 blue.
        map[1] = 0xffff;
        map[2 * count + 2] = 0xffff;
        page((2, 1), &[bits], 3, &[(320, 3, shorts(&map))], strip)
    }

    #[test]
    fn a_table_of_colors_is_applied() {
        let colors = [255, 0, 0, 255, 0, 0, 255, 255];
        assert_eq!(rgba(&table(8, &[1, 2])), colors);
        assert_eq!(rgba(&table(4, &[0x12])), colors);
    }

    #[test]
    fn a_page_stands_as_its_tag_says_and_keeps_its_profile() {
        let more = [(274, 3, shorts(&[6])), (34675, 7, b"a profile".to_vec())];
        let turned = page((2, 1), &[8, 8, 8], 2, &more, &[1, 1, 1, 2, 2, 2]);
        let header = probe(&turned).unwrap();
        assert_eq!((header.format(), header.width(), header.height()), (Format::Tiff, 1, 2));
        let image = Image::decode(&turned).unwrap();
        assert_eq!(*image.pixels, [1, 1, 1, 255, 2, 2, 2, 255]);
        assert_eq!(image.profile, Profile::Icc(b"a profile"[..].into()));
    }

    #[test]
    fn what_is_not_read_or_is_too_large_is_said_to_be_so() {
        let lab = page((1, 1), &[8, 8, 8], 8, &[], &[1, 2, 3]);
        assert_eq!(Image::decode(&lab).unwrap_err(), ImageError::Unknown);
        let planes = [(284, 3, shorts(&[2]))];
        let planar = page((1, 1), &[8], 1, &planes, &[1]);
        assert_eq!(Image::decode(&planar).unwrap_err(), ImageError::Unknown);
        assert_eq!(probe(&page((65_535, 65_535), &[8], 1, &[], &[0])), Err(ImageError::TooLarge));
        assert_eq!(probe(b"II*\0\xff\xff\xff\x7f"), Err(ImageError::Damaged));
    }

    #[test]
    fn a_broken_file_never_panics() {
        broken::every_way(&table(4, &[0x12]));
        let more = [(274, 3, shorts(&[6])), (34675, 7, b"a profile".to_vec())];
        broken::every_way(&page((2, 2), &[8, 8, 8], 2, &more, &[1; 12]));
    }
}
