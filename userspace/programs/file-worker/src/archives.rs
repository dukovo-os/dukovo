// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Archives, one member after the other: the same readers list one for a
//! preview and unpack it, so a member's bytes are handed out as they are
//! read, and none is held whole. Each format is in a module of its own;
//! `packed` has what a single stream is packed with.
//!
//! A format with a table of its members (ZIP, 7Z, ISO, CAB, RAR) is listed
//! without unpacking anything. The others are read through, a preview only
//! for [`READING`].

use std::cell::Cell;
use std::fs::File;
use std::io::{self, Cursor, Read};
use std::ops::Deref;
use std::os::unix::fs::FileExt;
use std::rc::Rc;
use std::time::{Duration, Instant};

use file_inside::Look;
use file_inside::check;
use file_work::inside::{Holds, Kind, NAMES_MAX, Name, Nothing, Preview};
use file_work::said::Group;

use crate::given::Given;
use names::Names;

mod ar;
mod cabinet;
mod cpio;
mod iso;
pub mod names;
mod packed;
mod rar;
mod rpm;
mod sevenz;
mod tar;
#[cfg(test)]
pub(crate) mod tests;
pub mod zip;

/// How long an archive without a table of its members is read through for a
/// preview, of which the members not yet reached are not listed.
const READING: Duration = Duration::from_millis(2500);

/// The most memory a decoder's window or dictionary may have, in bytes.
const WINDOW_MOST: u64 = 128 << 20;

/// How many bytes of a member are handed on at a time.
const PIECE: usize = 256 << 10;

/// The longest name or link target that is taken from an archive, in bytes.
const NAME_MOST: u64 = 64 << 10;

/// One thing in an archive.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Thing {
    /// Its name with its folders, as the archive has it: any bytes.
    pub path: Vec<u8>,
    /// Whether `path` is UTF-8 by the archive's own word.
    pub unicode: bool,
    /// What it is.
    pub what: What,
    /// What it says it has once unpacked; not to be believed.
    pub size: Option<u64>,
    /// When it was changed, in seconds since 1970.
    pub changed: Option<i64>,
    /// Its rights as Unix has them, where the archive says so.
    pub mode: Option<u32>,
    /// Whether it needs a password.
    pub locked: bool,
}

/// What a thing in an archive is.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum What {
    /// A file.
    #[default]
    File,
    /// A folder.
    Folder,
    /// A link, and where it leads.
    Link(Vec<u8>),
    /// A hard link: the path of an earlier thing that it is.
    Same(Vec<u8>),
    /// A file of its own that has what an earlier one has, and the path of
    /// that one.
    Copy(Vec<u8>),
    /// A device, a pipe or a socket.
    Special,
}

/// Why an archive, or a member of it, is not read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failed {
    /// It is broken or cut short.
    Damaged,
    /// It needs a password, and none was given.
    Locked,
    /// The password is not the one it was locked with.
    WrongPassword,
    /// What comes out is not what was packed: the password is wrong and the
    /// format has no better proof of it, or it is broken.
    Garbled,
    /// It takes more memory or time than is given to it.
    TooLarge,
    /// The file cannot be read.
    Unread,
    /// It uses a method that is not read here.
    Unknown,
}

impl std::fmt::Display for Failed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Failed::Damaged => "the archive is damaged",
            Failed::Locked => "a password is needed",
            Failed::WrongPassword => "the password is wrong",
            Failed::Garbled => "the password is wrong, or the archive is damaged",
            Failed::TooLarge => "too large to be read",
            Failed::Unread => "the file cannot be read",
            Failed::Unknown => "packed by a method that is not read",
        })
    }
}

impl std::error::Error for Failed {}

impl From<Failed> for io::Error {
    fn from(why: Failed) -> io::Error {
        io::Error::other(why)
    }
}

/// What an error of a decoder or of the file means. A [`Failed`] that was
/// passed through a [`Read`] comes out as it went in.
impl From<io::Error> for Failed {
    fn from(error: io::Error) -> Failed {
        if let Some(&why) = error.get_ref().and_then(|inner| inner.downcast_ref::<Failed>()) {
            return why;
        }
        match error.kind() {
            io::ErrorKind::OutOfMemory => Failed::TooLarge,
            io::ErrorKind::PermissionDenied => Failed::Unread,
            _ => Failed::Damaged,
        }
    }
}

impl From<Failed> for Nothing {
    fn from(why: Failed) -> Nothing {
        match why {
            Failed::Damaged => Nothing::Damaged,
            Failed::Locked | Failed::WrongPassword | Failed::Garbled => Nothing::Locked,
            Failed::TooLarge => Nothing::TooLarge,
            Failed::Unread => Nothing::Unread,
            Failed::Unknown => Nothing::Unknown,
        }
    }
}

