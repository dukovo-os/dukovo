// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! 7Z: the content of all files, one behind the other, as one LZMA2 stream,
//! and a list of the files behind it, packed the same way. A password hides
//! both, so that not even the names can be read, by AES with 256 bits.

use std::io;

use aes::cipher::{BlockModeEncrypt, KeyIvInit};
use sha2::{Digest, Sha256};
use sysapi::random;

use super::shrink::{LZMA_REACH_BYTE, lzma2};
use super::{Entry, What, Write, next};

/// Where the first piece goes: behind what says where the list is.
pub(super) const FIRST: u64 = 32;
/// How often a password is mixed into its key, as a power of two.
const ROUNDS: u32 = if cfg!(test) { 6 } else { 19 };
/// The most of a list that is packed at once.
const LIST_PIECE: usize = 4 << 20;
/// Bytes that AES hides at once.
const BLOCK: usize = 16;

type Aes = cbc::Encryptor<aes::Aes256>;

/// The names of the parts of a list.
mod part {
    pub(super) const END: u8 = 0;
    pub(super) const HEADER: u8 = 1;
    pub(super) const STREAMS: u8 = 4;
    pub(super) const FILES: u8 = 5;
    pub(super) const PACKED: u8 = 6;
    pub(super) const UNPACKED: u8 = 7;
    pub(super) const IN_THEM: u8 = 8;
    pub(super) const SIZE: u8 = 9;
    pub(super) const CRC: u8 = 10;
    pub(super) const FOLDER: u8 = 11;
    pub(super) const SIZES: u8 = 12;
    pub(super) const COUNT: u8 = 13;
    pub(super) const EMPTY: u8 = 14;
    pub(super) const EMPTY_FILE: u8 = 15;
    pub(super) const NAMES: u8 = 17;
    pub(super) const CHANGED: u8 = 20;
    pub(super) const MODES: u8 = 21;
    pub(super) const PACKED_HEADER: u8 = 23;
}

/// A key, and what it was made with.
#[derive(Clone)]
struct Lock {
    salt: [u8; BLOCK],
    key: [u8; 32],
}

/// A stream that is hidden block by block.
#[derive(Clone)]
struct Hidden {
    first: [u8; BLOCK],
    key: [u8; 32],
    /// The last block that was hidden, on which the next one depends.
    last: [u8; BLOCK],
    /// What does not fill a block yet.
    rest: Vec<u8>,
}

impl Lock {
    fn new(password: &str) -> io::Result<Lock> {
        let salt = random::bytes()?;
        let password: Vec<u8> = password.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let mut key = Sha256::new();
        for round in 0..1_u64 << ROUNDS {
            key.update(salt);
            key.update(&password);
            key.update(round.to_le_bytes());
        }
        Ok(Lock { salt, key: key.finalize().into() })
    }

    fn hide(&self) -> io::Result<Hidden> {
        let first = random::bytes()?;
        Ok(Hidden { first, key: self.key, last: first, rest: Vec::new() })
    }
}

impl Hidden {
    /// Hides `bytes`, but for what does not fill a block yet.
    fn hide(&mut self, bytes: Vec<u8>) -> Vec<u8> {
        let mut all = if self.rest.is_empty() {
            bytes
        } else {
            [std::mem::take(&mut self.rest), bytes].concat()
        };
        self.rest = all.split_off(all.len() / BLOCK * BLOCK);
        let mut cipher = Aes::new(&self.key.into(), &self.last.into());
        for block in all.as_chunks_mut::<BLOCK>().0 {
            cipher.encrypt_block(block.into());
            self.last = *block;
        }
        all
    }

    /// Hides the rest, filled up to a block.
    fn end(&mut self) -> Vec<u8> {
        if self.rest.is_empty() {
            return Vec::new();
        }
        let mut rest = std::mem::take(&mut self.rest);
        rest.resize(BLOCK, 0);
        self.hide(rest)
    }
}

/// A file in the list.
struct Listed {
    entry: Entry,
    size: u64,
    crc: u32,
}

/// How far the stream went.
#[derive(Clone)]
pub(super) struct Laid {
    packed: u64,
    hidden: Option<Hidden>,
}

