// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Packing files into an archive (ADR 1229). Nothing here reaches a file:
//! what goes in comes as bytes, and what comes out is bytes and where in the
//! archive they go.
//!
//! What goes in is cut into pieces, which threads pack side by side, each
//! without a look at the others. What they give is laid down in the order in
//! which the pieces went in, so the same files always make the same archive,
//! but for what a password hides. A large file begins a piece of its own:
//! when it cannot be read to its end, the archive goes back to where that
//! piece began.
//!
//! [`zip`] and [`sevenz`] write their formats, and [`tar`] that of the
//! stream that is packed with Zstandard.

use std::collections::VecDeque;
use std::io;
use std::time::Duration;

use file_work::archive::Format;

mod press;
mod sevenz;
mod shrink;
mod tar;
#[cfg(test)]
pub(crate) mod tests;
mod zip;

use press::{Asked, Press, Slot, Way};
use sevenz::SevenZ;
use zip::Zip;

/// How many bytes a piece has at most: more pack better, and take longer
/// until they show as done.
const PIECE_ZIP: usize = if cfg!(test) { 16 } else { 1 << 20 };
const PIECE_ZST: usize = if cfg!(test) { 1 << 10 } else { 4 << 20 };
const PIECE_7Z: usize = if cfg!(test) { 24 } else { 16 << 20 };
/// How many threads pack at most. One that packs for 7Z holds a hundred
/// megabytes.
const THREADS: usize = 8;
const THREADS_7Z: usize = 4;
/// How many pieces wait for one that is not packed yet, for each thread.
const WAIT: usize = 2;

/// What something in an archive is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum What {
    /// A folder.
    Folder,
    /// A file.
    File,
    /// A link, which leads there.
    Link(String),
}

/// Something that goes into an archive.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// Its path in the archive, the names with a `/` between them.
    pub path: String,
    /// What it is.
    pub what: What,
    /// Who may do what with it, as nine bits.
    pub mode: u32,
    /// The numbers of the person and of the group it belongs to.
    pub owner: (u32, u32),
    /// When it was changed, in seconds since 1970.
    pub changed: i64,
}

impl Entry {
    /// Its mode with its kind, as `stat` gives it.
    fn unix_mode(&self) -> u32 {
        let kind = match self.what {
            What::Folder => 0o040_000,
            What::File => 0o100_000,
            What::Link(_) => 0o120_000,
        };
        kind | self.mode & 0o777
    }
}

/// Bytes, and where in the archive they go.
pub type Write = (u64, Vec<u8>);

/// How many things are in the archive, and how many bytes they had.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Count {
    /// Files, folders and links.
    pub things: u64,
    /// What the files had in them.
    pub bytes: u64,
}

/// A piece on its way through the threads.
struct Piece {
    slot: Slot,
    count: Count,
    /// What a ZIP archive has to say of it.
    note: Option<zip::Note>,
}

/// Where an archive was when a large file began.
struct Mark {
    /// The number of its first piece.
    piece: u64,
    /// How many files the list at the end had.
    listed: usize,
    /// What went in without a byte, and is in no piece yet.
    count: Count,
    /// What was laid down by then, once its first piece is.
    before: Option<Laid>,
}

/// What is laid down of an archive.
#[derive(Clone)]
struct Laid {
    /// Where the next bytes go.
    at: u64,
    count: Count,
    writer: Far,
}

/// How far a format is, to go back to.
#[derive(Clone)]
enum Far {
    Zip(zip::Laid),
    TarZst,
    SevenZ(sevenz::Laid),
}

/// The three formats.
enum Writer {
    Zip(Box<Zip>),
    TarZst,
    SevenZ(SevenZ),
}

/// An archive that is being written.
pub struct Archive {
    writer: Writer,
    press: Press,
    /// How many bytes a piece has.
    piece: usize,
    /// What the next piece has so far.
    raw: Vec<u8>,
    count: Count,
    /// How many bytes of the file that goes in are in.
    taken: u64,
    /// The pieces that are on their way, and the number of the first one.
    pieces: VecDeque<Piece>,
    first: u64,
    mark: Option<Mark>,
    /// Where the next bytes go, and what is in those that went.
    at: u64,
    laid: Count,
    is_over: bool,
}

