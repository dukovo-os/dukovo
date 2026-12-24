// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Streams that are packed: gzip, bzip2, xz, LZMA, Zstandard and LZ4. A
//! packed file that holds no tar file is an archive of one thing.

use std::io::{self, Read};

use lzma_rust2::{LzmaReader, XzReader};

use super::{Failed, Reader, Thing, WINDOW_MOST};

/// What a stream is packed with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    Gzip,
    Bzip2,
    Xz,
    Lzma,
    Zstd,
    Lz4,
}

/// The decoders' limit of memory in KiB.
const WINDOW_KIB: u32 = (WINDOW_MOST >> 10) as u32;

impl Method {
    /// The method of a stream that begins with `start`; LZMA's cannot be
    /// told so.
    pub fn of(start: &[u8]) -> Option<Method> {
        [
            (&b"\x1f\x8b\x08"[..], Method::Gzip),
            (b"BZh", Method::Bzip2),
            (b"\xfd7zXZ\0", Method::Xz),
            (b"\x28\xb5\x2f\xfd", Method::Zstd),
            (b"\x04\x22\x4d\x18", Method::Lz4),
        ]
        .into_iter()
        .find_map(|(magic, method)| start.starts_with(magic).then_some(method))
    }

    /// The endings of a file's name that this method gives it.
    fn endings(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Method::Gzip => &[(".gz", ""), (".tgz", ".tar")],
            Method::Bzip2 => &[(".bz2", ""), (".tbz2", ".tar"), (".tbz", ".tar")],
            Method::Xz => &[(".xz", ""), (".txz", ".tar")],
            Method::Lzma => &[(".lzma", "")],
            Method::Zstd => &[(".zst", ""), (".tzst", ".tar")],
            Method::Lz4 => &[(".lz4", "")],
        }
    }

    /// What `from` holds.
    pub fn unpack(self, from: Box<dyn Read>) -> Result<Box<dyn Read>, Failed> {
        Ok(match self {
            Method::Gzip => Box::new(flate2::read::MultiGzDecoder::new(from)),
            Method::Bzip2 => Box::new(bzip2::read::MultiBzDecoder::new(from)),
            Method::Xz => Box::new(XzReader::new_mem_limit(from, true, WINDOW_KIB)),
            Method::Lzma => Box::new(LzmaReader::new_mem_limit(from, WINDOW_KIB, None)?),
            Method::Zstd => zstd(from)?,
            Method::Lz4 => Box::new(lz4_flex::frame::FrameDecoder::new(from)),
        })
    }
}

/// A Zstandard stream whose window is no larger than [`WINDOW_MOST`].
pub fn zstd(from: Box<dyn Read>) -> Result<Box<dyn Read>, Failed> {
    use ruzstd::decoding::StreamingDecoder;
    use ruzstd::decoding::errors::FrameDecoderError;
    match StreamingDecoder::new_with_max_window_size(from, WINDOW_MOST) {
        Ok(decoder) => Ok(Box::new(decoder)),
        Err(FrameDecoderError::WindowSizeTooBig { .. }) => Err(Failed::TooLarge),
        Err(_) => Err(Failed::Damaged),
    }
}

/// A packed file that is no tar file: one thing, called as the file is
/// without its ending.
pub struct Alone {
    thing: Option<Thing>,
    stream: Box<dyn Read>,
    /// Whether the thing was given out, and is what is read.
    given: bool,
}

impl Alone {
    pub fn new(name: &str, start: &[u8], method: Method, stream: Box<dyn Read>) -> Alone {
        let small = name.to_ascii_lowercase();
        let path = method.endings().iter().find_map(|(ending, instead)| {
            let stem = name.get(..small.strip_suffix(ending)?.len())?;
            (!stem.is_empty()).then(|| format!("{stem}{instead}"))
        });
        let path = path.unwrap_or_else(|| name.to_owned()).into_bytes();
        // Gzip says when the file it holds was changed, or 0.
        let changed = (method == Method::Gzip)
            .then(|| start.get(4..8)?.try_into().ok().map(u32::from_le_bytes))
            .flatten()
            .filter(|&time| time != 0)
            .map(i64::from);
        let thing = Thing { path, changed, ..Thing::default() };
        Alone { thing: Some(thing), stream, given: false }
    }
}

impl Reader for Alone {
    fn next(&mut self) -> Result<Option<Thing>, Failed> {
        let thing = self.thing.take();
        self.given = thing.is_some();
        Ok(thing)
    }

    fn read(&mut self, into: &mut [u8]) -> Result<usize, Failed> {
        if !self.given {
            return Ok(0);
        }
        loop {
            match self.stream.read(into) {
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                read => return Ok(read?),
            }
        }
    }
}
