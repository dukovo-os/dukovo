// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Writing boot archives: ustar files that [`crate::open`] accepts, and
//! that are the same bytes every time for the same files, so images can
//! be reproduced (owner 0, no user or group names, the times given).

use super::packed::{PACKED, PIECE, UNPACKED};
use super::{BLOCK, CHECKSUM, Error, LINK, MAX_PATH, MODE, MTIME, NAME, PREFIX, SIZE, TYPE};

/// An archive being written. Entries go in in order of their paths, a
/// directory before what is in it.
#[derive(Default)]
pub struct Writer {
    bytes: Vec<u8>,
    headers: Headers,
}

impl Writer {
    /// An empty archive.
    pub fn new() -> Writer {
        Writer::default()
    }

    /// Adds a directory.
    pub fn directory(&mut self, path: &str, mode: u32, mtime: u64) -> Result<(), Error> {
        let header = self.headers.directory(path, mode, mtime)?;
        self.bytes.extend_from_slice(&header);
        Ok(())
    }

    /// Adds a regular file.
    pub fn file(&mut self, path: &str, mode: u32, mtime: u64, data: &[u8]) -> Result<(), Error> {
        let header = self.headers.file(path, mode, mtime, data.len() as u64)?;
        self.bytes.extend_from_slice(&header);
        self.bytes.extend_from_slice(data);
        self.bytes.resize(self.bytes.len() + padding(data.len() as u64), 0);
        Ok(())
    }

    /// Adds a regular file as `packer` was given it: packed, if that made
    /// it smaller.
    pub fn packed(
        &mut self,
        path: &str,
        mode: u32,
        mtime: u64,
        packer: &Packer,
    ) -> Result<(), Error> {
        let header = self.headers.packed(path, mode, mtime, packer)?;
        self.bytes.extend_from_slice(&header);
        for part in packer.stored() {
            self.bytes.extend_from_slice(part);
        }
        self.bytes.resize(self.bytes.len() + padding(packer.stored_len()), 0);
        Ok(())
    }

    /// Adds a symbolic link to `target`, at most [`crate::MAX_LINK`]
    /// bytes.
    pub fn symlink(&mut self, path: &str, target: &str, mtime: u64) -> Result<(), Error> {
        let header = self.headers.symlink(path, target, mtime)?;
        self.bytes.extend_from_slice(&header);
        Ok(())
    }

    /// The archive's bytes, with the two blocks of zeros that end it.
    pub fn finish(mut self) -> Vec<u8> {
        self.bytes.extend_from_slice(&END);
        self.bytes
    }
}

/// The two blocks of zeros that end an archive.
pub const END: [u8; 2 * BLOCK] = [0; 2 * BLOCK];

/// How many zeros follow a file of `size` bytes, to the end of its last
/// block.
pub const fn padding(size: u64) -> usize {
    (size.next_multiple_of(BLOCK as u64) - size) as usize
}

/// A file's bytes on their way into an archive packed (ADR 0939): given a
/// piece at a time, each with the zstd frame it packs to.
#[derive(Default)]
pub struct Packer {
    size: u64,
    /// Where each piece ends, as the archive has them.
    table: Vec<u8>,
    pieces: Vec<u8>,
    /// Whether a frame is among the pieces.
    smaller: bool,
}

impl Packer {
    /// An empty file.
    pub fn new() -> Packer {
        Packer::default()
    }

    /// Makes it an empty file again, for the next one, and keeps its
    /// memory.
    pub fn clear(&mut self) {
        self.size = 0;
        self.table.clear();
        self.pieces.clear();
        self.smaller = false;
    }

    /// Adds the file's next piece: its bytes, `plain`, [`PIECE`] of them
    /// but for the file's last, and the zstd frame they pack to. The frame
    /// is taken if it is smaller by a block of the archive or more: by less,
    /// it would cost the reader's time and save nothing.
    ///
    /// # Errors
    ///
    /// [`Error::BadPacking`] for a piece of another length, and past the
    /// 4 GiB of pieces the table can count.
    pub fn add(&mut self, plain: &[u8], frame: &[u8]) -> Result<(), Error> {
        let follows_whole = self.size.is_multiple_of(PIECE as u64);
        if !follows_whole || plain.is_empty() || plain.len() > PIECE {
            return Err(Error::BadPacking);
        }
        let smaller = !frame.is_empty() && frame.len() + BLOCK <= plain.len();
        let piece = if smaller { frame } else { plain };
        let end = u32::try_from(self.pieces.len() + piece.len()).map_err(|_| Error::BadPacking)?;
        self.table.extend_from_slice(&end.to_le_bytes());
        self.pieces.extend_from_slice(piece);
        self.size += plain.len() as u64;
        self.smaller |= smaller;
        Ok(())
    }

    /// The file's own size.
    pub fn size(&self) -> u64 {
        self.size
    }

    /// What the archive has of the file, in two parts: the table and the
    /// pieces, or, of a file no piece of which got smaller, nothing and
    /// the file's bytes.
    pub fn stored(&self) -> [&[u8]; 2] {
        [if self.smaller { &self.table } else { &[] }, &self.pieces]
    }

