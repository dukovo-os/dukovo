// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! CCITT group 3 (compression 3), as fax machines and their programs write,
//! by the `fax` crate: lines coded on their own. Lines that are coded from
//! the one before them (`T4Options` bit 0) are not read.

use std::convert::Infallible;
use std::io::{Read, Seek};

use ::fax::Color;
use ::fax::decoder::{DecodeStatus, Group3Decoder, pels};
use ::tiff::tags::Tag;

use super::{
    Coding, ImageError, Limits, Model, Reader, Shape, WHITE_IS_ZERO, number, packed, places,
};

/// The tag that says how group 3 is coded.
const T4_OPTIONS: u16 = 292;

/// What `FillOrder` says of bytes that are filled from their lowest bit.
const LOWEST_FIRST: u16 = 2;

/// How a page of group 3 is read.
pub(super) struct Fax {
    places: Vec<(u64, u64)>,
    is_reversed: bool,
    is_inverted: bool,
}

impl Fax {
    pub(super) fn new<R: Read + Seek>(
        reader: &mut Reader<R>,
        coding: &Coding,
        shape: &Shape,
    ) -> Result<Fax, ImageError> {
        let options = reader.find_tag_unsigned::<u32>(Tag::Unknown(T4_OPTIONS)).ok().flatten();
        let is_one_bit = shape.model == Model::Gray && shape.depth == 1 && shape.samples == 1;
        if !is_one_bit || coding.is_planar || options.unwrap_or(0) & 1 != 0 {
            return Err(ImageError::Unknown);
        }
        Ok(Fax {
            places: places(reader)?,
            is_reversed: number(reader, Tag::FillOrder) == Some(LOWEST_FIRST),
            is_inverted: coding.photometric == WHITE_IS_ZERO,
        })
    }

    /// The most bytes a piece has in the file.
    pub(super) fn beside(&self) -> usize {
        let most = self.places.iter().map(|&(_, count)| count).max().unwrap_or(0);
        usize::try_from(most).unwrap_or(usize::MAX).min(Limits::FILE_BYTES)
    }

    /// Puts the piece `index` of `size` pixels into `out`, a bit a pixel.
    pub(super) fn read<R: Read + Seek>(
        &mut self,
        reader: &mut Reader<R>,
        index: usize,
        (width, height): (usize, usize),
        out: &mut [u8],
    ) -> Result<(), ImageError> {
        let place = *self.places.get(index).ok_or(ImageError::Damaged)?;
        let mut coded = packed(reader, place)?;
        if self.is_reversed {
            coded.iter_mut().for_each(|byte| *byte = byte.reverse_bits());
        }
        let columns = u16::try_from(width).map_err(|_| ImageError::Damaged)?;
        out.fill(0);
        let bytes = coded.into_iter().map(Ok::<u8, Infallible>);
        let mut decoder = Group3Decoder::new(bytes).map_err(|_| ImageError::Damaged)?;
        let mut read = 0;
        for row in out.chunks_exact_mut(width.div_ceil(8)).take(height) {
            // A line that no mark follows, as the last one may be, is told
            // as an error, with its changes there.
            let is_last = !matches!(decoder.advance(), Ok(DecodeStatus::Incomplete));
            if decoder.transitions().is_empty() {
                return Err(ImageError::Damaged);
            }
            for (x, color) in pels(decoder.transitions(), columns).enumerate() {
                // As libtiff has it, a black run is of ones.
                if color == Color::Black {
                    row[x / 8] |= 0x80 >> (x % 8);
                }
            }
            read += 1;
            if is_last {
                break;
            }
        }
        if read < height {
            return Err(ImageError::Damaged);
        }
        if self.is_inverted {
            out.iter_mut().for_each(|byte| *byte = !*byte);
        }
        Ok(())
    }
}
