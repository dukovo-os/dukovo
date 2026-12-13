// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Checkpoint records (ADR 0952): what the kernel writes for a process, a
//! thread, an open file, a System V object or a connection when a
//! container is checkpointed, and reads back when it is restored.
//!
//! A record is a header, as radix-checkpoint(2)'s `RecordHeader` gives it
//! (magic, version, kind, length), then entries, each a tag, a length and
//! that many bytes, padded with zeros to 8. Numbers are little-endian. A
//! tag names one field of one kind of record ([`tags`]); a reader refuses
//! a tag it does not know, so that a field a later kernel writes is never
//! dropped without a word. A record is at most `RECORD_MAX` bytes; bulk
//! data (a pipe's bytes, a page) goes beside it, in a file.
//!
//! Hull keeps records in its image and hands them back, so the reader
//! takes any bytes: each length is checked against what is left before it
//! is used, and padding must be zero, so that one record has one form.
//! The fuzz target `checkpoint_record` feeds it random bytes.
//!
//! [`process`], [`thread`], [`file`], [`ipc`] and [`socket`] read a whole
//! record of their kind into its values, each checked on its own as
//! [`check`] says; what a value is checked against in the live system (a
//! process's limits, its user map, the processor) the kernel checks as it
//! applies them.

#![no_std]
#![forbid(unsafe_code)]
#![feature(vec_push_within_capacity)]
// Kani's own, older nightly has the allocator API unstable still.
#![cfg_attr(kani, feature(allocator_api))]

extern crate alloc;

pub mod check;
pub mod file;
pub mod ipc;
pub mod memory;
pub mod process;
#[cfg(kani)]
mod proofs;
pub mod socket;
pub mod tags;
pub mod thread;

use radix_abi::checkpoint::{RECORD_MAGIC, RECORD_MAX, RECORD_VERSION, RecordHeader, RecordKind};
use radix_posix::signal::Info;

/// The size of a record's header.
pub const HEADER: usize = RecordHeader::SIZE;

/// The size of an entry's tag and length.
pub const ENTRY: usize = 8;

/// The most a record may be.
pub const MAX: usize = RECORD_MAX as usize;

/// Why bytes are not a record, or a record not the one asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecordError {
    /// Fewer bytes than a header, or than the header's length says.
    Truncated,
    /// Not a checkpoint record.
    Magic,
    /// A version this code does not read.
    Version,
    /// Another kind of record than the one asked for, or none known.
    Kind,
    /// A length that is not a multiple of 8, or past [`MAX`].
    Length,
    /// An entry that runs past the record's end.
    Entry,
    /// Padding that is not zero.
    Padding,
    /// A tag no field of the record's kind has.
    Tag(u32),
    /// A field whose value has the wrong size for it.
    Size(u32),
    /// More than fits in the writer's buffer, or past [`MAX`].
    Full,
    /// A second entry of a field that appears once.
    Twice(u32),
    /// No entry of a field a record of its kind needs.
    Missing(u32),
    /// A field whose value a restore refuses ([`check`]).
    Invalid(u32),
}

impl RecordError {
    /// The tag of the field that is wrong, 0 for the record as a whole:
    /// what the kernel's invalid_argument carries, so that a keeper can
    /// name the field.
    pub fn tag(self) -> u32 {
        match self {
            RecordError::Tag(tag)
            | RecordError::Size(tag)
            | RecordError::Twice(tag)
            | RecordError::Missing(tag)
            | RecordError::Invalid(tag) => tag,
            RecordError::Truncated
            | RecordError::Magic
            | RecordError::Version
            | RecordError::Kind
            | RecordError::Length
            | RecordError::Entry
            | RecordError::Padding
            | RecordError::Full => 0,
        }
    }
}

/// Rounds `len` up to a multiple of 8.
const fn padded(len: usize) -> usize {
    len.next_multiple_of(8)
}

/// Writes a record into a buffer, field by field. A field that does not
/// fit marks the writer full, and [`Writer::finish`] then fails, so the
/// caller checks once.
pub struct Writer<'a> {
    buf: &'a mut [u8],
    len: usize,
    full: bool,
}

