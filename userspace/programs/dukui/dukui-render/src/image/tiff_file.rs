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

//! TIFF files, by the `tiff` crate: the first page, in gray, a table of
//! colors, RGB or CMYK, with or without alpha, of up to 16 bits a sample,
//! or of 32-bit floating point numbers, which are scaled to the range they
//! have.
//!
//! A page is read a strip or a tile at a time, from the file itself where
//! the caller gives one ([`Image::decode_tiff_within`]), and each is made
//! RGBA at once, so no more than the RGBA and one strip or tile are held. A
//! page that is one strip is decoded into the place of its pixels, where its
//! samples take no more than their 4 bytes.
//!
//! The crate has no table of colors, so such a file is read as the gray one
//! it would be if its indices were shades, and the table is applied here.
//! JPEG (compression 7, [`jpeg`]) and CCITT group 3 ([`fax`]) are read here,
//! as the crate's JPEG reader would bring `unsafe` code and it has no group
//! 3. The old JPEG (compression 6) is not read.
//!
//! [`Image::decode_tiff_within`]: super::Image::decode_tiff_within

use std::io::{self, Read, Seek, SeekFrom};
use std::panic::{self, AssertUnwindSafe};

use ::tiff::decoder::{ChunkType, Decoder, Limits as TiffLimits};
use ::tiff::tags::Tag;
use ::tiff::{ColorType, TiffError};

use super::decode::{self, Decoded};
use super::scale::{Orientation, Pixels};
use super::{Alpha, ImageError, Limits, Profile};

mod fax;
mod jpeg;

/// What `PhotometricInterpretation` says of white, of black, of RGB, of a
/// table of colors, of ink and of YCbCr.
const WHITE_IS_ZERO: u16 = 0;
const BLACK_IS_ZERO: u16 = 1;
const RGB: u16 = 2;
const TABLE: u16 = 3;
const INK: u16 = 5;
const YCBCR: u16 = 6;
const INTERPRETATION: u16 = 262;

/// What `Compression` says of CCITT group 3 and of JPEG.
const GROUP_3: u16 = 3;
const JPEG: u16 = 7;

/// The room to decode a file in that is held in memory: for each of
/// [`Limits::PIXELS`] the 6 bytes of 16-bit RGB in one strip, or its RGBA
/// beside a strip or tile of 128 MiB. The limit on the pixels alone does not
/// hold here, as a page may say that each has 65,535 samples.
pub(super) const ROOM: usize = 384 << 20;

/// Whether `bytes` begins as a TIFF or BigTIFF file does.
pub(super) fn is_one(bytes: &[u8]) -> bool {
    matches!(bytes.get(..4), Some(b"II*\0" | b"MM\0*" | b"II+\0" | b"MM\0+"))
}

/// The file, with two bytes read as others.
struct Patched<R> {
    file: R,
    at: u64,
    patch: Option<(u64, [u8; 2])>,
}

impl<R: Read> Read for Patched<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let from = self.at;
        let read = self.file.read(buffer)?;
        self.at = from.saturating_add(read as u64);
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

impl<R: Seek> Seek for Patched<R> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.at = self.file.seek(to)?;
        Ok(self.at)
    }
}

type Reader<R> = Decoder<Patched<R>>;

fn why(error: &TiffError) -> ImageError {
    match error {
        TiffError::LimitsExceeded => ImageError::TooLarge,
        TiffError::UnsupportedError(_) => ImageError::Unknown,
        _ => ImageError::Damaged,
    }
}

/// A reader of the first page of `file`, under limits from [`Limits`].
fn reader<R: Read + Seek>(
    mut file: R,
    patch: Option<(u64, [u8; 2])>,
) -> Result<Reader<R>, ImageError> {
    let mut limits = TiffLimits::default();
    limits.intermediate_buffer_size = Limits::FILE_BYTES;
    // Room for where each of a large picture's strips is, too.
    limits.ifd_value_size = Limits::PROFILE_BYTES;
    file.rewind().map_err(|_| ImageError::Damaged)?;
    let file = Patched { file, at: 0, patch };
    Ok(Decoder::new(file).map_err(|error| why(&error))?.with_limits(limits))
}

/// What `work` returns; a picture is damaged where the crate panics, as its
/// assertions may for a file of odd shapes.
fn unless_it_panics<T>(work: impl FnOnce() -> Result<T, ImageError>) -> Result<T, ImageError> {
    panic::catch_unwind(AssertUnwindSafe(work)).unwrap_or(Err(ImageError::Damaged))
}

/// The number that the page gives for `tag`, if it gives a sensible one.
fn number<R: Read + Seek>(reader: &mut Reader<R>, tag: Tag) -> Option<u16> {
    reader.find_tag_unsigned(tag).ok().flatten()
}

/// The first of the numbers that the page gives for `tag`, as for one that
/// says something of each sample.
fn first<R: Read + Seek>(reader: &mut Reader<R>, tag: Tag) -> Option<u16> {
    reader.find_tag_unsigned_vec(tag).ok().flatten()?.first().copied()
}

