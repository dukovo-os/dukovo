// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! ZIP files (PKWARE's APPNOTE.TXT), from the table at their end. It serves
//! the listing and unpacking of archives, and office documents and books,
//! which are ZIP files.
//!
//! Members that share bytes of the file are how a small file unpacks to a
//! vast one, so they make the archive damaged.

use std::fs::File;
use std::io::{self, Read};
use std::rc::Rc;

use aes::cipher::{KeyIvInit, StreamCipher};
use file_work::archive::{ZIP_MEMBERS_MOST, ZIP_NAMES_MOST};
use hmac::{KeyInit, Mac};
use sysapi::time::Civil;

use super::{
    Broken, Failed, Section, Source, Stream, Thing, WINDOW_MOST, What, bytes_at, fill, little,
    packed, target,
};

/// How much of the table is read at a time.
const PIECE: u64 = 1 << 20;

/// What one line of the table has at the most: its fixed part, its name,
/// its extra fields and its comment.
const LINE_MOST: usize = CENTRAL + 3 * 0xffff;

/// The length of the record that ends the file, without its comment, and of
/// the headers in the table and before a member.
const END: usize = 22;
const CENTRAL: usize = 46;
const LOCAL: u64 = 30;

/// The method number that says AES, with the real one in an extra field.
const AES: u16 = 99;

/// One member, as the table says it.
#[derive(Clone, Debug, Default)]
pub struct Entry {
    /// Its name with its folders.
    pub path: Vec<u8>,
    /// Whether the name is UTF-8 by the file's own word.
    pub unicode: bool,
    /// What it has once unpacked.
    pub size: u64,
    /// When it was changed, in seconds since 1970.
    pub changed: Option<i64>,
    /// Its mode as Unix has it, 0 where it was not packed on Unix.
    pub mode: u32,
    /// Whether it needs a password.
    pub locked: bool,
    method: u16,
    flags: u16,
    crc: u32,
    packed: u64,
    /// Where its header is, and where the next member or the table begins.
    at: u64,
    end: u64,
    /// AES's strength (1, 2 or 3) and whether the checksum is left out.
    aes: Option<(u8, bool)>,
    /// The time of day as DOS has it, whose first byte proves a password
    /// where the checksum comes after the bytes.
    time: u16,
}

/// A ZIP file and its table.
#[derive(Debug)]
pub struct Zip {
    file: Rc<Source>,
    entries: Vec<Entry>,
}

/// The date and time of DOS as seconds since 1970. They are what a clock on
/// the wall showed; the file does not say where, so it is read as one here.
pub(super) fn dos(date: u64, time: u64) -> Option<i64> {
    let part = |of: u64, from: u32, most: u64| (of >> from & most) as u32;
    let (month, day) = (part(date, 5, 15), part(date, 0, 31));
    if !(1..=12).contains(&month) || day == 0 {
        return None;
    }
    let civil = Civil {
        year: 1980 + i64::from(part(date, 9, 127)),
        month,
        day,
        hour: part(time, 11, 31),
        minute: part(time, 5, 63),
        second: part(time, 0, 31) * 2,
        weekday: 0,
        yearday: 0,
    };
    sysapi::time::from_local(&civil).ok().map(|(seconds, _)| seconds)
}

/// Where the table of the members is.
struct Table {
    start: u64,
    size: u64,
    /// How many members the file says it has, and whether that is only the
    /// low 16 bits of the number, as some programs write it.
    count: u64,
    is_short: bool,
    /// How many bytes stand before the ZIP file.
    before: u64,
}

/// The record at the end of the file: where it is and its bytes.
fn end_record(file: &File, length: u64) -> Result<(u64, Vec<u8>), Failed> {
    // A comment of 64 KiB at the most follows it.
    let reach = length.min((END + 0xffff) as u64);
    let from = length - reach;
    let tail = bytes_at(file, from, usize::try_from(reach).map_err(|_| Failed::Damaged)?)?;
    let last = tail.len().checked_sub(END).ok_or(Failed::Damaged)?;
    let is_end = |&at: &usize| {
        let comment = little::<2>(&tail, at + 20).ok();
        tail.get(at..at + 4) == Some(b"PK\x05\x06")
            && comment == Some((tail.len() - at - END) as u64)
    };
    let at = (0..=last).rev().find(is_end).ok_or(Failed::Damaged)?;
    Ok((from + at as u64, tail.get(at..).unwrap_or_default().to_vec()))
}