/// The things of an archive. One is either listed or unpacked, not both.
pub trait Reader {
    /// The next thing. Where the format has a table nothing is unpacked.
    ///
    /// # Errors
    ///
    /// Why the archive cannot be read further.
    fn next(&mut self) -> Result<Option<Thing>, Failed>;

    /// Gives every thing to `sink`, in the order that they are unpacked in,
    /// with the bytes of the files it wants.
    ///
    /// # Errors
    ///
    /// Why the archive cannot be read further, or what `sink` said to end
    /// it.
    fn unpack(&mut self, sink: &mut dyn Sink) -> Result<(), Failed>;
}

/// Who an archive is unpacked for. What a method fails with ends it.
pub trait Sink {
    /// A thing. If it is a file and the answer is true, its bytes follow,
    /// and then [`end`](Sink::end).
    ///
    /// # Errors
    ///
    /// What ends the unpacking.
    fn thing(&mut self, thing: Thing) -> Result<bool, Failed>;

    /// More bytes of the thing.
    ///
    /// # Errors
    ///
    /// What ends the unpacking.
    fn bytes(&mut self, bytes: &[u8]) -> Result<(), Failed>;

    /// That was all of the thing, or why there is no more of it.
    ///
    /// # Errors
    ///
    /// What ends the unpacking.
    fn end(&mut self, how: Result<(), Failed>) -> Result<(), Failed>;
}

/// A reader that hands out bytes as it is asked for them.
trait Stream {
    /// The next thing, whatever was left unread of the last one.
    fn next(&mut self) -> Result<Option<Thing>, Failed>;

    /// More bytes of the thing `next` gave: 0 at its end, where its
    /// checksum was right if the format has one.
    fn read(&mut self, into: &mut [u8]) -> Result<usize, Failed>;
}

impl<S: Stream> Reader for S {
    fn next(&mut self) -> Result<Option<Thing>, Failed> {
        Stream::next(self)
    }

    fn unpack(&mut self, sink: &mut dyn Sink) -> Result<(), Failed> {
        let mut piece = vec![0; PIECE];
        while let Some(thing) = Stream::next(self)? {
            let is_file = thing.what == What::File;
            if sink.thing(thing)? && is_file {
                give(sink, &mut piece, |into| self.read(into))?;
            }
        }
        Ok(())
    }
}

/// Gives what `read` reads to `sink`, up to its end.
fn give(
    sink: &mut dyn Sink,
    piece: &mut [u8],
    mut read: impl FnMut(&mut [u8]) -> Result<usize, Failed>,
) -> Result<(), Failed> {
    loop {
        match read(piece) {
            Ok(0) => return sink.end(Ok(())),
            Ok(count) => sink.bytes(piece.get(..count).unwrap_or_default())?,
            Err(why) => return sink.end(Err(why)),
        }
    }
}

/// The bytes of a member of which there are none, and why.
struct Broken(Failed);

impl Read for Broken {
    fn read(&mut self, _into: &mut [u8]) -> io::Result<usize> {
        Err(self.0.into())
    }
}

/// Where a link leads, which is what `from` holds.
fn target(from: &mut dyn Read) -> Result<Vec<u8>, Failed> {
    let mut target = Vec::new();
    from.take(NAME_MOST + 1).read_to_end(&mut target)?;
    if target.len() as u64 > NAME_MOST { Err(Failed::Damaged) } else { Ok(target) }
}

/// The archive's file, and how much of it was read by its sections.
#[derive(Debug)]
pub(crate) struct Source {
    file: File,
    /// How many bytes that is.
    pub taken: Cell<u64>,
}

impl From<File> for Source {
    fn from(file: File) -> Source {
        Source { file, taken: Cell::new(0) }
    }
}

impl Deref for Source {
    type Target = File;

    fn deref(&self) -> &File {
        &self.file
    }
}

/// A stretch of the file, read where it is.
#[derive(Debug)]
struct Section {
    file: Rc<Source>,
    at: u64,
    left: u64,
}

impl Section {
    fn new(file: &Rc<Source>, at: u64, length: u64) -> Section {
        Section { file: Rc::clone(file), at, left: length }
    }
}

impl Read for Section {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        let most = usize::try_from(self.left).unwrap_or(usize::MAX).min(into.len());
        let Some(into) = into.get_mut(..most) else { return Ok(0) };
        let count = self.file.read_at(into, self.at)?;
        self.at = self.at.saturating_add(count as u64);
        self.file.taken.set(self.file.taken.get().saturating_add(count as u64));
        self.left = self.left.saturating_sub(count as u64);
        Ok(count)
    }
}