/// The page's size and how it is turned.
fn page<R: Read + Seek>(reader: &mut Reader<R>) -> Result<(u16, u16, Orientation), ImageError> {
    let (width, height) = reader.dimensions().map_err(|error| why(&error))?;
    let (width, height) = decode::checked(width, height, Limits::PIXELS)?;
    let orientation = number(reader, Tag::Orientation).and_then(Orientation::from_exif);
    Ok((width, height, orientation.unwrap_or(Orientation::Upright)))
}

/// The upright size of the picture of the TIFF file `file`.
pub(super) fn size(file: impl Read + Seek) -> Result<(u16, u16), ImageError> {
    unless_it_panics(|| {
        let (width, height, orientation) = page(&mut reader(file, None)?)?;
        Ok(orientation.upright(width, height))
    })
}

/// The picture of the TIFF file `file`, taking no more than `room` bytes
/// for its pixels and for the strip or tile that is being read.
pub(super) fn decode(file: impl Read + Seek, room: usize) -> Result<Decoded, ImageError> {
    unless_it_panics(|| read(file, room))
}

/// The ICC profile of the page, if it is small enough.
fn profile<R: Read + Seek>(reader: &mut Reader<R>) -> Profile {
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

/// The number of `length` bytes at `at`, in the file's byte order.
fn at_place(file: &mut (impl Read + Seek), little: bool, at: u64, length: usize) -> Option<u64> {
    let mut bytes = [0; 8];
    file.seek(SeekFrom::Start(at)).ok()?;
    file.read_exact(bytes.get_mut(..length)?).ok()?;
    let push = |sum: u64, &byte: &u8| sum << 8 | u64::from(byte);
    let part = &bytes[..length];
    Some(if little { part.iter().rev().fold(0, push) } else { part.iter().fold(0, push) })
}

/// Where the value of `PhotometricInterpretation` is in the first
/// directory of `file`, and the bytes that would say "black is zero".
fn shades_instead(file: &mut (impl Read + Seek)) -> Option<(u64, [u8; 2])> {
    let length = file.seek(SeekFrom::End(0)).ok()?;
    let mut start = [0; 4];
    file.rewind().ok()?;
    file.read_exact(&mut start).ok()?;
    let little = start.starts_with(b"II");
    let big = matches!(start.get(2..4), Some(b"+\0" | b"\0+"));
    let (first, count_length, entry, value) = if big { (8, 8, 20, 12) } else { (4, 4, 12, 8) };
    let directory = at_place(file, little, first, count_length)?;
    let count_length = if big { 8 } else { 2 };
    let count = at_place(file, little, directory, count_length)?;
    let entries = directory.checked_add(count_length as u64)?;
    // No more entries are looked at than the file has room for.
    let at = (0..count.min(length / entry))
        .map_while(|index| entries.checked_add(index * entry))
        .find(|&at| at_place(file, little, at, 2) == Some(INTERPRETATION.into()))?;
    let shades = if little { BLACK_IS_ZERO.to_le_bytes() } else { BLACK_IS_ZERO.to_be_bytes() };
    Some((at.checked_add(value)?, shades))
}

/// How the samples of a pixel make its color.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Model {
    Gray,
    Table,
    Rgb,
    Cmyk,
}

impl Model {
    fn colors(self) -> usize {
        match self {
            Model::Gray | Model::Table => 1,
            Model::Rgb => 3,
            Model::Cmyk => 4,
        }
    }
}

/// The shape of the samples as they are decoded.
#[derive(Clone, Copy)]
struct Shape {
    model: Model,
    /// How many bits each has: 1, 2, 4, 8, 16, or 32 for floating point.
    depth: u8,
    /// How many a pixel has, and whether the one after the color's is its
    /// alpha.
    samples: usize,
    alpha: Option<Alpha>,
}

/// What the page says of its samples beside their shape.
struct Coding {
    photometric: u16,
    compression: u16,
    /// Whether each sample has strips of its own.
    is_planar: bool,
}

/// The alpha that the page's first extra sample is.
fn extra_alpha<R: Read + Seek>(reader: &mut Reader<R>) -> Option<Alpha> {
    // 1 is alpha that the colors are multiplied by, 2 alpha that they are not.
    match first(reader, Tag::ExtraSamples) {
        Some(1) => Some(Alpha::Premultiplied),
        Some(2) => Some(Alpha::Straight),
        _ => None,
    }
}

/// The model, depth and samples of a page that the crate decodes.
fn layout<R: Read + Seek>(
    reader: &mut Reader<R>,
    has_table: bool,
) -> Result<(Model, u8, usize), ImageError> {
    Ok(match reader.colortype().map_err(|error| why(&error))? {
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
    })
}