fn table(file: &File, length: u64) -> Result<Table, Failed> {
    let (end_at, end) = end_record(file, length)?;
    let mut count = little::<2>(&end, 10)?;
    let mut size = little::<4>(&end, 12)?;
    let mut offset = little::<4>(&end, 16)?;
    let (mut table_end, mut is_short) = (end_at, true);
    // ZIP64's record stands before the old one, with a pointer between.
    let locator = end_at.checked_sub(20).map(|at| bytes_at(file, at, 20)).transpose()?;
    if let Some(locator) = locator.filter(|locator| locator.starts_with(b"PK\x06\x07")) {
        let said = little::<8>(&locator, 8)?;
        // Bytes before the file move it: then it ends at the locator.
        let at = [said, (end_at - 20).saturating_sub(56)]
            .into_iter()
            .find(|&at| bytes_at(file, at, 4).is_ok_and(|magic| magic == b"PK\x06\x06"));
        let at = at.ok_or(Failed::Damaged)?;
        let record = bytes_at(file, at, 56)?;
        count = little::<8>(&record, 32)?;
        size = little::<8>(&record, 40)?;
        offset = little::<8>(&record, 48)?;
        (table_end, is_short) = (at, false);
    } else if [count, size, offset].contains(&0xffff_ffff) {
        return Err(Failed::Damaged);
    }
    if count > ZIP_MEMBERS_MOST {
        return Err(Failed::TooLarge);
    }
    let start = table_end.checked_sub(size).ok_or(Failed::Damaged)?;
    let before = start.checked_sub(offset).ok_or(Failed::Damaged)?;
    Ok(Table { start, size, count, is_short, before })
}

impl Entry {
    /// The member whose header begins `bytes`, and that header's length.
    fn read(bytes: &[u8]) -> Result<(Entry, usize), Failed> {
        if !bytes.starts_with(b"PK\x01\x02") {
            return Err(Failed::Damaged);
        }
        let two = |at| little::<2>(bytes, at).map(|number| number as u16);
        let four = |at| little::<4>(bytes, at);
        let (name, extra, comment) =
            (usize::from(two(28)?), usize::from(two(30)?), usize::from(two(32)?));
        let path = bytes.get(CENTRAL..CENTRAL + name).ok_or(Failed::Damaged)?.to_vec();
        let extra_at = CENTRAL + name;
        let extra_bytes = bytes.get(extra_at..extra_at + extra).ok_or(Failed::Damaged)?;
        let flags = two(8)?;
        let is_unix = bytes.get(5) == Some(&3);
        let mut entry = Entry {
            unicode: flags & 0x800 != 0,
            size: four(24)?,
            changed: dos(little::<2>(bytes, 14)?, little::<2>(bytes, 12)?),
            mode: if is_unix { (four(38)? >> 16) as u32 } else { 0 },
            locked: flags & 1 != 0,
            method: two(10)?,
            flags,
            crc: four(16)? as u32,
            packed: four(20)?,
            at: four(42)?,
            end: 0,
            aes: None,
            time: two(12)?,
            path,
        };
        entry.extras(extra_bytes)?;
        // Some programs for Windows write their own separators.
        if !is_unix && !entry.path.contains(&b'/') {
            entry.path.iter_mut().filter(|byte| **byte == b'\\').for_each(|byte| *byte = b'/');
        }
        Ok((entry, extra_at + extra + comment))
    }