/// `length` bytes of the file from `at`, all of them.
fn bytes_at(file: &File, at: u64, length: usize) -> Result<Vec<u8>, Failed> {
    let mut bytes = vec![0; length];
    file.read_exact_at(&mut bytes, at)?;
    Ok(bytes)
}

/// A number of `N` bytes, the small one first, at `at` of `bytes`.
fn little<const N: usize>(bytes: &[u8], at: usize) -> Result<u64, Failed> {
    let part = at.checked_add(N).and_then(|end| bytes.get(at..end)).ok_or(Failed::Damaged)?;
    Ok(part.iter().rev().fold(0, |number, &byte| number << 8 | u64::from(byte)))
}

/// Reads until `into` is full or the stream ends, and says how far it got.
fn fill(from: &mut dyn Read, into: &mut [u8]) -> Result<usize, Failed> {
    let mut filled = 0;
    while let Some(rest) = into.get_mut(filled..).filter(|rest| !rest.is_empty()) {
        match from.read(rest) {
            Ok(0) => break,
            Ok(count) => filled += count,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(filled)
}

/// Passes over `length` bytes of a stream, which must have them.
fn pass(from: &mut dyn Read, length: u64) -> Result<(), Failed> {
    let passed = io::copy(&mut from.take(length), &mut io::sink())?;
    if passed == length { Ok(()) } else { Err(Failed::Damaged) }
}

/// Reads on to the end of a stream, where what it was packed with has the
/// checksum of all of it.
fn to_the_end(from: &mut dyn Read) -> Result<(), Failed> {
    io::copy(from, &mut io::sink())?;
    Ok(())
}

/// A stream that fails with [`Failed::TooLarge`] once its time is over.
struct Until<R> {
    inner: R,
    end: Instant,
}

impl<R: Read> Read for Until<R> {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        if Instant::now() > self.end {
            return Err(Failed::TooLarge.into());
        }
        self.inner.read(into)
    }
}

/// The formats.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Format {
    Zip,
    /// A tar file, or one packed stream that may hold one.
    Tar(Option<packed::Method>),
    Cpio,
    Ar,
    Rpm,
    Iso,
    SevenZ,
    Rar,
    Cab,
}

impl Format {
    /// Whether a table in it says what it has.
    #[must_use]
    pub fn has_table(self) -> bool {
        matches!(self, Format::Zip | Format::Iso | Format::SevenZ | Format::Rar | Format::Cab)
    }
}

/// The format of `given`, by its first bytes; none for what is no archive.
fn format(given: &mut Given) -> Option<Format> {
    let start = given.start.clone();
    let magic: &[(&[u8], Format)] = &[
        (b"PK\x03\x04", Format::Zip),
        (b"PK\x05\x06", Format::Zip),
        (b"7z\xbc\xaf\x27\x1c", Format::SevenZ),
        (b"Rar!\x1a\x07", Format::Rar),
        (b"MSCF\0\0\0\0", Format::Cab),
        (b"!<arch>\n", Format::Ar),
        (b"\xed\xab\xee\xdb", Format::Rpm),
        (b"070701", Format::Cpio),
        (b"070702", Format::Cpio),
        (b"070707", Format::Cpio),
    ];
    if let Some(&(_, format)) = magic.iter().find(|(magic, _)| start.starts_with(magic)) {
        return Some(format);
    }
    if let Some(method) = packed::Method::of(&start) {
        return Some(Format::Tar(Some(method)));
    }
    if tar::is_header(&start) {
        return Some(Format::Tar(None));
    }
    // LZMA has no magic bytes: its name says it.
    if given.ending() == "lzma" && start.first().is_some_and(|&byte| byte < 225) {
        return Some(Format::Tar(Some(packed::Method::Lzma)));
    }
    let file = Rc::new(Source::from(given.from_the_start().ok()?.try_clone().ok()?));
    if iso::is_one(&file) {
        return Some(Format::Iso);
    }
    // A program that unpacks itself has a ZIP file at its end.
    let is_program = [&b"MZ"[..], b"\x7fELF", b"#!"].iter().any(|magic| start.starts_with(magic));
    (is_program && zip::Zip::open(file, given.length).is_ok()).then_some(Format::Zip)
}

/// Whether the file is an archive, though maybe a broken one.
#[must_use]
pub fn is_one(given: &mut Given) -> bool {
    format(given).is_some()
}

/// The readers of the archive in `given`, locked members opened with
/// `password`.
///
/// # Errors
///
/// Why it cannot be read.
pub(crate) fn open(mut given: Given, password: Option<&str>) -> Result<Opened, Failed> {
    let format = format(&mut given).ok_or(Failed::Unknown)?;
    reader(given, format, password, None)
}