/// The shape of the page's samples.
fn shape<R: Read + Seek>(reader: &mut Reader<R>, coding: &Coding) -> Result<Shape, ImageError> {
    let extra = extra_alpha(reader);
    let (model, depth, samples) = if coding.compression == JPEG {
        jpeg::layout(reader, coding.photometric)?
    } else {
        layout(reader, coding.photometric == TABLE)?
    };
    // A fourth sample of RGB that is said to be nothing else is alpha.
    let alpha = extra.or((model == Model::Rgb && samples == 4).then_some(Alpha::Straight));
    let alpha = alpha.filter(|_| samples > model.colors());
    let format = first(reader, Tag::SampleFormat).unwrap_or(1);
    let is_read = match depth {
        1 | 2 | 4 | 8 => format == 1,
        16 => format == 1 && model != Model::Table,
        32 => format == 3 && model != Model::Table,
        _ => false,
    };
    let is_packed_planar = coding.is_planar && !matches!(depth, 8 | 16);
    if !is_read || is_packed_planar || (coding.is_planar && coding.compression == JPEG) {
        return Err(ImageError::Unknown);
    }
    Ok(Shape { model, depth, samples, alpha })
}

/// How the page is cut into strips or tiles.
#[derive(Clone, Copy)]
struct Cut {
    /// The page's sides.
    width: usize,
    height: usize,
    /// The sides of a strip or a tile, the last ones clipped by the page.
    piece: (usize, usize),
}

impl Cut {
    fn across(&self) -> usize {
        self.width.div_ceil(self.piece.0)
    }

    fn count(&self) -> usize {
        self.across() * self.height.div_ceil(self.piece.1)
    }

    /// Where the piece `index` is, and how much of the page it has.
    fn place(&self, index: usize) -> ((usize, usize), (usize, usize)) {
        let across = self.across();
        let (x, y) = (index % across * self.piece.0, index / across * self.piece.1);
        ((x, y), (self.piece.0.min(self.width - x), self.piece.1.min(self.height - y)))
    }
}

/// The page's strips or tiles.
fn cut<R: Read + Seek>(reader: &Reader<R>, width: u16, height: u16) -> Result<Cut, ImageError> {
    let (across, along) = reader.chunk_dimensions();
    let (width, height) = (usize::from(width), usize::from(height));
    let side = |length: u32| usize::try_from(length).unwrap_or(usize::MAX);
    // A strip is as wide as the page and may say more rows than there are.
    let across = if reader.get_chunk_type() == ChunkType::Strip { width } else { side(across) };
    let piece = (across, side(along).min(height));
    if piece.0 == 0 || piece.1 == 0 || piece.0 > usize::from(u16::MAX) {
        return Err(ImageError::Damaged);
    }
    Ok(Cut { width, height, piece })
}

/// Where the decoded samples of the pieces come from.
enum Source {
    /// The crate, which gives them as if nothing had packed them.
    Crate,
    Fax(fax::Fax),
    Jpeg(jpeg::Jpeg),
}

/// The page's samples, piece by piece.
struct Pieces<R: Read + Seek> {
    reader: Reader<R>,
    source: Source,
    shape: Shape,
    cut: Cut,
    /// How many planes there are: the samples of a planar page, else 1.
    planes: usize,
}

impl<R: Read + Seek> Pieces<R> {
    /// How many bytes a row of `width` pixels of one plane has.
    fn stride(&self, width: usize) -> usize {
        let samples = if self.planes == 1 { self.shape.samples } else { 1 };
        (width * samples * usize::from(self.shape.depth)).div_ceil(8)
    }

    /// How many bytes all planes of a piece of `size` have.
    fn length(&self, size: (usize, usize)) -> Option<usize> {
        self.stride(size.0).checked_mul(size.1)?.checked_mul(self.planes)
    }

    /// Puts the samples of the piece `index` into `out`, which has
    /// [`Pieces::length`] bytes: one plane after the other, each row from a
    /// whole byte.
    fn read(&mut self, index: usize, out: &mut [u8]) -> Result<(), ImageError> {
        let (_, size) = self.cut.place(index);
        match &mut self.source {
            Source::Crate => {
                let each = out.len() / self.planes;
                for (plane, part) in out.chunks_exact_mut(each).enumerate() {
                    let chunk = u32::try_from(plane * self.cut.count() + index)
                        .map_err(|_| ImageError::Damaged)?;
                    self.reader.read_chunk_bytes(chunk, part).map_err(|error| why(&error))?;
                }
                Ok(())
            }
            Source::Fax(fax) => fax.read(&mut self.reader, index, size, out),
            Source::Jpeg(jpeg) => jpeg.read(&mut self.reader, index, size, out),
        }
    }

    /// The most bytes that reading a piece takes beside its samples.
    fn beside(&self) -> usize {
        match &self.source {
            Source::Crate => 0,
            Source::Fax(fax) => fax.beside(),
            Source::Jpeg(jpeg) => jpeg.beside(),
        }
    }
}

/// Room for `length` bytes, all zero.
fn zeros(length: usize) -> Result<Vec<u8>, ImageError> {
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(length).map_err(|_| ImageError::TooLarge)?;
    bytes.resize(length, 0);
    Ok(bytes)
}

