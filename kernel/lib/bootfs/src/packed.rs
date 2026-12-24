// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Packed files (ADR 0939): a file whose bytes are in the archive in
//! pieces of [`PIECE`] bytes, each compressed by itself, so that any part
//! of the file is read by unpacking the piece it is in and no other.
//!
//! A packed file has a header as every file has, with [`PACKED`] as its
//! type, one of the letters POSIX leaves to each implementation, and the
//! file's own size in the header's last bytes, which ustar leaves unused
//! ([`UNPACKED`]). What follows, of the size every reader finds in the
//! usual field, is a table with where each piece ends, a little-endian
//! number of 32 bits counted from the table's end, and then the pieces,
//! one after the other: each a zstd frame, or the piece's own bytes if
//! packing does not make them fewer, which its length tells.
//!
//! This crate unpacks nothing: [`Packed::piece`] gives a piece as it is
//! in the archive, and who reads it brings the decoder.

use crate::Error;

/// How many bytes of a file each of its pieces holds, but the last, which
/// holds the rest: as many as a zstd block, so that a piece is one block.
pub const PIECE: usize = 128 * 1024;

/// The type of a packed file in its header.
pub(crate) const PACKED: u8 = b'Z';

/// Where a packed file's header has the file's own size: ustar's padding.
pub(crate) const UNPACKED: (usize, usize) = (500, 12);

/// The bytes of an entry of the table.
const END: usize = 4;

/// A packed file's bytes, checked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Packed<'a> {
    size: u64,
    /// Where each piece ends.
    ends: &'a [[u8; END]],
    pieces: &'a [u8],
}

/// A piece of a packed file, as it is in the archive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Piece<'a> {
    /// The file's bytes themselves.
    Plain(&'a [u8]),
    /// A zstd frame, which unpacks to [`Packed::piece_len`] bytes.
    Zstd(&'a [u8]),
}

impl<'a> Packed<'a> {
    /// A file of `size` bytes, not 0, that is `stored` in the archive: its
    /// table, then its pieces. Whether the frames unpack is found when
    /// they are.
    ///
    /// # Errors
    ///
    /// [`Error::BadPacking`] if the table does not give each piece at
    /// least one byte, at most as many as it unpacks to, and all of them
    /// what follows it.
    pub fn new(size: u64, stored: &'a [u8]) -> Result<Packed<'a>, Error> {
        let count = usize::try_from(size.div_ceil(PIECE as u64)).map_err(|_| Error::BadPacking)?;
        let table = count.checked_mul(END).ok_or(Error::BadPacking)?;
        let (table, pieces) = stored.split_at_checked(table).ok_or(Error::BadPacking)?;
        let packed = Packed { size, ends: table.as_chunks().0, pieces };
        let mut start = 0;
        for index in 0..count {
            let end = packed.end(index).ok_or(Error::BadPacking)?;
            if end <= start || end - start > packed.piece_len(index) {
                return Err(Error::BadPacking);
            }
            start = end;
        }
        if count == 0 || start != pieces.len() {
            return Err(Error::BadPacking);
        }
        Ok(packed)
    }

    /// The file's own size.
    pub fn size(&self) -> u64 {
        self.size
    }

    /// How many bytes of the file piece `index` holds: 0 past the last.
    pub fn piece_len(&self, index: usize) -> usize {
        let start = (index as u64).saturating_mul(PIECE as u64);
        // At most PIECE, so it fits.
        self.size.saturating_sub(start).min(PIECE as u64) as usize
    }

    /// Piece `index` of the file, which holds its bytes from
    /// `index * PIECE` on; `None` past the last.
    pub fn piece(&self, index: usize) -> Option<Piece<'a>> {
        let end = self.end(index)?;
        let start = index.checked_sub(1).map_or(Some(0), |before| self.end(before))?;
        let bytes = self.pieces.get(start..end)?;
        Some(if bytes.len() == self.piece_len(index) {
            Piece::Plain(bytes)
        } else {
            Piece::Zstd(bytes)
        })
    }

    /// The file's pieces, in order.
    pub fn pieces(&self) -> impl Iterator<Item = Piece<'a>> + use<'a> {
        let packed = *self;
        (0..packed.ends.len()).map_while(move |index| packed.piece(index))
    }

    fn end(&self, index: usize) -> Option<usize> {
        self.ends.get(index).map(|end| u32::from_le_bytes(*end) as usize)
    }
}
