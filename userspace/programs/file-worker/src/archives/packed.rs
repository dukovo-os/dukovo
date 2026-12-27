// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Streams that are packed: gzip, bzip2, xz, LZMA, Zstandard and LZ4. A
//! packed file that holds no tar file is an archive of one thing.

use std::io::{self, Chain, Cursor, Read};

use lzma_rust2::{LzmaReader, XzReader};
use ruzstd::decoding::errors::FrameDecoderError;
use ruzstd::decoding::{FrameDecoder, StreamingDecoder};

use super::{Failed, Stream, Thing, WINDOW_MOST, fill, pass};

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

    /// What the packed file `name` is called without its ending.
    pub fn held(self, name: &str) -> String {
        let small = name.to_ascii_lowercase();
        let held = self.endings().iter().find_map(|(ending, instead)| {
            let stem = name.get(..small.strip_suffix(ending)?.len())?;
            (!stem.is_empty()).then(|| format!("{stem}{instead}"))
        });
        held.unwrap_or_else(|| name.to_owned())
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
    let (from, magic) = frame(from)?;
    Ok(Box::new(Zstd { decoder: Some(decoder(magic, from)?) }))
}

/// A stream of Zstandard's frames: what several programs packed at once,
/// or files that were joined, have more than one.
struct Zstd {
    /// The frame at hand; none after the last.
    decoder: Option<Frame>,
}

type Frame = StreamingDecoder<Chain<Cursor<Vec<u8>>, Box<dyn Read>>, FrameDecoder>;

fn decoder(magic: Vec<u8>, from: Box<dyn Read>) -> Result<Frame, Failed> {
    let from = Cursor::new(magic).chain(from);
    match StreamingDecoder::new_with_max_window_size(from, WINDOW_MOST) {
        Ok(decoder) => Ok(decoder),
        Err(FrameDecoderError::WindowSizeTooBig { .. }) => Err(Failed::TooLarge),
        Err(_) => Err(Failed::Damaged),
    }
}

/// Reads the four bytes a frame begins with, none at the end of the stream,
/// and passes over frames that hold something else (RFC 8878, 3.1.2).
fn frame(mut from: Box<dyn Read>) -> Result<(Box<dyn Read>, Vec<u8>), Failed> {
    loop {
        let mut magic = vec![0; 4];
        let count = fill(&mut from, &mut magic)?;
        magic.truncate(count);
        if magic.get(1..) != Some(b"\x2a\x4d\x18") || magic[0] & 0xf0 != 0x50 {
            return Ok((from, magic));
        }
        let mut length = [0; 4];
        fill(&mut from, &mut length)?;
        pass(&mut from, u32::from_le_bytes(length).into())?;
    }
}

impl Read for Zstd {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        while let Some(decoder) = &mut self.decoder {
            let count = decoder.read(into)?;
            if count > 0 || into.is_empty() {
                return Ok(count);
            }
            // The decoder leaves it to its caller to compare the sums.
            let said = decoder.decoder.get_checksum_from_data();
            if said.is_some() && said != decoder.decoder.get_calculated_checksum() {
                return Err(io::ErrorKind::InvalidData.into());
            }
            let from = self.decoder.take().map(|decoder| decoder.into_inner().into_inner().1);
            let Some(from) = from else { break };
            let (from, magic) = frame(from)?;
            if !magic.is_empty() {
                self.decoder = Some(self::decoder(magic, from)?);
            }
        }
        Ok(0)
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
        let path = method.held(name).into_bytes();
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

impl Stream for Alone {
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