/// The page's pieces, ready to be read.
fn pieces<R: Read + Seek>(mut file: R) -> Result<(Pieces<R>, Vec<u16>), ImageError> {
    let mut first = reader(&mut file, None)?;
    let photometric = number(&mut first, Tag::PhotometricInterpretation);
    let has_table = photometric == Some(TABLE);
    let table = has_table.then(|| first.get_tag_u16_vec(Tag::ColorMap));
    let table = table.transpose().map_err(|error| why(&error))?.unwrap_or_default();
    drop(first);
    let patch = if has_table { shades_instead(&mut file) } else { None };
    let mut reader = reader(file, patch)?;
    let (width, height, _) = page(&mut reader)?;
    let coding = Coding {
        photometric: photometric.ok_or(ImageError::Damaged)?,
        compression: number(&mut reader, Tag::Compression).unwrap_or(1),
        is_planar: number(&mut reader, Tag::PlanarConfiguration).is_some_and(|planar| planar == 2),
    };
    let shape = shape(&mut reader, &coding)?;
    let cut = cut(&reader, width, height)?;
    let source = match coding.compression {
        GROUP_3 => Source::Fax(fax::Fax::new(&mut reader, &coding, &shape)?),
        JPEG => Source::Jpeg(jpeg::Jpeg::new(&mut reader, &coding, &shape, cut.piece)?),
        _ => Source::Crate,
    };
    let planes = if coding.is_planar { shape.samples } else { 1 };
    Ok((Pieces { reader, source, shape, cut, planes }, table))
}

fn read(file: impl Read + Seek, room: usize) -> Result<Decoded, ImageError> {
    let (mut pieces, table) = pieces(file)?;
    let (width, height, orientation) = page(&mut pieces.reader)?;
    // A profile of ink says nothing of the colors that are made of it.
    let profile = match pieces.shape.model {
        Model::Cmyk | Model::Table => Profile::Srgb,
        Model::Gray | Model::Rgb => profile(&mut pieces.reader),
    };
    let bytes = if pieces.cut.count() == 1 {
        of_one_piece(&mut pieces, &table, room)?
    } else {
        of_pieces(&mut pieces, &table, room)?
    };
    let (width, height) = (usize::from(width), usize::from(height));
    // The colors are straight from here on.
    let pixels = Pixels { width, height, bytes };
    Ok(Decoded { pixels, alpha: Alpha::Straight, orientation, profile })
}

/// The RGBA of a page that is one strip or tile: its samples are decoded
/// into the end of the pixels' place where each pixel's are no more than its
/// 4 bytes, and are made pixels from the front.
fn of_one_piece<R: Read + Seek>(
    pieces: &mut Pieces<R>,
    table: &[u16],
    room: usize,
) -> Result<Vec<u8>, ImageError> {
    let cut = pieces.cut;
    let size = (cut.width, cut.height);
    let length = pieces.length(size).ok_or(ImageError::TooLarge)?;
    let pixels = cut.width * cut.height * 4;
    let is_small = pieces.planes == 1
        && pieces.shape.samples * usize::from(pieces.shape.depth) <= 32
        && length <= pixels;
    // Planes are apart, so none of them may be written over.
    let (whole, from) = if is_small {
        (pixels, pixels - length)
    } else if pieces.planes == 1 {
        (length.max(pixels), 0)
    } else {
        (length.saturating_add(pixels), pixels)
    };
    if whole.saturating_add(pieces.beside()) > room {
        return Err(ImageError::TooLarge);
    }
    let mut bytes = zeros(whole)?;
    pieces.read(0, &mut bytes[from..from + length])?;
    let shape = pieces.shape;
    let mut range = Range::default();
    let samples = Samples::new(pieces, size, from);
    if shape.depth == 32 {
        range.widen(&bytes[from..from + length]);
    }
    for y in 0..cut.height {
        for x in 0..cut.width {
            let pixel = samples.pixel(&bytes, (x, y), &shape, table, range);
            let at = (y * cut.width + x) * 4;
            bytes[at..at + 4].copy_from_slice(&pixel);
        }
    }
    bytes.truncate(pixels);
    Ok(bytes)
}

/// The RGBA of a page of several strips or tiles, one of which is held at a
/// time.
fn of_pieces<R: Read + Seek>(
    pieces: &mut Pieces<R>,
    table: &[u16],
    room: usize,
) -> Result<Vec<u8>, ImageError> {
    let cut = pieces.cut;
    // The first piece is as large as any.
    let (_, size) = cut.place(0);
    let largest = pieces.length(size).ok_or(ImageError::TooLarge)?;
    let pixels = cut.width * cut.height * 4;
    if pixels.saturating_add(largest).saturating_add(pieces.beside()) > room {
        return Err(ImageError::TooLarge);
    }
    let mut piece = zeros(largest)?;
    let shape = pieces.shape;
    // Floating point numbers are scaled to the range that all of them have.
    let mut range = Range::default();
    if shape.depth == 32 {
        for index in 0..cut.count() {
            let length = pieces.length(cut.place(index).1).ok_or(ImageError::TooLarge)?;
            pieces.read(index, &mut piece[..length])?;
            range.widen(&piece[..length]);
        }
    }
    let mut bytes = zeros(pixels)?;
    for index in 0..cut.count() {
        let ((left, top), size) = cut.place(index);
        let length = pieces.length(size).ok_or(ImageError::TooLarge)?;
        pieces.read(index, &mut piece[..length])?;
        let samples = Samples::new(pieces, size, 0);
        for y in 0..size.1 {
            for x in 0..size.0 {
                let pixel = samples.pixel(&piece, (x, y), &shape, table, range);
                let at = ((top + y) * cut.width + left + x) * 4;
                bytes[at..at + 4].copy_from_slice(&pixel);
            }
        }
    }
    Ok(bytes)
}