impl Archive {
    /// An empty archive of `format`, which opens only with `password` if
    /// there is one, and at which at most `threads` pack.
    ///
    /// # Errors
    ///
    /// When there are no random numbers for what a password hides, or no
    /// thread.
    pub fn new(format: Format, password: Option<&str>, threads: usize) -> io::Result<Archive> {
        let (writer, piece, most) = match format {
            Format::Zip => (Writer::Zip(Box::new(Zip::new(password)?)), PIECE_ZIP, THREADS),
            Format::TarZst => (Writer::TarZst, PIECE_ZST, THREADS),
            Format::SevenZ => (Writer::SevenZ(SevenZ::new(password)?), PIECE_7Z, THREADS_7Z),
        };
        let at = if let Writer::SevenZ(_) = writer { sevenz::FIRST } else { 0 };
        Ok(Archive {
            writer,
            press: Press::new(threads.clamp(1, most))?,
            piece,
            raw: Vec::new(),
            count: Count::default(),
            taken: 0,
            pieces: VecDeque::new(),
            first: 0,
            mark: None,
            at,
            laid: Count::default(),
            is_over: false,
        })
    }

    /// Up to how many bytes a file is read whole before it goes in, so that
    /// one that cannot be read never began.
    #[must_use]
    pub fn small(&self) -> u64 {
        self.piece.min(PIECE_ZIP) as u64
    }

    /// Puts `entry` in with all that is in it: nothing, unless it is a file.
    pub fn put(&mut self, entry: Entry, content: &[u8]) {
        // Where a link leads is its content, but in TAR.
        let target = match &entry.what {
            What::Link(target) if !matches!(self.writer, Writer::TarZst) => target.clone(),
            _ => String::new(),
        };
        let content = if target.is_empty() { content } else { target.as_bytes() };
        self.begin(entry, content.len() as u64);
        self.add(content, target.is_empty());
        self.end();
    }

    /// Begins a large file, in which `size` bytes are. It is in the archive
    /// once [`Archive::end`] was called, and until then it can be taken back.
    pub fn begin_large(&mut self, entry: Entry, size: u64) {
        if !self.raw.is_empty() {
            self.send(false);
        }
        let listed = match &self.writer {
            Writer::SevenZ(writer) => writer.listed(),
            Writer::Zip(_) | Writer::TarZst => 0,
        };
        let piece = self.first + self.pieces.len() as u64;
        self.mark = Some(Mark { piece, listed, count: self.count, before: None });
        self.begin(entry, size);
    }

    fn begin(&mut self, entry: Entry, size: u64) {
        self.taken = 0;
        match &mut self.writer {
            Writer::Zip(writer) => writer.begin(entry, size),
            Writer::TarZst => tar::head(&mut self.raw, &entry, size),
            Writer::SevenZ(writer) => writer.begin(entry, size),
        }
    }

    /// Puts more of a file in.
    pub fn more(&mut self, bytes: &[u8]) {
        self.add(bytes, true);
    }

    /// Puts bytes in, which are a file's if they `count`.
    fn add(&mut self, mut bytes: &[u8], count: bool) {
        while !bytes.is_empty() {
            // Only now is it sure that more of the file follows.
            if self.raw.len() >= self.piece {
                self.send(false);
            }
            let (now, later) = bytes.split_at(bytes.len().min(self.piece - self.raw.len()));
            match &mut self.writer {
                Writer::Zip(writer) => writer.more(now),
                Writer::TarZst => {}
                Writer::SevenZ(writer) => writer.more(now),
            }
            self.raw.extend_from_slice(now);
            self.count.bytes += if count { now.len() as u64 } else { 0 };
            self.taken += now.len() as u64;
            bytes = later;
        }
    }

    /// Ends a file: all of it is in.
    pub fn end(&mut self) {
        self.count.things += 1;
        match &mut self.writer {
            Writer::Zip(_) => self.send(true),
            Writer::TarZst => tar::fill(&mut self.raw, self.taken),
            Writer::SevenZ(_) => {}
        }
        if self.raw.len() >= self.piece {
            self.send(false);
        }
        self.mark = None;
    }

