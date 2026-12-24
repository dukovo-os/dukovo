// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! CPIO files in their forms with numbers as text: the new one with and
//! without a checksum (`070701`, `070702`) and POSIX's old one (`070707`).
//! They stand in RPM packages and Linux's startup images.

use std::io::Read;

use super::{Failed, NAME_MOST, Reader, Thing, What, fill, pass};

/// The member that ends the file.
const LAST: &[u8] = b"TRAILER!!!";

/// A CPIO file as it is read through.
pub struct Cpio {
    stream: Box<dyn Read>,
    left: u64,
    padding: u64,
    /// The checksum a member of the form with one must have.
    sum: Option<(u32, u32)>,
    ended: bool,
}

fn number(digits: &[u8], base: u32) -> Result<u64, Failed> {
    let digits = str::from_utf8(digits).map_err(|_| Failed::Damaged)?;
    u64::from_str_radix(digits, base).map_err(|_| Failed::Damaged)
}

impl Cpio {
    pub fn new(stream: Box<dyn Read>) -> Cpio {
        Cpio { stream, left: 0, padding: 0, sum: None, ended: false }
    }

    fn exactly(&mut self, length: usize) -> Result<Vec<u8>, Failed> {
        let mut bytes = vec![0; length];
        if fill(&mut self.stream, &mut bytes)? != length {
            return Err(Failed::Damaged);
        }
        Ok(bytes)
    }
}

impl Reader for Cpio {
    fn next(&mut self) -> Result<Option<Thing>, Failed> {
        if self.ended {
            return Ok(None);
        }
        pass(&mut self.stream, self.left)?;
        pass(&mut self.stream, self.padding)?;
        (self.left, self.padding) = (0, 0);
        let magic = self.exactly(6)?;
        // Each with the mode, the time, the length of the name with its
        // zero and of the contents, and the checksum.
        let (mode, changed, name_length, size, sum, rounded) = match magic.as_slice() {
            b"070701" | b"070702" => {
                let head = self.exactly(104)?;
                let field = |index: usize| {
                    number(head.get(index * 8..index * 8 + 8).ok_or(Failed::Damaged)?, 16)
                };
                let sum = if magic.ends_with(b"2") { Some(field(12)? as u32) } else { None };
                (field(1)?, field(5)?, field(11)?, field(6)?, sum, true)
            }
            b"070707" => {
                let head = self.exactly(70)?;
                let field =
                    |from: usize, to: usize| number(head.get(from..to).ok_or(Failed::Damaged)?, 8);
                (field(12, 18)?, field(42, 53)?, field(53, 59)?, field(59, 70)?, None, false)
            }
            _ => return Err(Failed::Damaged),
        };
        if name_length == 0 || name_length > NAME_MOST {
            return Err(Failed::Damaged);
        }
        let mut path = self.exactly(name_length as usize)?;
        path.pop();
        // The new form rounds header and name, and contents, to four bytes.
        let pad = |length: u64| if rounded { length.wrapping_neg() % 4 } else { 0 };
        pass(&mut self.stream, pad(110 + name_length))?;
        if path == LAST {
            self.ended = true;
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
        Ok(Some(Thing {
            unicode: str::from_utf8(&path).is_ok(),
            path,
            runs: what == What::File && mode & 0o111 != 0,
            what,
            size: Some(size),
            changed: i64::try_from(changed).ok(),
            locked: false,
        }))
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