/// The lowest and highest of the floating point numbers of a page.
#[derive(Clone, Copy)]
struct Range {
    low: f32,
    high: f32,
}

impl Default for Range {
    fn default() -> Range {
        Range { low: f32::MAX, high: f32::MIN }
    }
}

impl Range {
    fn widen(&mut self, bytes: &[u8]) {
        let numbers = bytes.as_chunks::<4>().0.iter().map(|&four| f32::from_ne_bytes(four));
        for number in numbers.filter(|number| number.is_finite()) {
            (self.low, self.high) = (self.low.min(number), self.high.max(number));
        }
    }

    /// `number` as a byte: 0 for the lowest, 255 for the highest.
    fn byte(self, number: f32) -> u8 {
        let span = if self.high > self.low { self.high - self.low } else { 1.0 };
        // Clamped to a byte's range, and what is no number is 0.
        #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "see above")]
        let byte = ((number - self.low) / span * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
        byte
    }
}

/// Where the samples of a decoded piece are.
#[derive(Clone, Copy)]
struct Samples {
    /// The first byte, the bytes of a row, and those from one plane to the
    /// next.
    from: usize,
    stride: usize,
    apart: usize,
    /// How many samples one pixel is after the one before it, and one color
    /// of a pixel after the one before it within a plane.
    step: usize,
    next: usize,
}

impl Samples {
    fn new<R: Read + Seek>(pieces: &Pieces<R>, size: (usize, usize), from: usize) -> Samples {
        let stride = pieces.stride(size.0);
        if pieces.planes == 1 {
            Samples { from, stride, apart: 0, step: pieces.shape.samples, next: 1 }
        } else {
            Samples { from, stride, apart: stride * size.1, step: 1, next: 0 }
        }
    }

    /// The sample `channel` of the pixel at `x`, `y`, as a byte.
    fn byte(
        &self,
        bytes: &[u8],
        (x, y): (usize, usize),
        channel: usize,
        shape: &Shape,
        range: Range,
    ) -> u8 {
        let row = self.from + channel * self.apart + y * self.stride;
        let index = x * self.step + channel * self.next;
        match shape.depth {
            8 => bytes[row + index],
            16 => {
                let at = row + index * 2;
                u16::from_ne_bytes([bytes[at], bytes[at + 1]]).to_be_bytes()[0]
            }
            32 => {
                let at = row + index * 4;
                let four = [bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]];
                range.byte(f32::from_ne_bytes(four))
            }
            depth => {
                let depth = usize::from(depth);
                let bit = index * depth;
                let most = 0xff >> (8 - depth);
                // A table is asked by the index itself, a shade is scaled.
                let scale = if shape.model == Model::Table { 1 } else { 255 / most };
                ((bytes[row + bit / 8] >> (8 - depth - bit % 8)) & most) * scale
            }
        }
    }

    /// The pixel at `at` as RGBA with straight alpha.
    fn pixel(
        &self,
        bytes: &[u8],
        at: (usize, usize),
        shape: &Shape,
        table: &[u16],
        range: Range,
    ) -> [u8; 4] {
        let sample = |channel| self.byte(bytes, at, channel, shape, range);
        let mut color = match shape.model {
            Model::Gray => [sample(0); 3],
            Model::Rgb => [sample(0), sample(1), sample(2)],
            Model::Cmyk => {
                let black = u16::from(255 - sample(3));
                let ink = |place| {
                    let light = u16::from(255 - sample(place)) * black / 255;
                    u8::try_from(light).unwrap_or(u8::MAX)
                };
                [ink(0), ink(1), ink(2)]
            }
            // The table has all reds, then all greens, then all blues.
            Model::Table => {
                let part = table.len() / 3;
                let index = usize::from(sample(0));
                let channel = |which: usize| {
                    let word = table.get(which * part + index).filter(|_| index < part);
                    word.map_or(0, |word| word.to_be_bytes()[0])
                };
                [channel(0), channel(1), channel(2)]
            }
        };
        let alpha = shape.alpha.map_or(255, |_| sample(shape.model.colors()));
        if shape.alpha == Some(Alpha::Premultiplied) {
            color = super::straighten(color, alpha);
        }
        [color[0], color[1], color[2], alpha]
    }
}

/// The bytes that the piece `index` has in the file, and no more than
/// [`Limits::FILE_BYTES`] of them.
fn packed<R: Read + Seek>(
    reader: &mut Reader<R>,
    place: (u64, u64),
) -> Result<Vec<u8>, ImageError> {
    let (offset, count) = place;
    let count = usize::try_from(count).ok().filter(|&count| count <= Limits::FILE_BYTES);
    let count = count.ok_or(ImageError::TooLarge)?;
    let file = reader.inner();
    file.seek(SeekFrom::Start(offset)).map_err(|_| ImageError::Damaged)?;
    let mut bytes = zeros(count)?;
    file.read_exact(&mut bytes).map_err(|_| ImageError::Damaged)?;
    Ok(bytes)
}