/// The writer of a 7Z archive.
pub(super) struct SevenZ {
    lock: Option<Lock>,
    files: Vec<Listed>,
    /// How long the LZMA2 stream is so far.
    packed: u64,
    hidden: Option<Hidden>,
}

impl SevenZ {
    pub(super) fn new(password: Option<&str>) -> io::Result<SevenZ> {
        let lock = password.map(Lock::new).transpose()?;
        let hidden = lock.as_ref().map(Lock::hide).transpose()?;
        Ok(SevenZ { lock, files: Vec::new(), packed: 0, hidden })
    }

    pub(super) fn begin(&mut self, entry: Entry, size: u64) {
        self.files.push(Listed { entry, size, crc: 0 });
    }

    pub(super) fn more(&mut self, bytes: &[u8]) {
        if let Some(file) = self.files.last_mut() {
            file.crc = zlib_rs::crc32::crc32(file.crc, bytes);
        }
    }

    pub(super) fn listed(&self) -> usize {
        self.files.len()
    }

    pub(super) fn forget(&mut self, listed: usize) {
        self.files.truncate(listed);
    }

    pub(super) fn laid(&self) -> Laid {
        Laid { packed: self.packed, hidden: self.hidden.clone() }
    }

    pub(super) fn back_to(&mut self, laid: Laid) {
        (self.packed, self.hidden) = (laid.packed, laid.hidden);
    }

    /// What is written for a piece of the stream.
    pub(super) fn lay(&mut self, bytes: Vec<u8>) -> Vec<u8> {
        self.packed += bytes.len() as u64;
        match &mut self.hidden {
            Some(hidden) => hidden.hide(bytes),
            None => bytes,
        }
    }

    /// Ends the stream at `at`, and writes the list and what says where it
    /// is.
    pub(super) fn close(&mut self, at: &mut u64) -> io::Result<Vec<Write>> {
        let mut writes = Vec::new();
        let size: u64 = self.files.iter().map(|file| file.size).sum();
        let mut list = vec![part::HEADER];
        if size > 0 {
            let mut end = self.lay(vec![0]);
            end.extend(self.hidden.as_mut().map_or_default(Hidden::end));
            writes.push(next(at, end));
            list.push(part::STREAMS);
            list.extend(self.stream(0, *at - FIRST, size, self.packed, self.hidden.as_ref()));
            self.list_streams(&mut list);
            list.push(part::END);
        }
        self.list_files(&mut list);
        list.push(part::END);

        // The list is packed and hidden as the files are, and said of in a
        // short one that is neither.
        let mut packed: Vec<u8> = list.chunks(LIST_PIECE).flat_map(lzma2).collect();
        packed.push(0);
        let long = packed.len() as u64;
        let mut hidden = self.lock.as_ref().map(Lock::hide).transpose()?;
        if let Some(hidden) = &mut hidden {
            packed = hidden.hide(packed);
            packed.extend(hidden.end());
        }
        let (from, held) = (*at - FIRST, packed.len() as u64);
        writes.push(next(at, packed));
        let mut short = vec![part::PACKED_HEADER];
        let stream = self.stream(from, held, list.len() as u64, long, hidden.as_ref());
        // It has a check here, since no list of files has one.
        short.extend(&stream[..stream.len() - 1]);
        short.extend([part::CRC, 1]);
        short.extend(zlib_rs::crc32::crc32(0, &list).to_le_bytes());
        short.extend([part::END, part::END]);

        let mut there = Vec::with_capacity(20);
        there.extend((*at - FIRST).to_le_bytes());
        there.extend((short.len() as u64).to_le_bytes());
        there.extend(zlib_rs::crc32::crc32(0, &short).to_le_bytes());
        let mut first = b"7z\xBC\xAF\x27\x1C\x00\x04".to_vec();
        first.extend(zlib_rs::crc32::crc32(0, &there).to_le_bytes());
        first.extend(there);
        writes.push(next(at, short));
        writes.push((0, first));
        Ok(writes)
    }

