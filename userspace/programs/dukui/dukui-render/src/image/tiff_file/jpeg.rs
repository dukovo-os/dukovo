// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! JPEG inside TIFF (compression 7, TIFF's second technical note), as office
//! scanners write: each strip or tile is a JPEG file whose tables may be in
//! a tag of the page instead (`JPEGTables`). `zune-jpeg` reads it, and the
//! page says what its components are: YCbCr is made RGB, all others are
//! taken as they are.

use std::io::{Read, Seek};

use ::tiff::tags::Tag;
use zune_jpeg::JpegDecoder;
use zune_jpeg::zune_core::bytestream::ZCursor;
use zune_jpeg::zune_core::colorspace::ColorSpace;
use zune_jpeg::zune_core::options::DecoderOptions;

use super::{
    BLACK_IS_ZERO, Coding, INK, ImageError, Limits, Model, RGB, Reader, Shape, WHITE_IS_ZERO,
    YCBCR, first, number, packed, places, zeros,
};

/// The model, depth and samples of a page of JPEG.
pub(super) fn layout<R: Read + Seek>(
    reader: &mut Reader<R>,
    photometric: u16,
) -> Result<(Model, u8, usize), ImageError> {
    let samples = number(reader, Tag::SamplesPerPixel).unwrap_or(1);
    let depth = first(reader, Tag::BitsPerSample).and_then(|bits| u8::try_from(bits).ok());
    let model = match (photometric, samples) {
        (WHITE_IS_ZERO | BLACK_IS_ZERO, 1) => Model::Gray,
        (RGB, 3 | 4) | (YCBCR, 3) => Model::Rgb,
        (INK, 4) => Model::Cmyk,
        _ => return Err(ImageError::Unknown),
    };
    if depth != Some(8) {
        return Err(ImageError::Unknown);
    }
    Ok((model, 8, usize::from(samples)))
}

/// How a page of JPEG is read.
pub(super) struct Jpeg {
    places: Vec<(u64, u64)>,
    /// The tables that each piece's own file goes without.
    tables: Vec<u8>,
    photometric: u16,
    samples: usize,
    /// The sides of a whole piece.
    piece: (usize, usize),
}

impl Jpeg {
    pub(super) fn new<R: Read + Seek>(
        reader: &mut Reader<R>,
        coding: &Coding,
        shape: &Shape,
        piece: (usize, usize),
    ) -> Result<Jpeg, ImageError> {
        let tables = reader.get_tag_u8_vec(Tag::JPEGTables).unwrap_or_default();
        Ok(Jpeg {
            places: places(reader)?,
            tables,
            photometric: coding.photometric,
            samples: shape.samples,
            piece,
        })
    }

    /// The most bytes that reading a piece takes: its file, the piece as the
    /// reader makes it where that is larger than what is wanted, and the
    /// numbers that a progressive one is built from.
    pub(super) fn beside(&self) -> usize {
        let most = self.places.iter().map(|&(_, count)| count).max().unwrap_or(0);
        let file = usize::try_from(most).unwrap_or(usize::MAX).min(Limits::FILE_BYTES);
        let whole = (self.piece.0 * self.piece.1).saturating_mul(self.samples);
        file.saturating_add(self.tables.len()).saturating_add(whole)
    }

    /// The file of the piece: the tables, without their end mark, then the
    /// piece's own without its start mark.
    fn file<R: Read + Seek>(
        &self,
        reader: &mut Reader<R>,
        index: usize,
    ) -> Result<Vec<u8>, ImageError> {
        let place = *self.places.get(index).ok_or(ImageError::Damaged)?;
        let own = packed(reader, place)?;
        let Some(tables) = self.tables.strip_suffix(&[0xff, 0xd9]) else { return Ok(own) };
        let rest = own.strip_prefix(&[0xff, 0xd8]).ok_or(ImageError::Damaged)?;
        Ok([tables, rest].concat())
    }

    /// Puts the piece `index` of `size` pixels into `out`.
    pub(super) fn read<R: Read + Seek>(
        &mut self,
        reader: &mut Reader<R>,
        index: usize,
        size: (usize, usize),
        out: &mut [u8],
    ) -> Result<(), ImageError> {
        let file = self.file(reader, index)?;
        let options = DecoderOptions::default()
            .set_max_width(usize::from(u16::MAX))
            .set_max_height(usize::from(u16::MAX));
        let mut decoder = JpegDecoder::new_with_options(ZCursor::new(&file[..]), options);
        decoder.decode_headers().map_err(|_| ImageError::Damaged)?;
        let info = decoder.info().ok_or(ImageError::Damaged)?;
        let (width, height) = (usize::from(info.width), usize::from(info.height));
        // A tile is coded whole, though the page may end within it.
        let is_of_the_piece = width == self.piece.0 && (size.1..=self.piece.1).contains(&height);
        if !is_of_the_piece || usize::from(info.components) != self.samples {
            return Err(ImageError::Damaged);
        }
        // A progressive file is built from numbers of 2 bytes a sample, which
        // are held beside its pixels.
        let is_progressive = file.windows(2).any(|mark| mark == [0xff, 0xc2]);
        if is_progressive && (width * height) as u64 > Limits::PIXELS / 4 {
            return Err(ImageError::TooLarge);
        }
        let coded = decoder.input_colorspace().ok_or(ImageError::Damaged)?;
        // Components that are asked for as they are coded are not changed.
        let wanted = if self.photometric == YCBCR { ColorSpace::RGB } else { coded };
        if wanted.num_components() != self.samples || coded == ColorSpace::YCCK {
            return Err(ImageError::Unknown);
        }
        decoder.set_options(options.jpeg_set_out_colorspace(wanted));
        let stride = size.0 * self.samples;
        if (width, height) == size {
            decoder.decode_into(out).map_err(|_| ImageError::Damaged)?;
        } else {
            let mut whole = zeros(width * height * self.samples)?;
            decoder.decode_into(&mut whole).map_err(|_| ImageError::Damaged)?;
            for (to, from) in out.chunks_exact_mut(stride).zip(whole.chunks(width * self.samples)) {
                to.copy_from_slice(&from[..stride]);
            }
        }
        if self.photometric == WHITE_IS_ZERO {
            out.iter_mut().for_each(|byte| *byte = !*byte);
        }
        Ok(())
    }
}