/// Where each piece is in the file, and how long it is.
fn places<R: Read + Seek>(reader: &mut Reader<R>) -> Result<Vec<(u64, u64)>, ImageError> {
    let (offsets, counts) = if reader.get_chunk_type() == ChunkType::Strip {
        (Tag::StripOffsets, Tag::StripByteCounts)
    } else {
        (Tag::TileOffsets, Tag::TileByteCounts)
    };
    let offsets = reader.get_tag_u64_vec(offsets).map_err(|error| why(&error))?;
    let counts = reader.get_tag_u64_vec(counts).map_err(|error| why(&error))?;
    Ok(offsets.into_iter().zip(counts).collect())
}

#[cfg(test)]
mod tests {
    use super::super::{Format, Image, ImageError, Profile, broken, probe, probe_tiff};

    /// A TIFF file in the byte order of small numbers first: one page of one
    /// strip, with `entries` of a tag, a type and its values.
    fn file(entries: &[(u16, u16, Vec<u8>)], strip: &[u8]) -> Vec<u8> {
        of_pieces(entries, (273, 279), &[strip])
    }

    /// As [`file`], with the `pieces` whose places and lengths `tags` say.
    fn of_pieces(entries: &[(u16, u16, Vec<u8>)], tags: (u16, u16), pieces: &[&[u8]]) -> Vec<u8> {
        let mut entries = entries.to_vec();
        // The pieces follow the header.
        let lengths = pieces.iter().map(|piece| u32::try_from(piece.len()).unwrap());
        let places = lengths.clone().scan(8, |at, length| {
            *at += length;
            Some(*at - length)
        });
        entries.push((tags.0, 4, places.flat_map(u32::to_le_bytes).collect()));
        entries.push((tags.1, 4, lengths.flat_map(u32::to_le_bytes).collect()));
        entries.sort();
        let strip = pieces.concat();
        let directory = (8 + strip.len()).next_multiple_of(2);
        let mut late_at = directory + 2 + entries.len() * 12 + 4;
        let mut out = b"II*\0".to_vec();
        out.extend(u32::try_from(directory).unwrap().to_le_bytes());
        out.extend(&strip);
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
        let planar = page((2, 1), &[4], 1, &planes, &[1]);
        assert_eq!(Image::decode(&planar).unwrap_err(), ImageError::Unknown);
        assert_eq!(probe(&page((65_535, 65_535), &[8], 1, &[], &[0])), Err(ImageError::TooLarge));
        assert_eq!(probe(b"II*\0\xff\xff\xff\x7f"), Err(ImageError::Damaged));
    }

    /// Some gigabytes of samples that a small file says it has, in one strip
    /// and in two.
    #[test]
    fn a_page_of_very_many_samples_a_pixel_is_too_large() {
        let one = page((16_400, 16), &vec![1; 32_769], 1, &[], &[]);
        assert_eq!(Image::decode(&one).unwrap_err(), ImageError::TooLarge);
        let rows = [(278, 3, shorts(&[8]))];
        let two = of_pieces(&entries((1024, 16), 65_535, 1, &rows), (273, 279), &[&[], &[]]);
        assert_eq!(Image::decode(&two).unwrap_err(), ImageError::TooLarge);
    }

    /// The entries of a page of 8-bit samples, without where its pieces are.
    fn entries(
        (width, height): (u16, u16),
        samples: u16,
        interpretation: u16,
        more: &[(u16, u16, Vec<u8>)],
    ) -> Vec<(u16, u16, Vec<u8>)> {
        let mut entries = vec![
            (256, 3, shorts(&[width])),
            (257, 3, shorts(&[height])),
            (258, 3, shorts(&vec![8; samples.into()])),
            (262, 3, shorts(&[interpretation])),
            (277, 3, shorts(&[samples])),
        ];
        entries.extend_from_slice(more);
        entries
    }

    /// The gray of each pixel of `file`.
    fn grays(file: &[u8]) -> Vec<u8> {
        rgba(file).chunks(4).map(|pixel| pixel[0]).collect()
    }

    /// A page of 3 by 3 gray pixels in two strips.
    fn strips() -> Vec<u8> {
        let rows = [(278, 3, shorts(&[2]))];
        of_pieces(&entries((3, 3), 1, 1, &rows), (273, 279), &[&[1, 2, 3, 4, 5, 6], &[7, 8, 9]])
    }

    #[test]
    fn strips_and_tiles_are_put_in_their_places() {
        assert_eq!(grays(&strips()), [1, 2, 3, 4, 5, 6, 7, 8, 9]);
        // Tiles of 16 by 16, of which a page of 18 by 2 has a corner.
        let sides = [(322, 3, shorts(&[16])), (323, 3, shorts(&[16]))];
        let [left, right] = [[10; 256], [20; 256]];
        let tiled = of_pieces(&entries((18, 2), 1, 1, &sides), (324, 325), &[&left, &right]);
        let row = [[10; 16].as_slice(), &[20; 2]].concat();
        assert_eq!(grays(&tiled), row.repeat(2));
    }