    /// A stream that is `from` bytes behind the first and `held` long there,
    /// which is one of LZMA2 with `packed` bytes and has `size` bytes in it.
    fn stream(
        &self,
        from: u64,
        held: u64,
        size: u64,
        packed: u64,
        hidden: Option<&Hidden>,
    ) -> Vec<u8> {
        let mut out = vec![part::PACKED];
        number(&mut out, from);
        out.extend([1, part::SIZE]);
        number(&mut out, held);
        out.push(part::END);
        // One folder, as the format calls it, which is said of here.
        out.extend([part::UNPACKED, part::FOLDER, 1, 0]);
        let hidden = self.lock.as_ref().zip(hidden);
        out.push(if hidden.is_some() { 2 } else { 1 });
        // LZMA2, which has one byte about it.
        out.extend([0x21, 0x21, 1, LZMA_REACH_BYTE]);
        if let Some((lock, hidden)) = hidden {
            // AES by SHA-256, with a salt and a first block of 16 bytes.
            out.extend([0x24, 6, 0xF1, 7, 1, 34, ROUNDS as u8 | 0xC0, 0xFF]);
            out.extend(lock.salt);
            out.extend(hidden.first);
            // What comes out of it goes into the first.
            out.extend([0, 1]);
        }
        out.push(part::SIZES);
        number(&mut out, size);
        if hidden.is_some() {
            number(&mut out, packed);
        }
        out.push(part::END);
        out
    }

    /// How large the files in the stream are, and their checks.
    fn list_streams(&self, list: &mut Vec<u8>) {
        let files = || self.files.iter().filter(|file| file.size > 0);
        let count = files().count();
        list.extend([part::IN_THEM, part::COUNT]);
        number(list, count as u64);
        if count > 1 {
            list.push(part::SIZE);
            // The last has what is left.
            for file in files().take(count - 1) {
                number(list, file.size);
            }
        }
        list.extend([part::CRC, 1]);
        list.extend(files().flat_map(|file| file.crc.to_le_bytes()));
        list.push(part::END);
    }

    fn list_files(&self, list: &mut Vec<u8>) {
        list.push(part::FILES);
        number(list, self.files.len() as u64);
        let mut field = |id: u8, value: &[u8]| {
            list.push(id);
            number(list, value.len() as u64);
            list.extend(value);
        };
        let empty = || self.files.iter().filter(|file| file.size == 0);
        if empty().next().is_some() {
            field(part::EMPTY, &bits(self.files.iter().map(|file| file.size == 0)));
            field(part::EMPTY_FILE, &bits(empty().map(|file| file.entry.what != What::Folder)));
        }
        let mut names = vec![0];
        for file in &self.files {
            names.extend(file.entry.path.encode_utf16().chain([0]).flat_map(u16::to_le_bytes));
        }
        field(part::NAMES, &names);
        // All have one, and it is said here.
        let mut changed = vec![1, 0];
        changed.extend(self.files.iter().flat_map(|file| since_1601(file.entry.changed)));
        field(part::CHANGED, &changed);
        let mut modes = vec![1, 0];
        modes.extend(self.files.iter().flat_map(|file| {
            let windows = if file.entry.what == What::Folder { 0x10 } else { 0x20 };
            // It has the mode of a Unix in its upper half.
            (file.entry.unix_mode() << 16 | 0x8000 | windows).to_le_bytes()
        }));
        field(part::MODES, &modes);
        list.push(part::END);
    }
}

/// Tenths of a microsecond since 1601, as Windows counts them.
fn since_1601(seconds: i64) -> [u8; 8] {
    let seconds = u64::try_from(seconds.saturating_add(11_644_473_600)).unwrap_or(0);
    seconds.saturating_mul(10_000_000).to_le_bytes()
}

/// Eight to a byte, from the top.
fn bits(all: impl Iterator<Item = bool>) -> Vec<u8> {
    let all: Vec<bool> = all.collect();
    let byte = |bits: &[bool]| {
        bits.iter().enumerate().fold(0, |byte, (at, bit)| byte | u8::from(*bit) << (7 - at))
    };
    all.chunks(8).map(byte).collect()
}

/// Writes `value` in as few bytes as it takes: the ones at the top of the
/// first say how many follow.
fn number(out: &mut Vec<u8>, value: u64) {
    let more = (0..8).find(|more| value < 1 << (7 * (more + 1))).unwrap_or(8);
    let ones = !(0xFF_u8.checked_shr(more).unwrap_or(0));
    let top = if more < 7 { (value >> (8 * more)) as u8 } else { 0 };
    out.push(ones | top);
    out.extend(&value.to_le_bytes()[..more as usize]);
}
