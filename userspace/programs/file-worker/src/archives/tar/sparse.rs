// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Sparse files of TAR, of which only the stretches that are no holes are
//! stored. GNU tar has had four ways to say where they belong: in the header
//! and blocks of its own after it (type `S`), and in PAX records
//! `GNU.sparse.*` of versions 0.0, 0.1 and 1.0, the last of which stands
//! ahead of the file's bytes.

use std::collections::VecDeque;
use std::io::Read;

use super::{BLOCK, Failed, fill, octal};

/// The most stretches of one file that are taken.
const STRETCHES_MOST: usize = 1 << 16;

/// The length of an entry of GNU's old map: offset and length.
const ENTRY: usize = 24;

/// What PAX records and GNU's old header say of a sparse file.
#[derive(Default)]
pub struct Said {
    /// The name, where the header's is a stand-in.
    pub name: Option<Vec<u8>>,
    /// How long the file is with its holes.
    pub size: Option<u64>,
    /// Version 1.0, whose map stands ahead of the bytes.
    is_ahead: bool,
    /// Where each stretch belongs and how long it is.
    stretches: Vec<(u64, u64)>,
    /// Version 0.0's offset, whose length is still to come.
    offset: Option<u64>,
    /// Why the map is not to be used.
    broken: Option<Failed>,
}

fn decimal(value: &[u8]) -> Option<u64> {
    str::from_utf8(value).ok()?.parse().ok()
}

impl Said {
    fn add(&mut self, offset: Option<u64>, length: Option<u64>) {
        if self.stretches.len() >= STRETCHES_MOST {
            self.broken = Some(Failed::TooLarge);
        } else if let (Some(offset), Some(length)) = (offset, length) {
            self.stretches.push((offset, length));
        } else {
            self.broken = Some(Failed::Damaged);
        }
    }

    /// Takes the PAX record `GNU.sparse.` `key`.
    pub fn record(&mut self, key: &[u8], value: &[u8]) {
        match key {
            b"name" => self.name = Some(value.to_vec()),
            b"size" | b"realsize" => self.size = decimal(value),
            b"major" => self.is_ahead = value == b"1",
            b"offset" => self.offset = decimal(value),
            b"numbytes" => {
                let offset = self.offset.take();
                self.add(offset, decimal(value));
            }
            b"map" => {
                let mut numbers = value.split(|&byte| byte == b',').map(decimal);
                while let Some(offset) = numbers.next() {
                    self.add(offset, numbers.next().flatten());
                    if self.broken.is_some() {
                        break;
                    }
                }
            }
            _ => {}
        }
    }

    /// Takes the entries of GNU's old map in `entries`, up to the first
    /// that is empty.
    pub fn entries(&mut self, entries: &[u8]) {
        for entry in entries.as_chunks::<ENTRY>().0 {
            if entry[12] == 0 {
                break;
            }
            self.add(octal(&entry[..12]), octal(&entry[12..]));
        }
    }

    /// Whether anything said that the file is sparse.
    pub fn is_sparse(&self) -> bool {
        self.is_ahead || self.size.is_some() || !self.stretches.is_empty() || self.broken.is_some()
    }
}

/// Version 1.0's map as it is read: numbers, each on a line.
struct Numbers<'a> {
    stream: &'a mut dyn Read,
    /// What is left of the member's stored bytes.
    left: &'a mut u64,
    block: [u8; BLOCK],
    at: usize,
}

impl Numbers<'_> {
    fn byte(&mut self) -> Result<u8, Failed> {
        if self.at == BLOCK {
            *self.left = self.left.checked_sub(BLOCK as u64).ok_or(Failed::Damaged)?;
            if fill(self.stream, &mut self.block)? != BLOCK {
                return Err(Failed::Damaged);
            }
            self.at = 0;
        }
        let byte = self.block.get(self.at).copied().ok_or(Failed::Damaged)?;
        self.at += 1;
        Ok(byte)
    }

    fn next(&mut self) -> Result<u64, Failed> {
        let mut number = None;
        loop {
            match self.byte()? {
                b'\n' => return number.ok_or(Failed::Damaged),
                // Some writers put lines of comment into the map.
                b'#' if number.is_none() => while self.byte()? != b'\n' {},
                digit @ b'0'..=b'9' => {
                    let more = number.unwrap_or(0u64).checked_mul(10);
                    let more = more.and_then(|it| it.checked_add(u64::from(digit - b'0')));
                    number = Some(more.ok_or(Failed::Damaged)?);
                }
                _ => return Err(Failed::Damaged),
            }
        }
    }
}

/// A sparse file as it is read: its holes are zeros.
#[derive(Debug)]
pub struct Sparse {
    stretches: VecDeque<(u64, u64)>,
    at: u64,
    size: u64,
}

impl Sparse {
    /// The file that `said` describes, of which `left` bytes are stored in
    /// `stream`. A map in the stream is read off it.
    pub fn new(mut said: Said, stream: &mut dyn Read, left: &mut u64) -> Result<Sparse, Failed> {
        if said.is_ahead {
            let mut numbers = Numbers { stream, left, block: [0; BLOCK], at: BLOCK };
            said.stretches.clear();
            for _ in 0..numbers.next()? {
                let (offset, length) = (numbers.next()?, numbers.next()?);
                said.add(Some(offset), Some(length));
                if said.broken.is_some() {
                    break;
                }
            }
        }
        if let Some(why) = said.broken {
            return Err(why);
        }
        let size = said.size.ok_or(Failed::Damaged)?;
        // In order, none over another, inside the file, and all there.
        let (mut end, mut stored) = (0, 0u64);
        for &(offset, length) in &said.stretches {
            if offset < end {
                return Err(Failed::Damaged);
            }
            end = offset.checked_add(length).filter(|&end| end <= size).ok_or(Failed::Damaged)?;
            stored = stored.saturating_add(length);
        }
        if stored > *left {
            return Err(Failed::Damaged);
        }
        said.stretches.retain(|&(_, length)| length > 0);
        Ok(Sparse { stretches: said.stretches.into(), at: 0, size })
    }

    /// The next bytes of the file, of which those that are stored are taken
    /// from `stream`, and `left` counted down.
    pub fn read(
        &mut self,
        into: &mut [u8],
        stream: &mut dyn Read,
        left: &mut u64,
    ) -> Result<usize, Failed> {
        let (offset, length) = self.stretches.front().copied().unwrap_or((self.size, 0));
        let is_hole = self.at < offset;
        let end = if is_hole { offset } else { offset.saturating_add(length) };
        let most = usize::try_from(end.saturating_sub(self.at)).unwrap_or(usize::MAX);
        let into = into.get_mut(..most.min(into.len())).unwrap_or_default();
        let count = into.len();
        if is_hole {
            into.fill(0);
        } else {
            if fill(stream, into)? != count {
                return Err(Failed::Damaged);
            }
            *left = left.saturating_sub(count as u64);
        }
        self.at = self.at.saturating_add(count as u64);
        if !is_hole && self.at == end {
            self.stretches.pop_front();
        }
        Ok(count)
    }
}