impl<'a> Writer<'a> {
    /// Starts a record of `kind` at the start of `buf`.
    pub fn new(buf: &'a mut [u8], kind: RecordKind) -> Self {
        let mut writer = Writer { buf, len: 0, full: false };
        let mut header = [0u8; HEADER];
        header[RecordHeader::OFFSET_MAGIC..][..4].copy_from_slice(&RECORD_MAGIC.to_le_bytes());
        header[RecordHeader::OFFSET_VERSION..][..4].copy_from_slice(&RECORD_VERSION.to_le_bytes());
        header[RecordHeader::OFFSET_KIND..][..4].copy_from_slice(&kind.raw().to_le_bytes());
        writer.put(&header);
        writer
    }

    /// Appends `bytes` and zeros to the next multiple of 8.
    fn put(&mut self, bytes: &[u8]) {
        let end = self.len + padded(bytes.len());
        if self.full || end > self.buf.len().min(MAX) {
            self.full = true;
            return;
        }
        self.buf[self.len..][..bytes.len()].copy_from_slice(bytes);
        self.buf[self.len + bytes.len()..end].fill(0);
        self.len = end;
    }

    /// Appends the field `tag` with `value`.
    pub fn bytes(&mut self, tag: u32, value: &[u8]) {
        let Ok(len) = u32::try_from(value.len()) else {
            self.full = true;
            return;
        };
        let mut head = [0u8; ENTRY];
        head[..4].copy_from_slice(&tag.to_le_bytes());
        head[4..].copy_from_slice(&len.to_le_bytes());
        // Both parts or neither: a head is 8 bytes, so it never pads.
        if self.len + ENTRY + padded(value.len()) > self.buf.len().min(MAX) {
            self.full = true;
            return;
        }
        self.put(&head);
        self.put(value);
    }

    /// Appends the field `tag` with a 32-bit number.
    pub fn u32(&mut self, tag: u32, value: u32) {
        self.bytes(tag, &value.to_le_bytes());
    }

    /// Appends the field `tag` with a 64-bit number.
    pub fn u64(&mut self, tag: u32, value: u64) {
        self.bytes(tag, &value.to_le_bytes());
    }

    /// Appends the field `tag` with 64-bit numbers, each little-endian.
    pub fn words(&mut self, tag: u32, values: &[u64]) {
        let len = values.len() * 8;
        if len > u32::MAX as usize || self.len + ENTRY + len > self.buf.len().min(MAX) {
            self.full = true;
            return;
        }
        let mut head = [0u8; ENTRY];
        head[..4].copy_from_slice(&tag.to_le_bytes());
        // Checked above.
        head[4..].copy_from_slice(&(len as u32).to_le_bytes());
        self.put(&head);
        for value in values {
            self.put(&value.to_le_bytes());
        }
    }

    /// Appends the field `tag` with `count` 64-bit numbers taken from
    /// `values`, each little-endian: for a field too big to gather on the
    /// stack first. Fewer or more than `count` marks the writer full, so
    /// that a wrong length never reaches a record.
    pub fn word_iter(&mut self, tag: u32, count: usize, values: impl Iterator<Item = u64>) {
        self.parts(tag, count * 8, values.map(u64::to_le_bytes));
    }

    /// Appends the field `tag`, `len` bytes long, from `parts` in order:
    /// for a value kept in pieces. Parts that are not `len` bytes in all
    /// mark the writer full.
    pub fn parts<P: AsRef<[u8]>>(&mut self, tag: u32, len: usize, parts: impl Iterator<Item = P>) {
        let room = padded(len);
        let Ok(len32) = u32::try_from(len) else {
            self.full = true;
            return;
        };
        if self.full || self.len + ENTRY + room > self.buf.len().min(MAX) {
            self.full = true;
            return;
        }
        let start = self.len;
        let mut head = [0u8; ENTRY];
        head[..4].copy_from_slice(&tag.to_le_bytes());
        head[4..].copy_from_slice(&len32.to_le_bytes());
        self.buf[start..start + ENTRY].copy_from_slice(&head);
        let value = &mut self.buf[start + ENTRY..start + ENTRY + room];
        let mut at = 0usize;
        for part in parts {
            let part = part.as_ref();
            let Some(end) = at.checked_add(part.len()).filter(|&end| end <= len) else {
                self.full = true;
                return;
            };
            value[at..end].copy_from_slice(part);
            at = end;
        }
        if at != len {
            self.full = true;
            return;
        }
        value[len..].fill(0);
        self.len = start + ENTRY + room;
    }

