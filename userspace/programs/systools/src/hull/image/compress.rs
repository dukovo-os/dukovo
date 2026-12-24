// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a layer's media type says of its bytes: whether they are
//! compressed, and the readers that undo it. Gzip is deflate (miniz_oxide)
//! in RFC 1952's framing, read here; zstd is the zstd crate's. Neither
//! checks its own checksum: the blob's digest and the layer's diff id,
//! which the unpacking checks, cover every byte.

use std::io::{self, BufRead, Read};

use miniz_oxide::inflate::stream::{InflateState, inflate};
use miniz_oxide::{DataFormat, MZError, MZFlush, MZStatus};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Compression {
    None,
    Gzip,
    Zstd,
}

/// How the layer of media type `media_type` is compressed, or `None` for
/// a type that is not a layer's: the OCI and Docker v2 ones.
pub(crate) fn of_media_type(media_type: &str) -> Option<Compression> {
    match media_type {
        "application/vnd.oci.image.layer.v1.tar"
        | "application/vnd.docker.image.rootfs.diff.tar" => Some(Compression::None),
        "application/vnd.oci.image.layer.v1.tar+gzip"
        | "application/vnd.docker.image.rootfs.diff.tar.gzip" => Some(Compression::Gzip),
        "application/vnd.oci.image.layer.v1.tar+zstd" => Some(Compression::Zstd),
        _ => None,
    }
}

/// How the bytes that start `input` are compressed: gzip and zstd have
/// magic numbers, and anything else is taken for a plain tar. Nothing is
/// consumed.
///
/// # Errors
///
/// Fails when `input` cannot be read.
pub(crate) fn sniff<R: BufRead>(input: &mut R) -> io::Result<Compression> {
    let head = input.fill_buf()?;
    Ok(if head.starts_with(&[0x1f, 0x8b]) {
        Compression::Gzip
    } else if head.starts_with(&[0x28, 0xb5, 0x2f, 0xfd]) {
        Compression::Zstd
    } else {
        Compression::None
    })
}

/// A reader of the uncompressed bytes of `input`.
///
/// # Errors
///
/// Fails when the zstd decoder cannot start.
pub(crate) fn reader<'a, R: BufRead + 'a>(
    input: R,
    how: Compression,
) -> io::Result<Box<dyn Read + 'a>> {
    Ok(match how {
        Compression::None => Box::new(input),
        Compression::Gzip => Box::new(Gunzip::new(input)),
        Compression::Zstd => Box::new(zstd::stream::read::Decoder::with_buffer(input)?),
    })
}

/// The longest file name or comment of a gzip header, with its NUL.
const GZIP_TEXT_MAX: usize = 1 << 16;

enum Stage {
    Header,
    Body,
    Trailer,
}

/// A gzip file's members, one after the other, inflated as they are read.
struct Gunzip<R> {
    input: R,
    state: Box<InflateState>,
    stage: Stage,
    members: u32,
}

impl<R: BufRead> Gunzip<R> {
    fn new(input: R) -> Gunzip<R> {
        Gunzip {
            input,
            state: InflateState::new_boxed(DataFormat::Raw),
            stage: Stage::Header,
            members: 0,
        }
    }

    /// Reads one member's header, RFC 1952 section 2.3, and gives its
    /// deflate stream a new state.
    fn read_header(&mut self) -> io::Result<()> {
        let mut fixed = [0u8; 10];
        self.input.read_exact(&mut fixed)?;
        if fixed[..3] != [0x1f, 0x8b, 8] {
            return Err(damaged("it is not gzip's deflate format"));
        }
        let flags = fixed[3];
        if flags & 0x04 != 0 {
            let mut length = [0u8; 2];
            self.input.read_exact(&mut length)?;
            let length = u64::from(u16::from_le_bytes(length));
            skip(&mut self.input, length)?;
        }
        for name_flag in [0x08, 0x10] {
            if flags & name_flag != 0 {
                skip_text(&mut self.input)?;
            }
        }
        if flags & 0x02 != 0 {
            skip(&mut self.input, 2)?;
        }
        self.state.reset(DataFormat::Raw);
        self.members += 1;
        Ok(())
    }
}

fn damaged(why: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("a gzip layer is damaged: {why}"))
}

/// Passes over a file name or a comment of a gzip header, up to its NUL,
/// without keeping it.
fn skip_text<R: BufRead>(input: &mut R) -> io::Result<()> {
    let mut left = GZIP_TEXT_MAX;
    loop {
        let buffered = input.fill_buf()?;
        if buffered.is_empty() {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        let end = buffered.iter().position(|&byte| byte == 0);
        let count = end.map_or(buffered.len(), |at| at + 1);
        input.consume(count);
        left = left
            .checked_sub(count)
            .ok_or_else(|| damaged("a name or comment in its header does not end"))?;
        if end.is_some() {
            return Ok(());
        }
    }
}

fn skip<R: Read>(input: &mut R, count: u64) -> io::Result<()> {
    if io::copy(&mut input.take(count), &mut io::sink())? != count {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    Ok(())
}

impl<R: BufRead> Read for Gunzip<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        loop {
            match self.stage {
                Stage::Header => {
                    if self.members > 0 && self.input.fill_buf()?.is_empty() {
                        return Ok(0);
                    }
                    self.read_header()?;
                    self.stage = Stage::Body;
                }
                Stage::Body => {
                    let input = self.input.fill_buf()?;
                    let ended = input.is_empty();
                    // Never MZFlush::Finish: miniz_oxide takes it to mean the
                    // output buffer holds everything that is left.
                    let result = inflate(&mut self.state, input, buf, MZFlush::None);
                    self.input.consume(result.bytes_consumed);
                    match result.status {
                        Ok(MZStatus::StreamEnd) => self.stage = Stage::Trailer,
                        Ok(_) => {}
                        Err(MZError::Buf) if ended => {
                            return Err(damaged("its bytes end too soon"));
                        }
                        Err(MZError::Buf) => {}
                        Err(_) => return Err(damaged("it does not inflate")),
                    }
                    if result.bytes_written > 0 {
                        return Ok(result.bytes_written);
                    }
                    if result.bytes_consumed == 0 && !ended && matches!(self.stage, Stage::Body) {
                        return Err(damaged("it does not inflate"));
                    }
                }
                Stage::Trailer => {
                    // The CRC-32 and the length of the member's bytes.
                    skip(&mut self.input, 8)?;
                    self.stage = Stage::Header;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_in_a_gzip_header_is_passed_over_up_to_a_limit() {
        let mut input: &[u8] = b"name\0rest";
        skip_text(&mut input).unwrap();
        assert_eq!(input, b"rest");
        let endless = vec![b'n'; GZIP_TEXT_MAX + 1];
        let refused = skip_text(&mut endless.as_slice()).unwrap_err();
        assert!(refused.to_string().contains("does not end"), "{refused}");
        assert!(skip_text(&mut &b"cut"[..]).is_err());
    }
}
