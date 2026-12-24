// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! AR files, the form of static libraries, with GNU's and BSD's long names.
//! A DEB package is one too, and shows what its `data.tar` holds.

use std::fs::File;
use std::io::{Cursor, Read};
use std::rc::Rc;
use std::time::Instant;

use super::{
    Failed, NAME_MOST, Reader, Section, Stream, Thing, Until, bytes_at, fill, packed, tar,
};

const MAGIC: u64 = 8;
const HEADER: u64 = 60;

/// An AR file, member after member.
pub struct Ar {
    file: Rc<File>,
    length: u64,
    at: u64,
    /// GNU's table of long names.
    names: Vec<u8>,
    open: Section,
}

fn decimal(field: &[u8]) -> Option<u64> {
    str::from_utf8(field).ok()?.trim_end().parse().ok()
}

impl Ar {
    fn new(file: &Rc<File>, length: u64) -> Ar {
        let open = Section::new(file, 0, 0);
        Ar { file: Rc::clone(file), length, at: MAGIC, names: Vec::new(), open }
    }
}

impl Stream for Ar {
    fn next(&mut self) -> Result<Option<Thing>, Failed> {
        // Each turn moves on by a header at the least.
        while self.at < self.length {
            let header = bytes_at(&self.file, self.at, HEADER as usize)?;
            let field = |from: usize, to: usize| header.get(from..to).unwrap_or_default();
            if field(58, 60) != b"`\n" {
                return Err(Failed::Damaged);
            }
            let mut size = decimal(field(48, 58)).ok_or(Failed::Damaged)?;
            let mut start = self.at.checked_add(HEADER).ok_or(Failed::Damaged)?;
            let end = start.checked_add(size).filter(|&end| end <= self.length);
            let end = end.ok_or(Failed::Damaged)?;
            self.at = end.saturating_add(size % 2);
            let name = field(0, 16).trim_ascii_end();
            let path = if name == b"//" {
                if size > NAME_MOST * 16 {
                    return Err(Failed::TooLarge);
                }
                self.names = bytes_at(&self.file, start, size as usize)?;
                continue;
            } else if name == b"/" || name == b"/SYM64/" || name.starts_with(b"__.SYMDEF") {
                // The table of a library's symbols.
                continue;
            } else if let Some(length) = name.strip_prefix(b"#1/") {
                // BSD puts a long name before the contents.
                let length = decimal(length).filter(|&length| length <= size.min(NAME_MOST));
                let length = length.ok_or(Failed::Damaged)?;
                let mut path = bytes_at(&self.file, start, length as usize)?;
                path.truncate(path.iter().position(|&byte| byte == 0).unwrap_or(path.len()));
                (start, size) = (start + length, size - length);
                path
            } else if let Some(at) = name.strip_prefix(b"/").and_then(decimal) {
                let rest = usize::try_from(at).ok().and_then(|at| self.names.get(at..));
                let rest = rest.ok_or(Failed::Damaged)?;
                let path = rest.split(|&byte| byte == b'\n').next().unwrap_or_default();
                path.strip_suffix(b"/").unwrap_or(path).to_vec()
            } else {
                name.strip_suffix(b"/").unwrap_or(name).to_vec()
            };
            self.open = Section::new(&self.file, start, size);
            let mode = str::from_utf8(field(40, 48)).ok();
            let mode = mode.and_then(|mode| u32::from_str_radix(mode.trim_end(), 8).ok());
            return Ok(Some(Thing {
                unicode: str::from_utf8(&path).is_ok(),
                path,
                size: Some(size),
                changed: decimal(field(16, 28)).and_then(|time| i64::try_from(time).ok()),
                runs: mode.is_some_and(|mode| mode & 0o111 != 0),
                ..Thing::default()
            }));
        }
        Ok(None)
    }

    fn read(&mut self, into: &mut [u8]) -> Result<usize, Failed> {
        let count = self.open.read(into)?;
        if count == 0 && self.open.left > 0 && !into.is_empty() {
            return Err(Failed::Damaged);
        }
        Ok(count)
    }
}

/// The reader of an AR file: of a DEB package, the one of its files.
pub fn open(file: &Rc<File>, length: u64, end: Option<Instant>) -> Result<Box<dyn Reader>, Failed> {
    let mut ar = Ar::new(file, length);
    let first = Stream::next(&mut ar)?;
    if first.is_none_or(|first| first.path != b"debian-binary") {
        return Ok(Box::new(Ar::new(file, length)));
    }
    while let Some(thing) = Stream::next(&mut ar)? {
        let Some(ending) = thing.path.strip_prefix(b"data.tar") else { continue };
        let data = Box::new(Section::new(file, ar.open.at, ar.open.left));
        let stream: Box<dyn Read> = match ending {
            b"" => data,
            b".gz" => packed::Method::Gzip.unpack(data)?,
            b".bz2" => packed::Method::Bzip2.unpack(data)?,
            b".xz" => packed::Method::Xz.unpack(data)?,
            b".lzma" => packed::Method::Lzma.unpack(data)?,
            b".zst" => packed::Method::Zstd.unpack(data)?,
            _ => return Err(Failed::Unknown),
        };
        let mut stream: Box<dyn Read> = match end {
            Some(end) => Box::new(Until { inner: stream, end }),
            None => stream,
        };
        let mut start = vec![0; 512];
        let count = fill(&mut stream, &mut start)?;
        start.truncate(count);
        if !tar::is_header(&start) && start.iter().any(|&byte| byte != 0) {
            return Err(Failed::Damaged);
        }
        return Ok(Box::new(tar::Tar::new(Box::new(Cursor::new(start).chain(stream)))));
    }
    Err(Failed::Damaged)
}