    #[test]
    fn planes_of_their_own_are_put_together() {
        let planar = [(284, 3, shorts(&[2]))];
        let one =
            of_pieces(&entries((2, 1), 3, 2, &planar), (273, 279), &[&[1, 2], &[3, 4], &[5, 6]]);
        assert_eq!(rgba(&one), [1, 3, 5, 255, 2, 4, 6, 255]);
        // Two strips a plane, of 16 bits.
        let mut entries = entries((1, 2), 3, 2, &planar);
        entries[2] = (258, 3, shorts(&[16; 3]));
        entries.push((278, 3, shorts(&[1])));
        let pieces = [1, 2, 3, 4, 5, 6].map(|value: u8| [0, value]);
        let pieces = pieces.each_ref().map(<[u8; 2]>::as_slice);
        let two = of_pieces(&entries, (273, 279), &pieces);
        assert_eq!(rgba(&two), [1, 3, 5, 255, 2, 4, 6, 255]);
    }

    /// A JPEG file of `width` by `height` pixels whose every component is
    /// one value all over, and the part of it that holds its tables. Each
    /// block says its first number and no other.
    fn jpeg(width: u16, height: u16, values: &[u8]) -> (Vec<u8>, Vec<u8>) {
        let part = |mark: u8, body: &[u8]| {
            let length = u16::try_from(body.len() + 2).unwrap().to_be_bytes();
            [&[0xff, mark], &length[..], body].concat()
        };
        // Every number is times 8, which makes the first one of a block its
        // value above the middle.
        let quantization = part(0xdb, &[&[0][..], &[8; 64]].concat());
        // The sizes of a first number, 0 to 8 bits, each in a code of 4 bits
        // that is the size itself, and one code of a bit that ends a block.
        let sizes = [&[0, 0, 0, 0, 9][..], &[0; 12], &[0, 1, 2, 3, 4, 5, 6, 7, 8]].concat();
        let ends = [&[0x10, 1][..], &[0; 15], &[0]].concat();
        let tables = [quantization, part(0xc4, &sizes), part(0xc4, &ends)].concat();
        let count = u8::try_from(values.len()).unwrap();
        let mut frame = vec![8];
        frame.extend([height, width].map(u16::to_be_bytes).concat());
        frame.push(count);
        let mut scan = vec![count];
        for id in 1..=count {
            frame.extend([id, 0x11, 0]);
            scan.extend([id, 0]);
        }
        scan.extend([0, 63, 0]);
        let (mut bits, mut used, mut coded) = (0u32, 0, Vec::new());
        let mut put = |value: u32, length: u32| {
            bits = bits << length | value;
            used += length;
            while used >= 8 {
                used -= 8;
                let byte = (bits >> used).to_le_bytes()[0];
                coded.push(byte);
                if byte == 0xff {
                    coded.push(0);
                }
            }
        };
        for block in 0..width.div_ceil(8) * height.div_ceil(8) {
            for &value in values {
                let above = if block == 0 { i32::from(value) - 128 } else { 0 };
                let size = 32 - above.unsigned_abs().leading_zeros();
                put(size, 4);
                // A number below 0 is told as one less, in its low bits.
                let low = if above < 0 { above - 1 } else { above };
                put(low.cast_unsigned() & ((1 << size) - 1), size);
                put(0, 1);
            }
        }
        put(0x7f, 7);
        let rest = [part(0xc0, &frame), part(0xda, &scan), coded, vec![0xff, 0xd9]].concat();
        let start = [0xff, 0xd8];
        let tables = [&start[..], &tables, &[0xff, 0xd9]].concat();
        (tables, [&start[..], &rest].concat())
    }

    /// A page of `width` by `height` pixels of JPEG in strips of 8 rows,
    /// whose components are `values` in each.
    fn scanned(width: u16, height: u16, interpretation: u16, values: &[u8]) -> Vec<u8> {
        // Each strip has as many rows as the page has in it.
        let strips: Vec<(Vec<u8>, Vec<u8>)> =
            (0..height).step_by(8).map(|top| jpeg(width, (height - top).min(8), values)).collect();
        let samples = u16::try_from(values.len()).unwrap();
        let tables = strips[0].0.clone();
        let more = [(259, 3, shorts(&[7])), (278, 3, shorts(&[8])), (347, 7, tables)];
        let pieces: Vec<&[u8]> = strips.iter().map(|(_, own)| own.as_slice()).collect();
        of_pieces(&entries((width, height), samples, interpretation, &more), (273, 279), &pieces)
    }

    #[test]
    fn jpeg_strips_are_read_with_the_tables_of_the_page() {
        assert_eq!(grays(&scanned(9, 12, 1, &[200])), [200; 9 * 12]);
        assert_eq!(grays(&scanned(3, 8, 0, &[200])), [55; 3 * 8]);
        assert_eq!(rgba(&scanned(2, 16, 2, &[10, 200, 90])), [10, 200, 90, 255].repeat(32));
        // YCbCr whose colors are both in the middle is gray.
        assert_eq!(rgba(&scanned(1, 1, 6, &[77, 128, 128])), [77, 77, 77, 255]);
        // Ink: no cyan, all magenta, no yellow, no black.
        assert_eq!(rgba(&scanned(1, 1, 5, &[0, 255, 0, 0])), [255, 0, 255, 255]);
        // Each strip a file of its own, without tables elsewhere.
        let (tables, own) = jpeg(4, 4, &[9]);
        let whole = [&tables[..tables.len() - 2], &own[2..]].concat();
        let more = [(259, 3, shorts(&[7]))];
        assert_eq!(grays(&file(&entries((4, 4), 1, 1, &more), &whole)), [9; 16]);
    }