    /// Ends the record: writes its length into the header and gives it.
    ///
    /// # Errors
    ///
    /// [`RecordError::Full`] if a field did not fit.
    pub fn finish(self) -> Result<usize, RecordError> {
        if self.full {
            return Err(RecordError::Full);
        }
        // At most MAX, which fits.
        let len = self.len as u32;
        self.buf[RecordHeader::OFFSET_LENGTH..][..4].copy_from_slice(&len.to_le_bytes());
        Ok(self.len)
    }
}

/// The little-endian `u32` at `at` in `bytes`, which holds it.
fn u32_at(bytes: &[u8], at: usize) -> u32 {
    let mut word = [0u8; 4];
    word.copy_from_slice(&bytes[at..at + 4]);
    u32::from_le_bytes(word)
}

/// The kind and length a record's header says, checked: the bytes hold
/// at least that many.
///
/// # Errors
///
/// What makes `bytes` no record of this version.
pub fn header(bytes: &[u8]) -> Result<(RecordKind, usize), RecordError> {
    if bytes.len() < HEADER {
        return Err(RecordError::Truncated);
    }
    if u32_at(bytes, RecordHeader::OFFSET_MAGIC) != RECORD_MAGIC {
        return Err(RecordError::Magic);
    }
    if u32_at(bytes, RecordHeader::OFFSET_VERSION) != RECORD_VERSION {
        return Err(RecordError::Version);
    }
    let kind =
        RecordKind::from_raw(u32_at(bytes, RecordHeader::OFFSET_KIND)).ok_or(RecordError::Kind)?;
    let len = u32_at(bytes, RecordHeader::OFFSET_LENGTH) as usize;
    if !(HEADER..=MAX).contains(&len) || !len.is_multiple_of(8) {
        return Err(RecordError::Length);
    }
    if len > bytes.len() {
        return Err(RecordError::Truncated);
    }
    Ok((kind, len))
}

/// Reads the record of `kind` at the start of `bytes`: its entries, in
/// order, each checked as it is reached.
///
/// # Errors
///
/// As [`header`], and [`RecordError::Kind`] for another kind.
pub fn read(bytes: &[u8], kind: RecordKind) -> Result<Reader<'_>, RecordError> {
    let (found, len) = header(bytes)?;
    if found != kind {
        return Err(RecordError::Kind);
    }
    Ok(Reader { rest: &bytes[HEADER..len], kind })
}

/// Reads the record of `kind` at the start of `bytes` and gives `each`
/// its fields in order, refusing a second entry of a field that appears
/// once ([`tags::repeats`]).
///
/// # Errors
///
/// As [`read`] and its entries, [`RecordError::Twice`], and what `each`
/// fails with.
pub fn each_field<'a>(
    bytes: &'a [u8],
    kind: RecordKind,
    mut each: impl FnMut(Field<'a>) -> Result<(), RecordError>,
) -> Result<(), RecordError> {
    // Every tag is below 64 (`tags`).
    let mut seen = 0u64;
    for field in read(bytes, kind)? {
        let field = field?;
        if !tags::repeats(kind, field.tag) {
            let bit = 1u64 << (field.tag % 64);
            if seen & bit != 0 {
                return Err(RecordError::Twice(field.tag));
            }
            seen |= bit;
        }
        each(field)?;
    }
    Ok(())
}

/// The entries of a record ([`read`]).
pub struct Reader<'a> {
    rest: &'a [u8],
    kind: RecordKind,
}

impl<'a> Iterator for Reader<'a> {
    type Item = Result<Field<'a>, RecordError>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.rest.is_empty() {
            return None;
        }
        let entry = self.entry();
        if entry.is_err() {
            // Nothing past a bad entry is read.
            self.rest = &[];
        }
        Some(entry)
    }
}