    /// How many bytes [`Packer::stored`] is, which the [`padding`] follows.
    pub fn stored_len(&self) -> u64 {
        self.stored().iter().map(|part| part.len() as u64).sum()
    }
}

/// The headers of an archive written a piece at a time, as a file too
/// big to hold in memory is: each entry's header block, which the caller
/// writes, then a file's bytes and its [`padding`], and last [`END`].
/// Entries go in in order of their paths, a directory before what is in
/// it, as with [`Writer`], which is made of these.
#[derive(Default)]
pub struct Headers {
    last: Option<String>,
}

impl Headers {
    /// No entries yet.
    pub fn new() -> Headers {
        Headers::default()
    }

    /// A directory's header.
    pub fn directory(&mut self, path: &str, mode: u32, mtime: u64) -> Result<[u8; BLOCK], Error> {
        self.header(path, b'5', mode, mtime, 0, "")
    }

    /// The header of a regular file of `size` bytes, which follow it.
    pub fn file(
        &mut self,
        path: &str,
        mode: u32,
        mtime: u64,
        size: u64,
    ) -> Result<[u8; BLOCK], Error> {
        self.header(path, b'0', mode, mtime, size, "")
    }

    /// The header of the regular file `packer` was given, whose
    /// [`Packer::stored`] bytes follow it.
    pub fn packed(
        &mut self,
        path: &str,
        mode: u32,
        mtime: u64,
        packer: &Packer,
    ) -> Result<[u8; BLOCK], Error> {
        if !packer.smaller {
            return self.file(path, mode, mtime, packer.size);
        }
        let mut header = self.header(path, PACKED, mode, mtime, packer.stored_len(), "")?;
        octal(&mut header, UNPACKED, packer.size)?;
        sum(&mut header);
        Ok(header)
    }

    /// The header of a symbolic link to `target`, at most
    /// [`crate::MAX_LINK`] bytes.
    pub fn symlink(&mut self, path: &str, target: &str, mtime: u64) -> Result<[u8; BLOCK], Error> {
        if target.is_empty() || target.len() > LINK.1 || target.contains('\0') {
            return Err(Error::BadLink);
        }
        self.header(path, b'2', 0o777, mtime, 0, target)
    }

    fn header(
        &mut self,
        path: &str,
        kind: u8,
        mode: u32,
        mtime: u64,
        size: u64,
        link: &str,
    ) -> Result<[u8; BLOCK], Error> {
        let path = path.trim_matches('/');
        let named = |c: &str| !c.is_empty() && c != "." && c != "..";
        if path.is_empty() || path.len() > MAX_PATH || !path.split('/').all(named) {
            return Err(Error::BadPath);
        }
        let parts = |p: &str| p.split('/').map(str::to_owned).collect::<Vec<_>>();
        if self.last.as_deref().is_some_and(|last| parts(last) >= parts(path)) {
            return Err(Error::Order);
        }
        // A name of up to 100 bytes, and what does not fit in the prefix,
        // split at a `/`.
        let (prefix, name) = if path.len() <= NAME.1 {
            ("", path)
        } else {
            let split = path
                .char_indices()
                .filter(|&(i, c)| c == '/' && i <= PREFIX.1 && path.len() - i - 1 <= NAME.1)
                .map(|(i, _)| i)
                .next()
                .ok_or(Error::BadPath)?;
            (&path[..split], &path[split + 1..])
        };
        let mut header = [0u8; BLOCK];
        header[NAME.0..NAME.0 + name.len()].copy_from_slice(name.as_bytes());
        octal(&mut header, MODE, u64::from(mode & 0o7777))?;
        octal(&mut header, (108, 8), 0)?;
        octal(&mut header, (116, 8), 0)?;
        octal(&mut header, SIZE, size)?;
        octal(&mut header, MTIME, mtime)?;
        header[TYPE] = kind;
        header[LINK.0..LINK.0 + link.len()].copy_from_slice(link.as_bytes());
        header[257..263].copy_from_slice(b"ustar\0");
        header[263..265].copy_from_slice(b"00");
        header[PREFIX.0..PREFIX.0 + prefix.len()].copy_from_slice(prefix.as_bytes());
        sum(&mut header);
        self.last = Some(path.to_owned());
        Ok(header)
    }
}

/// Writes the checksum of `header`'s other fields into it.
fn sum(header: &mut [u8; BLOCK]) {
    header[CHECKSUM.0..CHECKSUM.0 + CHECKSUM.1].fill(b' ');
    let sum: u64 = header.iter().map(|&b| u64::from(b)).sum();
    // Six digits, a NUL and a space, as tar writes it.
    let digits = format!("{sum:06o}\0 ");
    header[CHECKSUM.0..CHECKSUM.0 + CHECKSUM.1].copy_from_slice(digits.as_bytes());
}

/// Writes `value` in octal into field `(offset, len)`: zero-padded digits
/// and a NUL.
fn octal(header: &mut [u8; BLOCK], (offset, len): (usize, usize), value: u64) -> Result<(), Error> {
    let digits = format!("{value:0width$o}\0", width = len - 1);
    if digits.len() != len {
        return Err(Error::BadNumber);
    }
    header[offset..offset + len].copy_from_slice(digits.as_bytes());
    Ok(())
}
