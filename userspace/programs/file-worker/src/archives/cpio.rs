// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! CPIO files in their forms with numbers as text: the new one with and
//! without a checksum (`070701`, `070702`) and POSIX's old one (`070707`).
//! They stand in RPM packages and Linux's startup images.

use std::collections::{BTreeMap, VecDeque};
use std::io::Read;

use super::{Failed, NAME_MOST, Stream, Thing, What, fill, pass, to_the_end};

/// The member that ends the file.
const LAST: &[u8] = b"TRAILER!!!";

/// A file on the disk that was packed: its number and its two of a device.
type Place = (u64, u64, u64);

/// A CPIO file as it is read through.
///
/// Of a file with several names the new form has the contents with the last
/// one only, so the others wait for it.
pub struct Cpio {
    stream: Box<dyn Read>,
    left: u64,
    padding: u64,
    /// The checksum a member of the form with one must have.
    sum: Option<(u32, u32)>,
    ended: bool,
    waiting: BTreeMap<Place, Vec<Thing>>,
    /// What waited, and follows now.
    ready: VecDeque<Thing>,
}

/// Makes hard links to `path` of `things`.
fn same(path: &[u8], things: impl IntoIterator<Item = Thing>) -> impl Iterator<Item = Thing> {
    things.into_iter().map(|thing| Thing { what: What::Same(path.to_vec()), ..thing })
}

fn number(digits: &[u8], base: u32) -> Result<u64, Failed> {
    let digits = str::from_utf8(digits).map_err(|_| Failed::Damaged)?;
    u64::from_str_radix(digits, base).map_err(|_| Failed::Damaged)
}

impl Cpio {
    pub fn new(stream: Box<dyn Read>) -> Cpio {
        Cpio {
            stream,
            left: 0,
            padding: 0,
            sum: None,
            ended: false,
            waiting: BTreeMap::new(),
            ready: VecDeque::new(),
        }
    }

    fn exactly(&mut self, length: usize) -> Result<Vec<u8>, Failed> {
        let mut bytes = vec![0; length];
        if fill(&mut self.stream, &mut bytes)? != length {
            return Err(Failed::Damaged);
        }
        Ok(bytes)
    }
}

impl Stream for Cpio {
    fn next(&mut self) -> Result<Option<Thing>, Failed> {
        loop {
            pass(&mut self.stream, self.left)?;
            pass(&mut self.stream, self.padding)?;
            (self.left, self.padding) = (0, 0);
            if let Some(thing) = self.ready.pop_front() {
                return Ok(Some(thing));
            }
            if self.ended {
                to_the_end(&mut self.stream)?;
                return Ok(None);
            }
            if let Some(thing) = self.member()? {
                return Ok(Some(thing));
            }
        }
    }

    fn read(&mut self, into: &mut [u8]) -> Result<usize, Failed> {
        let most = usize::try_from(self.left).unwrap_or(usize::MAX).min(into.len());
        let into = into.get_mut(..most).unwrap_or_default();
        if fill(&mut self.stream, into)? != most {
            return Err(Failed::Damaged);
        }
        self.left -= most as u64;
        if let Some((sum, said)) = &mut self.sum {
            *sum = into.iter().fold(*sum, |sum, &byte| sum.wrapping_add(byte.into()));
            if self.left == 0 && sum != said {
                return Err(Failed::Damaged);
            }
        }
        Ok(most)
    }
}

impl Cpio {
    /// The next thing of the stream; none at its end and for one that
    /// waits.
    fn member(&mut self) -> Result<Option<Thing>, Failed> {
        let magic = self.exactly(6)?;
        // Each with the mode, the time, the length of the name with its
        // zero and of the contents, the checksum, and in the new form
        // where a file with several names was.
        let (mode, changed, name_length, size, sum, place) = match magic.as_slice() {
            b"070701" | b"070702" => {
                let head = self.exactly(104)?;
                let field = |index: usize| {
                    number(head.get(index * 8..index * 8 + 8).ok_or(Failed::Damaged)?, 16)
                };
                let sum = if magic.ends_with(b"2") { Some(field(12)? as u32) } else { None };
                let place = (field(7)?, field(8)?, field(0)?);
                let place = (field(4)? > 1).then_some(place);
                (field(1)?, field(5)?, field(11)?, field(6)?, sum, Some(place))
            }
            b"070707" => {
                let head = self.exactly(70)?;
                let field =
                    |from: usize, to: usize| number(head.get(from..to).ok_or(Failed::Damaged)?, 8);
                (field(12, 18)?, field(42, 53)?, field(53, 59)?, field(59, 70)?, None, None)
            }
            _ => return Err(Failed::Damaged),
        };
        if name_length == 0 || name_length > NAME_MOST {
            return Err(Failed::Damaged);
        }
        let mut path = self.exactly(name_length as usize)?;
        path.pop();
        // The new form rounds header and name, and contents, to four bytes.
        let pad = |length: u64| if place.is_some() { length.wrapping_neg() % 4 } else { 0 };
        pass(&mut self.stream, pad(110 + name_length))?;
        if path == LAST {
            self.ended = true;
            // They are empty, but still one file.
            for (_, mut things) in std::mem::take(&mut self.waiting) {
                let rest = things.split_off(1);
                let first = things.first().map_or_default(|first| first.path.clone());
                self.ready.extend(things.into_iter().chain(same(&first, rest)));
            }
            return Ok(None);
        }
        (self.left, self.padding) = (size, pad(size));
        self.sum = sum.map(|said| (0, said));
        let what = match mode & 0o170_000 {
            0o040_000 => What::Folder,
            0o120_000 => {
                if size > NAME_MOST {
                    return Err(Failed::Damaged);
                }
                let target = self.exactly(size as usize)?;
                (self.left, self.sum) = (0, None);
                What::Link(target)
            }
            0o100_000 | 0 => What::File,
            _ => What::Special,
        };
        let thing = Thing {
            unicode: str::from_utf8(&path).is_ok(),
            path,
            mode: u32::try_from(mode).ok(),
            what,
            size: Some(size),
            changed: i64::try_from(changed).ok(),
            locked: false,
        };
        if let Some(place) = place.flatten().filter(|_| thing.what == What::File) {
            if size == 0 {
                self.waiting.entry(place).or_default().push(thing);
                return Ok(None);
            }
            let others = self.waiting.remove(&place).unwrap_or_default();
            self.ready.extend(same(&thing.path, others));
        }
        Ok(Some(thing))
    }
}