/// An archive that is open.
pub(crate) struct Opened {
    /// The reader of its things.
    pub reader: Box<dyn Reader>,
    /// The file it is read from.
    pub source: Rc<Source>,
    /// Its format.
    pub format: Format,
}

/// As [`open`]; a stream that is read through ends at `end`.
fn reader(
    mut given: Given,
    format: Format,
    password: Option<&str>,
    end: Option<Instant>,
) -> Result<Opened, Failed> {
    let file = given.from_the_start().ok().and_then(|file| file.try_clone().ok());
    let file = Rc::new(Source::from(file.ok_or(Failed::Unread)?));
    let source = Rc::clone(&file);
    let length = given.length;
    let whole = Section::new(&file, 0, length);
    let limited = move |stream: Box<dyn Read>| -> Box<dyn Read> {
        match end {
            Some(end) => Box::new(Until { inner: stream, end }),
            None => stream,
        }
    };
    let reader: Box<dyn Reader> = match format {
        Format::Zip => Box::new(zip::Members::new(zip::Zip::open(file, length)?, password)),
        Format::Tar(None) => Box::new(tar::Tar::new(limited(Box::new(whole)))),
        Format::Tar(Some(method)) => {
            let mut stream = limited(method.unpack(Box::new(whole))?);
            let mut start = vec![0; 512];
            let count = fill(&mut stream, &mut start)?;
            start.truncate(count);
            // One with nothing in it begins with its end, as many a file may.
            let is_empty = start.len() == 512 && start.iter().all(|&byte| byte == 0);
            let is_tar = tar::is_header(&start)
                || is_empty && method.held(&given.name).to_ascii_lowercase().ends_with(".tar");
            let stream: Box<dyn Read> = Box::new(Cursor::new(start).chain(stream));
            if is_tar {
                Box::new(tar::Tar::new(stream))
            } else {
                Box::new(packed::Alone::new(&given.name, &given.start, method, stream))
            }
        }
        Format::Cpio => Box::new(cpio::Cpio::new(limited(Box::new(whole)))),
        Format::Ar => ar::open(&file, length, end)?,
        Format::Rpm => Box::new(cpio::Cpio::new(limited(rpm::payload(&file, length)?))),
        Format::Iso => Box::new(iso::Iso::open(file, length)?),
        Format::SevenZ => Box::new(sevenz::SevenZ::open(whole, password)?),
        Format::Rar => Box::new(rar::Rar::open(whole, password)?),
        Format::Cab => Box::new(cabinet::Cabinet::open(&file, length)?),
    };
    Ok(Opened { reader, source, format })
}

/// A thing as a preview lists it; none for one whose name cannot be shown.
fn name(thing: Thing, names: Names) -> Option<Name> {
    let mut path = names.read(thing.path, thing.unicode);
    while path.len() > 1 && path.ends_with('/') {
        path.pop();
    }
    let kind = match thing.what {
        What::File | What::Same(_) | What::Copy(_) => Kind::File,
        What::Folder => Kind::Folder,
        What::Link(_) => Kind::Link,
        What::Special => Kind::Special,
    };
    let size = thing.size.filter(|_| kind == Kind::File);
    let name = Name { path, kind, size, changed: thing.changed };
    check::names(&Group { rows: vec![name.clone()], more: false }, 0).then_some(name)
}

/// What the archive holds: the names of its things and how much they are.
///
/// # Errors
///
/// Why there is nothing.
pub fn preview(given: Given) -> Result<Look, Nothing> {
    preview_within(given, READING)
}

/// As [`preview`], reading through for `reading` at the most.
fn preview_within(mut given: Given, reading: Duration) -> Result<Look, Nothing> {
    let format = format(&mut given).ok_or(Nothing::Unknown)?;
    let end = Instant::now() + reading;
    let mut reader = reader(given, format, None, Some(end))?.reader;
    let in_names = Names::of(None, format == Format::Zip);
    let mut holds = Holds::default();
    let mut names = Vec::new();
    loop {
        let thing = match reader.next() {
            Ok(Some(thing)) => thing,
            Ok(None) => break,
            // Of a broken or a long one, what was reached is listed.
            Err(why) if holds.things > 0 || why == Failed::TooLarge => {
                holds.more = true;
                break;
            }
            Err(why) => return Err(why.into()),
        };
        holds.things += 1;
        holds.bytes = holds.bytes.saturating_add(thing.size.unwrap_or(0));
        holds.locked |= thing.locked;
        if names.len() < NAMES_MAX {
            names.extend(name(thing, in_names));
        }
    }
    let preview = Preview { holds: Some(holds), ..Preview::default() };
    Ok(Look { preview, pixels: Vec::new(), names })
}
