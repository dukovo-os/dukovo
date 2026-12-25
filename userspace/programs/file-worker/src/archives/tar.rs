// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! TAR files: the old form, ustar, GNU's long names and PAX's records
//! (POSIX.1-2024, `pax`). A member that GNU stored without its holes is
//! handed out with them (`sparse`).

use std::io::Read;

use super::{Failed, NAME_MOST, Stream, Thing, What, fill, pass, to_the_end};
use sparse::{Said, Sparse};

mod sparse;

/// The longest records of one header that are read: attributes that are not
/// taken may be among them.
const RECORDS_MOST: u64 = 1 << 20;

/// The length of a header, and of what contents are rounded up to.
const BLOCK: usize = 512;

/// Whether `bytes` begin with a header: its checksum is right.
pub fn is_header(bytes: &[u8]) -> bool {
    let Some(header) = bytes.get(..BLOCK) else { return false };
    let Some(said) = header.get(148..156).and_then(octal) else { return false };
    let is_sum = |index: usize| (148..156).contains(&index);
    let sum = |signed: bool| -> i64 {
        let byte = |(index, &byte): (usize, &u8)| {
            let byte = if is_sum(index) { b' ' } else { byte };
            // Some old programs added the bytes as signed ones.
            if signed { i64::from(byte.cast_signed()) } else { i64::from(byte) }
        };
        header.iter().enumerate().map(byte).sum()
    };
    i64::try_from(said).is_ok_and(|said| said == sum(false) || said == sum(true))
}

/// A number field: octal digits, or GNU's binary form with the first bit
/// set. None for a negative or a broken one.
fn octal(field: &[u8]) -> Option<u64> {
    let (&first, rest) = field.split_first()?;
    if first & 0x80 != 0 {
        if first & 0x40 != 0 {
            return None;
        }
        return rest.iter().try_fold(u64::from(first & 0x3f), |number, &byte| {
            number.checked_mul(256)?.checked_add(byte.into())
        });
    }
    let digits = field.iter().skip_while(|&&byte| byte == b' ');
    digits.take_while(|&&byte| byte != 0 && byte != b' ').try_fold(0, |number: u64, &byte| {
        let digit = byte.checked_sub(b'0').filter(|&digit| digit < 8)?;
        number.checked_mul(8)?.checked_add(digit.into())
    })
}

/// The text of a field, up to its first zero byte.
fn text(field: &[u8]) -> &[u8] {
    field.split(|&byte| byte == 0).next().unwrap_or_default()
}

/// What the headers before a member's own say of it.
#[derive(Default)]
struct Ahead {
    path: Option<Vec<u8>>,
    link: Option<Vec<u8>>,
    size: Option<u64>,
    changed: Option<i64>,
    sparse: Said,
}

impl Ahead {
    /// Takes the records of a PAX header, each "length key=value\n".
    fn records(&mut self, mut bytes: &[u8]) -> Result<(), Failed> {
        while !bytes.is_empty() {
            let space = bytes.iter().position(|&byte| byte == b' ').ok_or(Failed::Damaged)?;
            let length = bytes.get(..space).and_then(|digits| str::from_utf8(digits).ok());
            let length = length.and_then(|digits| digits.parse::<usize>().ok());
            let length = length.filter(|&length| length > space).ok_or(Failed::Damaged)?;
            let record = bytes.get(space + 1..length).ok_or(Failed::Damaged)?;
            bytes = bytes.get(length..).unwrap_or_default();
            let record = record.strip_suffix(b"\n").ok_or(Failed::Damaged)?;
            let equals = record.iter().position(|&byte| byte == b'=').ok_or(Failed::Damaged)?;
            let (key, value) = record.split_at(equals);
            let value = value.get(1..).unwrap_or_default();
            let number = || str::from_utf8(value).ok()?.split('.').next()?.parse::<i64>().ok();
            match key {
                b"path" => self.path = Some(value.to_vec()),
                b"linkpath" => self.link = Some(value.to_vec()),
                b"size" => self.size = number().and_then(|size| u64::try_from(size).ok()),
                b"mtime" => self.changed = number(),
                key => {
                    if let Some(key) = key.strip_prefix(b"GNU.sparse.") {
                        self.sparse.record(key, value);
                    }
                }
            }
        }
        Ok(())
    }
}

/// A TAR file as it is read through.
pub struct Tar {
    stream: Box<dyn Read>,
    /// What is left of the member's bytes, and the padding after them.
    left: u64,
    padding: u64,
    /// Where the bytes belong, of a sparse member, or why it has none.
    sparse: Option<Result<Sparse, Failed>>,
    /// What a global PAX header said for all members after it.
    changed: Option<i64>,
}

impl Tar {
    pub fn new(stream: Box<dyn Read>) -> Tar {
        Tar { stream, left: 0, padding: 0, sparse: None, changed: None }
    }

    /// The next block; none at the end of the stream.
    fn block(&mut self) -> Result<Option<[u8; BLOCK]>, Failed> {
        let mut block = [0; BLOCK];
        match fill(&mut self.stream, &mut block)? {
            0 => Ok(None),
            BLOCK => Ok(Some(block)),
            _ => Err(Failed::Damaged),
        }
    }