    /// Takes the large file back that did not end: the archive is as it was
    /// before.
    pub fn take_back(&mut self) {
        let Some(mark) = self.mark.take() else { return };
        self.raw.clear();
        self.count = mark.count;
        // What the threads make of its pieces is not wanted any more.
        self.pieces.truncate(mark.piece.saturating_sub(self.first) as usize);
        match &mut self.writer {
            Writer::Zip(writer) => writer.forget(),
            Writer::TarZst => {}
            Writer::SevenZ(writer) => writer.forget(mark.listed),
        }
        if let Some(before) = mark.before {
            (self.at, self.laid) = (before.at, before.count);
            match (&mut self.writer, before.writer) {
                (Writer::Zip(writer), Far::Zip(laid)) => writer.back_to(laid),
                (Writer::SevenZ(writer), Far::SevenZ(laid)) => writer.back_to(laid),
                _ => {}
            }
        }
    }

    /// Says that nothing more goes in. What is on its way is still to be
    /// laid down, and then comes [`Archive::close`].
    pub fn finish(&mut self) {
        if self.is_over {
            return;
        }
        self.is_over = true;
        if let Writer::TarZst = self.writer {
            tar::finish(&mut self.raw);
        }
        if !self.raw.is_empty() {
            self.send(false);
        }
    }

    /// Hands what there is of a piece to the threads.
    fn send(&mut self, is_last: bool) {
        let raw = std::mem::take(&mut self.raw);
        let (way, note) = match &mut self.writer {
            Writer::Zip(writer) => writer.way(is_last),
            Writer::TarZst => (Way::Zstd, None),
            Writer::SevenZ(_) => (Way::Lzma2, None),
        };
        let slot = self.press.pack(Asked { raw, way });
        let count = std::mem::take(&mut self.count);
        self.pieces.push_back(Piece { slot, count, note });
    }

    /// Whether as many pieces are on their way as there may be: one is to be
    /// laid down before more goes in.
    #[must_use]
    pub fn is_full(&self) -> bool {
        self.pieces.len() >= WAIT * self.press.threads()
    }

    /// Whether nothing is on its way.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.pieces.is_empty()
    }

    /// Lays the next piece down: gives what is to be written for it. None
    /// when it is not packed after `wait`.
    ///
    /// # Panics
    ///
    /// When a thread did.
    pub fn lay(&mut self, wait: Duration) -> Option<Vec<Write>> {
        let packed = self.pieces.front()?.slot.wait(wait)?;
        let piece = self.pieces.pop_front()?;
        if self.mark.as_ref().is_some_and(|mark| mark.piece == self.first) {
            let writer = match &self.writer {
                Writer::Zip(writer) => Far::Zip(writer.laid()),
                Writer::TarZst => Far::TarZst,
                Writer::SevenZ(writer) => Far::SevenZ(writer.laid()),
            };
            let before = Some(Laid { at: self.at, count: self.laid, writer });
            if let Some(mark) = &mut self.mark {
                mark.before = before;
            }
        }
        self.first += 1;
        self.count_laid(piece.count);
        let at = &mut self.at;
        Some(match &mut self.writer {
            Writer::Zip(writer) => piece.note.map_or_default(|note| writer.lay(at, packed, note)),
            Writer::TarZst => vec![next(at, packed.bytes)],
            Writer::SevenZ(writer) => vec![next(at, writer.lay(packed.bytes))],
        })
    }

    fn count_laid(&mut self, count: Count) {
        self.laid.things += count.things;
        self.laid.bytes += count.bytes;
    }

    /// What is in the pieces that were laid down, and after
    /// [`Archive::close`] all that is in the archive.
    #[must_use]
    pub fn laid(&self) -> Count {
        self.laid
    }

    /// Ends the archive once nothing is on its way: gives the last that is to
    /// be written, and how long the archive is.
    ///
    /// # Errors
    ///
    /// When there are no random numbers for what a password hides.
    pub fn close(&mut self) -> io::Result<(Vec<Write>, u64)> {
        // What has no byte is in no piece, but in the list at the end.
        let count = std::mem::take(&mut self.count);
        self.count_laid(count);
        let at = &mut self.at;
        let writes = match &mut self.writer {
            Writer::Zip(writer) => vec![next(at, writer.close(*at))],
            Writer::TarZst => Vec::new(),
            Writer::SevenZ(writer) => writer.close(at)?,
        };
        Ok((writes, self.at))
    }
}

/// `bytes` where the archive goes on at `at`, which moves behind them.
fn next(at: &mut u64, bytes: Vec<u8>) -> Write {
    let here = *at;
    *at += bytes.len() as u64;
    (here, bytes)
}