    #[test]
    fn a_jpeg_page_that_is_not_its_own_is_said_to_be_so() {
        let (tables, own) = jpeg(8, 8, &[9]);
        let more = [(259, 3, shorts(&[7])), (347, 7, tables)];
        let wide = file(&entries((9, 8), 1, 1, &more), &own);
        assert_eq!(Image::decode(&wide).unwrap_err(), ImageError::Damaged);
        let color = file(&entries((8, 8), 3, 2, &more), &own);
        assert_eq!(Image::decode(&color).unwrap_err(), ImageError::Damaged);
        let old = [(259, 3, shorts(&[6]))];
        let old = file(&entries((8, 8), 1, 1, &old), &own);
        assert_eq!(Image::decode(&old).unwrap_err(), ImageError::Unknown);
    }

    /// A page of 8 by `height` pixels of group 3: each line white for 4
    /// pixels and black for 4, under `options`, with `interpretation`.
    fn fax(height: u16, interpretation: u16, options: u16, reversed: bool) -> Vec<u8> {
        const END: &str = "000000000001";
        // White for 4 is 1011, black for 4 is 011.
        let mut bits = String::from(END);
        for _ in 0..height {
            bits += "1011011";
            bits += END;
        }
        // The last line has no mark after it.
        bits.truncate(bits.len() - END.len());
        let mut strip: Vec<u8> = bits
            .as_bytes()
            .chunks(8)
            .map(|eight| {
                let byte = eight.iter().fold(0, |byte, &bit| byte << 1 | u8::from(bit == b'1'));
                byte << (8 - eight.len())
            })
            .collect();
        let mut more =
            vec![(259, 3, shorts(&[3])), (292, 4, u32::from(options).to_le_bytes().into())];
        if reversed {
            more.push((266, 3, shorts(&[2])));
            strip.iter_mut().for_each(|byte| *byte = byte.reverse_bits());
        }
        let mut entries = entries((8, height), 1, interpretation, &more);
        entries[2] = (258, 3, shorts(&[1]));
        file(&entries, &strip)
    }

    #[test]
    fn group_3_lines_are_read() {
        let line = [255, 255, 255, 255, 0, 0, 0, 0];
        assert_eq!(grays(&fax(2, 0, 0, false)), line.repeat(2));
        assert_eq!(grays(&fax(3, 0, 4, true)), line.repeat(3));
        assert_eq!(grays(&fax(1, 1, 0, false)), line.map(|shade| !shade));
        // Lines coded from the one before, and a page with lines missing.
        assert_eq!(Image::decode(&fax(2, 0, 1, false)).unwrap_err(), ImageError::Unknown);
        let mut short = fax(2, 0, 0, false);
        let at = short.windows(4).position(|tag| tag == [1, 1, 3, 0]).unwrap();
        short[at + 8] = 9;
        assert_eq!(Image::decode(&short).unwrap_err(), ImageError::Damaged);
    }

    #[test]
    fn a_page_is_read_from_its_file_within_the_room_given() {
        let decode =
            |file: &[u8], room| Image::decode_tiff_within(std::io::Cursor::new(file), 8, 8, room);
        let header = probe_tiff(std::io::Cursor::new(strips())).unwrap();
        assert_eq!((header.width(), header.height()), (3, 3));
        // The pixels and the largest strip.
        assert_eq!(*decode(&strips(), 36 + 6).unwrap().pixels, *rgba(&strips()));
        assert_eq!(decode(&strips(), 36 + 5).unwrap_err(), ImageError::TooLarge);
        // A page of one strip is decoded in its pixels' place.
        let one = page((2, 2), &[8, 8, 8], 2, &[], &[7; 12]);
        assert!(decode(&one, 16).is_ok());
        assert_eq!(decode(&one, 15).unwrap_err(), ImageError::TooLarge);
        // Samples larger than their pixels have a place of their size.
        let deep = page((2, 1), &[16; 3], 2, &[], &[7; 12]);
        assert!(decode(&deep, 12).is_ok());
        assert_eq!(decode(&deep, 11).unwrap_err(), ImageError::TooLarge);
    }

    #[test]
    fn a_broken_file_never_panics() {
        broken::every_way(&strips());
        broken::every_way(&scanned(2, 16, 2, &[10, 200, 90]));
        broken::every_way(&fax(3, 0, 4, false));
        broken::every_way(&table(4, &[0x12]));
        let more = [(274, 3, shorts(&[6])), (34675, 7, b"a profile".to_vec())];
        broken::every_way(&page((2, 2), &[8, 8, 8], 2, &more, &[1; 12]));
    }
}