    /// Takes what the extra fields say: ZIP64's numbers, Unix's time,
    /// Info-ZIP's name in Unicode and WinZip's AES.
    fn extras(&mut self, mut extra: &[u8]) -> Result<(), Failed> {
        while extra.len() >= 4 {
            let (id, length) = (little::<2>(extra, 0)?, little::<2>(extra, 2)? as usize);
            let field = extra.get(4..4 + length).ok_or(Failed::Damaged)?;
            extra = extra.get(4 + length..).unwrap_or_default();
            match id {
                // Each number that is too large for the table, in order.
                1 => {
                    let mut at = 0;
                    for number in [&mut self.size, &mut self.packed, &mut self.at] {
                        if *number == 0xffff_ffff {
                            *number = little::<8>(field, at)?;
                            at += 8;
                        }
                    }
                }
                0x5455 if field.first().is_some_and(|flags| flags & 1 != 0) => {
                    let time = little::<4>(field, 1)? as u32;
                    self.changed = Some(time.cast_signed().into());
                }
                // The name, if it still belongs to the one in the table.
                0x7075 if field.first() == Some(&1) => {
                    let name = field.get(5..).ok_or(Failed::Damaged)?;
                    if little::<4>(field, 1)? == u64::from(crc32fast::hash(&self.path))
                        && str::from_utf8(name).is_ok()
                    {
                        self.path = name.to_vec();
                        self.unicode = true;
                    }
                }
                0x9901 => {
                    let version = little::<2>(field, 0)?;
                    let strength = *field.get(4).ok_or(Failed::Damaged)?;
                    if self.method == AES {
                        self.method = little::<2>(field, 5)? as u16;
                        self.aes = Some((strength, version == 2));
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }
}

/// The members that the table of `size` bytes at `start` names, of which the
/// file says that there are `count`. It is read in pieces, so that the
/// memory holds no more than the members themselves.
fn lines(
    file: &File,
    start: u64,
    size: u64,
    count: u64,
    before: u64,
) -> Result<Vec<Entry>, Failed> {
    let fits = usize::try_from((size / CENTRAL as u64).min(count)).map_err(|_| Failed::TooLarge)?;
    let mut entries = Vec::with_capacity(fits);
    let (mut piece, mut taken) = (Vec::new(), 0);
    let (mut next, end) = (start, start + size);
    let mut names = 0;
    loop {
        if piece.len() - taken < LINE_MOST && next < end {
            piece.drain(..taken);
            taken = 0;
            let more = (end - next).min(PIECE);
            piece.extend(bytes_at(file, next, more as usize)?);
            next += more;
        }
        let rest = piece.get(taken..).unwrap_or_default();
        // A signature of the table may follow the members.
        if rest.is_empty() || rest.starts_with(b"PK\x05\x05") {
            return Ok(entries);
        }
        let (mut entry, length) = Entry::read(rest)?;
        names += entry.path.len() as u64;
        if entries.len() as u64 == ZIP_MEMBERS_MOST || names > ZIP_NAMES_MOST {
            return Err(Failed::TooLarge);
        }
        if length > rest.len() {
            return Err(Failed::Damaged);
        }
        taken += length;
        entry.at = entry.at.checked_add(before).ok_or(Failed::Damaged)?;
        entries.push(entry);
    }
}

impl Zip {
    /// Reads the table of the ZIP file `file` of `length` bytes.
    ///
    /// # Errors
    ///
    /// Why it cannot be read.
    pub(crate) fn open(file: Rc<Source>, length: u64) -> Result<Zip, Failed> {
        let Table { start, size, count, is_short, before } = table(&file, length)?;
        let mut entries = lines(&file, start, size, count, before)?;
        let differs = entries.len() as u64 ^ count;
        if differs & if is_short { 0xffff } else { u64::MAX } != 0 {
            return Err(Failed::Damaged);
        }
        // Each member ends before the next one in the file begins.
        let mut order: Vec<usize> = (0..entries.len()).collect();
        order.sort_by_key(|&index| entries.get(index).map(|entry| entry.at));
        let mut next = start;
        for &index in order.iter().rev() {
            let entry = entries.get_mut(index).ok_or(Failed::Damaged)?;
            entry.end = next;
            let least = entry.at.checked_add(LOCAL).and_then(|at| at.checked_add(entry.packed));
            if least.is_none_or(|least| least > next) {
                return Err(Failed::Damaged);
            }
            next = entry.at;
        }
        Ok(Zip { file, entries })
    }

    /// Opens a ZIP file that is at hand as a file.
    ///
    /// # Errors
    ///
    /// As [`Zip::open`].
    pub fn of(file: File, length: u64) -> Result<Zip, Failed> {
        Zip::open(Rc::new(Source::from(file)), length)
    }

    /// Its members, in the table's order.
    #[must_use]
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// Where the member called `path` is in [`Zip::entries`].
    #[must_use]
    pub fn find(&self, path: &str) -> Option<usize> {
        self.entries.iter().position(|entry| entry.path == path.as_bytes())
    }

    /// The bytes of a member, checked as they are read: no more than the
    /// table says, and at their end its checksum.
    ///
    /// # Errors
    ///
    /// Why it cannot be unpacked.
    pub fn member(&self, index: usize, password: Option<&str>) -> Result<Box<dyn Read>, Failed> {
        let entry = self.entries.get(index).ok_or(Failed::Damaged)?;
        let header = bytes_at(&self.file, entry.at, LOCAL as usize)?;
        if !header.starts_with(b"PK\x03\x04") {
            return Err(Failed::Damaged);
        }
        let names = little::<2>(&header, 26)? + little::<2>(&header, 28)?;
        let at = entry.at.checked_add(LOCAL + names).ok_or(Failed::Damaged)?;
        if at.checked_add(entry.packed).is_none_or(|end| end > entry.end) {
            return Err(Failed::Damaged);
        }
        let stored = Section::new(&self.file, at, entry.packed);
        let plain: Box<dyn Read> = match (entry.locked, entry.aes) {
            (false, _) => Box::new(stored),
            // Strong encryption, which only PKWARE's own programs write.
            (true, _) if entry.flags & 0x40 != 0 => return Err(Failed::Unknown),
            (true, Some((strength, _))) => {
                unlock_aes(stored, strength, password.ok_or(Failed::Locked)?)?
            }
            (true, None) => {
                let proof =
                    if entry.flags & 8 == 0 { entry.crc >> 24 } else { u32::from(entry.time) >> 8 };
                let password = password.ok_or(Failed::Locked)?;
                Box::new(Traditional::new(stored, password, proof as u8)?)
            }
        };
        let inner = unpack(entry.method, plain, entry.size)?;
        let checked = entry.aes.is_none_or(|(_, without_crc)| !without_crc);
        let crc = checked.then(|| (crc32fast::Hasher::new(), entry.crc));
        // A wrong password passes the proof of one byte now and then.
        let is_guessed = entry.locked && entry.aes.is_none();
        Ok(Box::new(Checked { inner, left: entry.size, crc, is_guessed }))
    }

    /// All of a member of no more than `most` bytes.
    ///
    /// # Errors
    ///
    /// Why it cannot be had.
    pub fn read_whole(&self, index: usize, most: u64) -> Result<Vec<u8>, Failed> {
        let entry = self.entries.get(index).ok_or(Failed::Damaged)?;
        if entry.size > most {
            return Err(Failed::TooLarge);
        }
        let mut bytes = Vec::new();
        self.member(index, None)?.read_to_end(&mut bytes)?;
        Ok(bytes)
    }
}

/// The unpacked bytes of a member that was packed by `method`.
fn unpack(method: u16, from: Box<dyn Read>, size: u64) -> Result<Box<dyn Read>, Failed> {
    Ok(match method {
        0 => from,
        8 => Box::new(flate2::read::DeflateDecoder::new(from)),
        9 => Box::new(deflate64::Deflate64Decoder::new(from)),
        12 => Box::new(bzip2::read::BzDecoder::new(from)),
        14 => lzma(from, size)?,
        93 => packed::zstd(from)?,
        95 => packed::Method::Xz.unpack(from)?,
        _ => return Err(Failed::Unknown),
    })
}

/// ZIP's LZMA: a version, the length of the properties, and the properties.
fn lzma(mut from: Box<dyn Read>, size: u64) -> Result<Box<dyn Read>, Failed> {
    let mut head = [0; 9];
    if fill(&mut from, &mut head)? != head.len() || head[2..4] != [5, 0] {
        return Err(Failed::Damaged);
    }
    let window = little::<4>(&head, 5)? as u32;
    if u64::from(window) > WINDOW_MOST {
        return Err(Failed::TooLarge);
    }
    let reader = lzma_rust2::LzmaReader::new_with_props(from, size, head[4], window, None);
    Ok(Box::new(reader?))
}

/// A member's bytes, held to what the table says of them.
struct Checked {
    inner: Box<dyn Read>,
    left: u64,
    crc: Option<(crc32fast::Hasher, u32)>,
    is_guessed: bool,
}

impl Checked {
    fn damaged(&self) -> io::Error {
        if self.is_guessed { Failed::Garbled.into() } else { Failed::Damaged.into() }
    }
}

impl Read for Checked {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        if into.is_empty() {
            return Ok(0);
        }
        let count = match self.inner.read(into) {
            Ok(count) => count,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => return Err(error),
            Err(error) => {
                return Err(match Failed::from(error) {
                    Failed::Damaged => self.damaged(),
                    why => why.into(),
                });
            }
        };
        self.left = self.left.checked_sub(count as u64).ok_or_else(|| self.damaged())?;
        if let Some((hasher, said)) = &mut self.crc {
            hasher.update(into.get(..count).unwrap_or_default());
            if count == 0 && hasher.clone().finalize() != *said {
                return Err(self.damaged());
            }
        }
        if count == 0 && self.left != 0 {
            return Err(self.damaged());
        }
        Ok(count)
    }
}

/// PKWARE's old cipher (APPNOTE 6.1), which is read and no more: it is weak.
struct Traditional {
    inner: Section,
    keys: [u32; 3],
}

/// One byte more in ZIP's checksum, without its turning around at the ends.
fn stir(key: u32, byte: u8) -> u32 {
    let mut hasher = crc32fast::Hasher::new_with_initial(!key);
    hasher.update(&[byte]);
    !hasher.finalize()
}

impl Traditional {
    /// Reads the twelve bytes ahead of the member, whose last is `proof`
    /// when the password is right.
    fn new(inner: Section, password: &str, proof: u8) -> Result<Traditional, Failed> {
        let keys = [0x1234_5678, 0x2345_6789, 0x3456_7890];
        let mut cipher = Traditional { inner, keys };
        password.bytes().for_each(|byte| cipher.stir_in(byte));
        let mut head = [0; 12];
        cipher.read_exact(&mut head)?;
        if head[11] == proof { Ok(cipher) } else { Err(Failed::WrongPassword) }
    }

    fn stir_in(&mut self, plain: u8) {
        let [first, second, third] = &mut self.keys;
        *first = stir(*first, plain);
        *second = second.wrapping_add(*first & 0xff).wrapping_mul(134_775_813).wrapping_add(1);
        *third = stir(*third, (*second >> 24) as u8);
    }
}

impl Read for Traditional {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        let count = self.inner.read(into)?;
        for byte in into.iter_mut().take(count) {
            let key = self.keys[2] | 2;
            *byte ^= (key.wrapping_mul(key ^ 1) >> 8) as u8;
            self.stir_in(*byte);
        }
        Ok(count)
    }
}

/// WinZip's AES (its AE-1 and AE-2): salt, two bytes that prove the
/// password, the bytes in counter mode, and ten bytes of an HMAC over them.
struct Aes {
    inner: Section,
    cipher: Box<dyn StreamCipher>,
    mac: hmac::Hmac<sha1::Sha1>,
    /// What the HMAC must be, until it was looked at.
    said: Option<Vec<u8>>,
}

fn unlock_aes(mut from: Section, strength: u8, password: &str) -> Result<Box<dyn Read>, Failed> {
    let key = match strength {
        1 => 16,
        2 => 24,
        3 => 32,
        _ => return Err(Failed::Unknown),
    };
    let salt = key / 2;
    let mut head = vec![0; salt + 2];
    from.read_exact(&mut head)?;
    let length = from.left.checked_sub(10).ok_or(Failed::Damaged)?;
    let mac_at = from.at.checked_add(length).ok_or(Failed::Damaged)?;
    let said = bytes_at(&from.file, mac_at, 10)?;
    from.left = length;
    let (salt, proof) = head.split_at(salt);
    let mut keys = vec![0; key * 2 + 2];
    pbkdf2::pbkdf2_hmac::<sha1::Sha1>(password.as_bytes(), salt, 1000, &mut keys);
    let (cipher_key, rest) = keys.split_at(key);
    let (mac_key, its_proof) = rest.split_at(key);
    if proof != its_proof {
        return Err(Failed::WrongPassword);
    }
    // The counter starts at 1 and its small end comes first.
    let mut counter = [0; 16];
    counter[0] = 1;
    let bad = |_| Failed::Damaged;
    let cipher: Box<dyn StreamCipher> = match key {
        16 => Box::new(
            ctr::Ctr128LE::<aes::Aes128>::new_from_slices(cipher_key, &counter).map_err(bad)?,
        ),
        24 => Box::new(
            ctr::Ctr128LE::<aes::Aes192>::new_from_slices(cipher_key, &counter).map_err(bad)?,
        ),
        _ => Box::new(
            ctr::Ctr128LE::<aes::Aes256>::new_from_slices(cipher_key, &counter).map_err(bad)?,
        ),
    };
    let mac = hmac::Hmac::new_from_slice(mac_key).map_err(|_| Failed::Damaged)?;
    Ok(Box::new(Aes { inner: from, cipher, mac, said: Some(said) }))
}

impl Read for Aes {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        let count = self.inner.read(into)?;
        let bytes = into.get_mut(..count).unwrap_or_default();
        self.mac.update(bytes);
        self.cipher.apply_keystream(bytes);
        if count == 0
            && !into.is_empty()
            && let Some(said) = self.said.take()
            && self.mac.clone().verify_truncated_left(&said).is_err()
        {
            return Err(Failed::Damaged.into());
        }
        Ok(count)
    }
}

/// The members of a ZIP file, one after the other.
pub struct Members {
    zip: Zip,
    password: Option<String>,
    next: usize,
    /// What is read of the member given last, once it was asked for.
    open: Option<Box<dyn Read>>,
}

impl Members {
    /// The members of `zip`, the locked ones opened with `password`.
    pub fn new(zip: Zip, password: Option<&str>) -> Members {
        Members { zip, password: password.map(str::to_owned), next: 0, open: None }
    }
}

impl Stream for Members {
    fn next(&mut self) -> Result<Option<Thing>, Failed> {
        self.open = None;
        let Some(entry) = self.zip.entries.get(self.next) else { return Ok(None) };
        self.next += 1;
        let kind = entry.mode & 0o170_000;
        let what = if entry.path.ends_with(b"/") {
            What::Folder
        } else if kind == 0o120_000 {
            // A link's target is what the member holds, and all it holds.
            let to = if entry.locked && self.password.is_none() {
                Ok(Vec::new())
            } else {
                let member = self.zip.member(self.next - 1, self.password.as_deref());
                member.and_then(|mut member| target(&mut member))
            };
            self.open = Some(Box::new(io::empty()));
            // One that cannot be read is a file that cannot be.
            to.map_or_else(
                |why| {
                    self.open = Some(Box::new(Broken(why)));
                    What::File
                },
                What::Link,
            )
        } else if matches!(kind, 0o010_000 | 0o020_000 | 0o060_000 | 0o140_000) {
            What::Special
        } else {
            What::File
        };
        Ok(Some(Thing {
            path: entry.path.clone(),
            unicode: entry.unicode,
            mode: (entry.mode != 0).then_some(entry.mode),
            what,
            size: Some(entry.size),
            changed: entry.changed,
            locked: entry.locked,
        }))
    }

    fn read(&mut self, into: &mut [u8]) -> Result<usize, Failed> {
        let Some(index) = self.next.checked_sub(1) else { return Ok(0) };
        let open = match &mut self.open {
            Some(open) => open,
            open @ None => open.insert(self.zip.member(index, self.password.as_deref())?),
        };
        Ok(open.read(into)?)
    }
}