impl<'a> Reader<'a> {
    /// The next entry, which there is.
    fn entry(&mut self) -> Result<Field<'a>, RecordError> {
        // The record's length is a multiple of 8, and so is each entry.
        let tag = u32_at(self.rest, 0);
        let len = u32_at(self.rest, 4) as usize;
        let room = padded(len);
        if room > self.rest.len() - ENTRY {
            return Err(RecordError::Entry);
        }
        let (value, padding) = self.rest[ENTRY..ENTRY + room].split_at(len);
        if padding.iter().any(|&byte| byte != 0) {
            return Err(RecordError::Padding);
        }
        if !tags::known(self.kind, tag) {
            return Err(RecordError::Tag(tag));
        }
        self.rest = &self.rest[ENTRY + room..];
        Ok(Field { tag, value })
    }
}

/// One field of a record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Field<'a> {
    /// Which field ([`tags`]).
    pub tag: u32,
    /// Its bytes.
    pub value: &'a [u8],
}

impl Field<'_> {
    /// Its value as a 32-bit number.
    ///
    /// # Errors
    ///
    /// [`RecordError::Size`] if it is not 4 bytes.
    pub fn u32(&self) -> Result<u32, RecordError> {
        let bytes: [u8; 4] = self.value.try_into().map_err(|_| RecordError::Size(self.tag))?;
        Ok(u32::from_le_bytes(bytes))
    }

    /// Its value as a 64-bit number.
    ///
    /// # Errors
    ///
    /// [`RecordError::Size`] if it is not 8 bytes.
    pub fn u64(&self) -> Result<u64, RecordError> {
        let bytes: [u8; 8] = self.value.try_into().map_err(|_| RecordError::Size(self.tag))?;
        Ok(u64::from_le_bytes(bytes))
    }

    /// Its value as `N` 64-bit numbers.
    ///
    /// # Errors
    ///
    /// [`RecordError::Size`] if it is not `8 * N` bytes.
    pub fn words<const N: usize>(&self) -> Result<[u64; N], RecordError> {
        if self.value.len() != N * 8 {
            return Err(RecordError::Size(self.tag));
        }
        let mut words = [0u64; N];
        for (word, bytes) in words.iter_mut().zip(self.value.as_chunks::<8>().0) {
            *word = u64::from_le_bytes(*bytes);
        }
        Ok(words)
    }

    /// Its value as a 64-bit number that says yes (1) or no (0).
    ///
    /// # Errors
    ///
    /// [`RecordError::Size`] if it is not 8 bytes, [`RecordError::Invalid`]
    /// if it is neither.
    pub fn yes_or_no(&self) -> Result<bool, RecordError> {
        match self.u64()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(RecordError::Invalid(self.tag)),
        }
    }

    /// Its value as 64-bit numbers, as many as it holds.
    ///
    /// # Errors
    ///
    /// [`RecordError::Size`] if its size is not a multiple of 8.
    pub fn word_list(&self) -> Result<impl Iterator<Item = u64> + '_, RecordError> {
        let (words, rest) = self.value.as_chunks::<8>();
        if !rest.is_empty() {
            return Err(RecordError::Size(self.tag));
        }
        Ok(words.iter().map(|bytes| u64::from_le_bytes(*bytes)))
    }
}

/// A signal pending for a process or a thread, with what it carries: a
/// [`tags::process::PENDING`] or [`tags::thread::PENDING`] entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Signal {
    /// Its number.
    pub number: u32,
    /// What it carries.
    pub info: Info,
}

impl Signal {
    /// Writes it as an entry of `tag`.
    pub fn write(&self, writer: &mut Writer<'_>, tag: u32) {
        let Signal { number, info: Info { code, errno, pid, status } } = *self;
        writer.words(
            tag,
            &[u64::from(number), i64::from(code) as u64, i64::from(errno) as u64, pid, status],
        );
    }

    /// The signal an entry holds, checked as [`check::pending`] says.
    ///
    /// # Errors
    ///
    /// [`RecordError::Size`] for an entry of another size, and
    /// [`RecordError::Invalid`] for a value no signal carries.
    pub fn read(field: &Field<'_>) -> Result<Signal, RecordError> {
        let [number, code, errno, pid, status] = field.words::<5>()?;
        if !check::pending(number, code, errno) {
            return Err(RecordError::Invalid(field.tag));
        }
        // Checked above: each fits.
        let info = Info { code: code as i64 as i32, errno: errno as i64 as i32, pid, status };
        Ok(Signal { number: number as u32, info })
    }
}

#[cfg(test)]
mod tests;
