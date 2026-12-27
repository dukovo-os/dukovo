// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! RPM packages: a lead of old, two headers of tags, and the files as a
//! packed CPIO stream, which is what is shown.

use std::fs::File;
use std::io::Read;
use std::rc::Rc;

use super::{Failed, Section, Source, bytes_at, little, packed};

const LEAD: u64 = 96;

/// Where the header at `at` ends: it says how many entries its index has
/// and how many bytes their values.
fn header_end(file: &File, at: u64) -> Result<u64, Failed> {
    let start = bytes_at(file, at, 16)?;
    if !start.starts_with(&[0x8e, 0xad, 0xe8, 0x01]) {
        return Err(Failed::Damaged);
    }
    let number = |from| little::<4>(&start, from).map(|number| (number as u32).swap_bytes());
    let length = u64::from(number(8)?) * 16 + u64::from(number(12)?);
    at.checked_add(16 + length).ok_or(Failed::Damaged)
}

/// The CPIO stream of the package.
pub fn payload(file: &Rc<Source>, length: u64) -> Result<Box<dyn Read>, Failed> {
    // The first header, of signatures, is rounded up to eight bytes.
    let second = header_end(file, LEAD)?.checked_next_multiple_of(8).ok_or(Failed::Damaged)?;
    let at = header_end(file, second)?;
    let left = length.checked_sub(at).ok_or(Failed::Damaged)?;
    let start = bytes_at(file, at, usize::try_from(left.min(8)).map_err(|_| Failed::Damaged)?)?;
    let stored = Box::new(Section::new(file, at, left));
    match packed::Method::of(&start) {
        Some(method) => method.unpack(stored),
        None if start.starts_with(b"0707") => Ok(stored),
        // What is left is LZMA, which has no magic bytes.
        None => packed::Method::Lzma.unpack(stored),
    }
}