    /// The contents of a header that says something of the next one.
    fn contents(&mut self, length: u64) -> Result<Vec<u8>, Failed> {
        if length > RECORDS_MOST {
            return Err(Failed::TooLarge);
        }
        let mut bytes = vec![0; usize::try_from(length).map_err(|_| Failed::TooLarge)?];
        if fill(&mut self.stream, &mut bytes)? != bytes.len() {
            return Err(Failed::Damaged);
        }
        pass(&mut self.stream, padding(length))?;
        Ok(bytes)
    }
}

fn padding(length: u64) -> u64 {
    length.wrapping_neg() % BLOCK as u64
}

impl Stream for Tar {
    fn next(&mut self) -> Result<Option<Thing>, Failed> {
        pass(&mut self.stream, self.left)?;
        pass(&mut self.stream, self.padding)?;
        (self.left, self.padding) = (0, 0);
        let mut ahead = Ahead::default();
        // A member has a few headers ahead of it at the most.
        for _ in 0..16 {
            // One without its end was cut short, if only between two members.
            let header = self.block()?.ok_or(Failed::Damaged)?;
            // A block of zeros ends the file.
            if header.iter().all(|&byte| byte == 0) {
                to_the_end(&mut self.stream)?;
                return Ok(None);
            }
            if !is_header(&header) {
                return Err(Failed::Damaged);
            }
            let field = |from: usize, to: usize| header.get(from..to).unwrap_or_default();
            let length = octal(field(124, 136)).ok_or(Failed::Damaged)?;
            let kind = header[156];
            match kind {
                b'L' => ahead.path = Some(text(&self.contents(length)?).to_vec()),
                b'K' => ahead.link = Some(text(&self.contents(length)?).to_vec()),
                b'x' => ahead.records(&self.contents(length)?)?,
                b'g' => {
                    let mut global = Ahead::default();
                    global.records(&self.contents(length)?)?;
                    self.changed = global.changed.or(self.changed);
                }
                // The label of a volume.
                b'V' => pass(&mut self.stream, length.saturating_add(padding(length)))?,
                _ => return self.member(&header, ahead, length).map(Some),
            }
        }
        Err(Failed::Damaged)
    }

    fn read(&mut self, into: &mut [u8]) -> Result<usize, Failed> {
        match &mut self.sparse {
            Some(Ok(sparse)) => return sparse.read(into, &mut self.stream, &mut self.left),
            Some(Err(why)) => return Err(*why),
            None => {}
        }
        let most = usize::try_from(self.left).unwrap_or(usize::MAX).min(into.len());
        let into = into.get_mut(..most).unwrap_or_default();
        let count = fill(&mut self.stream, into)?;
        if count < most {
            return Err(Failed::Damaged);
        }
        self.left -= count as u64;
        Ok(count)
    }
}

impl Tar {
    fn member(&mut self, header: &[u8; BLOCK], ahead: Ahead, length: u64) -> Result<Thing, Failed> {
        let field = |from: usize, to: usize| header.get(from..to).unwrap_or_default();
        let mut said = ahead.sparse;
        let path = said.name.take().or(ahead.path).unwrap_or_else(|| {
            let name = text(field(0, 100));
            // ustar's folders before the name; GNU has other things there.
            let prefix = text(field(345, 500));
            if field(257, 263) == b"ustar\0" && !prefix.is_empty() {
                [prefix, b"/", name].concat()
            } else {
                name.to_vec()
            }
        });
        let link = ahead.link.unwrap_or_else(|| text(field(157, 257)).to_vec());
        if path.len().max(link.len()) as u64 > NAME_MOST {
            return Err(Failed::Damaged);
        }
        let kind = header[156];
        let what = match kind {
            b'1' => What::Same(link),
            b'2' => What::Link(link),
            b'3' | b'4' | b'6' => What::Special,
            b'5' => What::Folder,
            _ if path.ends_with(b"/") => What::Folder,
            _ => What::File,
        };
        // Links have no contents, whatever their size says.
        let stored = if matches!(what, What::Same(_) | What::Link(_)) {
            0
        } else {
            ahead.size.unwrap_or(length)
        };
        if kind == b'S' {
            said.size = Some(octal(field(483, 495)).ok_or(Failed::Damaged)?);
            said.entries(field(386, 482));
            // More of the map follows in blocks of its own.
            let mut is_extended = header[482] != 0;
            while is_extended {
                let more = self.block()?.ok_or(Failed::Damaged)?;
                said.entries(more.get(..504).unwrap_or_default());
                is_extended = more[504] != 0;
            }
        }
        (self.left, self.padding) = (stored, padding(stored));
        let size = said.size.unwrap_or(stored);
        let is_sparse = what == What::File && said.is_sparse();
        self.sparse = is_sparse.then(|| Sparse::new(said, &mut self.stream, &mut self.left));
        let changed = ahead.changed.or(self.changed);
        let changed = changed.or_else(|| i64::try_from(octal(field(136, 148))?).ok());
        let mode = octal(field(100, 108)).and_then(|mode| u32::try_from(mode).ok());
        let unicode = str::from_utf8(&path).is_ok();
        Ok(Thing { path, unicode, what, size: Some(size), changed, mode, locked: false })
    }
}
