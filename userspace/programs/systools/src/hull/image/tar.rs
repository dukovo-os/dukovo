// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A reader for the tar archives that hold image layers: ustar, with the
//! GNU long name and long link entries and the pax extended headers
//! (long names, big numbers, times and `SCHILY.xattr.` attributes) that layers
//! from Docker, Buildah and Podman use. Sparse files are refused.
//!
//! The reader goes entry by entry and never holds a file's bytes: the
//! caller copies them out with [`Archive::copy_body`], or leaves them and
//! the next call skips them.

use std::ffi::OsString;
use std::io::{self, Read, Write};
use std::os::unix::ffi::OsStringExt;
use std::time::Duration;

const BLOCK: usize = 512;

/// The most bytes of a pax header or a GNU long name that the reader
/// takes, as a sane archive has a few thousand at most.
const META_MAX: u64 = 1 << 20;

pub(crate) const TYPE_FILE: u8 = b'0';
pub(crate) const TYPE_FILE_OLD: u8 = 0;
pub(crate) const TYPE_LINK: u8 = b'1';
pub(crate) const TYPE_SYMLINK: u8 = b'2';
pub(crate) const TYPE_CHAR: u8 = b'3';
pub(crate) const TYPE_BLOCK: u8 = b'4';
pub(crate) const TYPE_DIR: u8 = b'5';
pub(crate) const TYPE_PIPE: u8 = b'6';
const TYPE_PAX: u8 = b'x';
const TYPE_PAX_GLOBAL: u8 = b'g';
const TYPE_LONG_NAME: u8 = b'L';
const TYPE_LONG_LINK: u8 = b'K';
const TYPE_SPARSE: u8 = b'S';

/// The prefix of the pax keys that carry extended attributes.
const XATTR_PREFIX: &str = "SCHILY.xattr.";

/// One entry's header, with the long names and pax records applied.
#[derive(Debug)]
pub(crate) struct Header {
    pub name: OsString,
    /// The target of a link or symbolic link.
    pub link: OsString,
    pub kind: u8,
    /// The permission bits and the special ones.
    pub mode: u32,
    pub uid: u32,
    pub gid: u32,
    pub major: u32,
    pub minor: u32,
    pub size: u64,
    /// When the entry was last changed, since 1970: zero for a time before it.
    pub modified: Duration,
    pub xattrs: Vec<(String, Vec<u8>)>,
}

/// What the pax and GNU entries before a header change in it.
#[derive(Default)]
struct Extra {
    name: Option<Vec<u8>>,
    link: Option<Vec<u8>>,
    size: Option<u64>,
    uid: Option<u64>,
    gid: Option<u64>,
    major: Option<u64>,
    minor: Option<u64>,
    modified: Option<Duration>,
    xattrs: Vec<(String, Vec<u8>)>,
}

/// A tar archive being read.
pub(crate) struct Archive<R> {
    input: R,
    body_left: u64,
    padding_left: u64,
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

impl<R: Read> Archive<R> {
    pub(crate) fn new(input: R) -> Archive<R> {
        Archive { input, body_left: 0, padding_left: 0 }
    }

    /// The next entry's header, or `None` at the archive's end.
    ///
    /// # Errors
    ///
    /// Fails when the archive is cut short or damaged, or holds a sparse
    /// file.
    pub(crate) fn next_header(&mut self) -> io::Result<Option<Header>> {
        self.skip(self.body_left + self.padding_left)?;
        self.body_left = 0;
        self.padding_left = 0;
        let mut extra = Extra::default();
        loop {
            let Some(block) = self.read_block()? else {
                return Ok(None);
            };
            let kind = block[156];
            let size = number(&block[124..136])?;
            match kind {
                TYPE_PAX => {
                    let body = self.read_meta(size)?;
                    extra.apply_pax(&body)?;
                }
                TYPE_LONG_NAME => extra.name = Some(trim_nul(self.read_meta(size)?)),
                TYPE_LONG_LINK => extra.link = Some(trim_nul(self.read_meta(size)?)),
                TYPE_PAX_GLOBAL => {
                    self.read_meta(size)?;
                }
                TYPE_SPARSE => return Err(invalid("a sparse file in a layer is not supported")),
                _ => return self.finish_header(&block, kind, size, extra).map(Some),
            }
        }
    }

    fn finish_header(
        &mut self,
        block: &[u8; BLOCK],
        kind: u8,
        size: u64,
        extra: Extra,
    ) -> io::Result<Header> {
        let mut name = field(&block[0..100]).to_vec();
        if &block[257..263] == b"ustar\0" {
            let prefix = field(&block[345..500]);
            if !prefix.is_empty() {
                name = [prefix, b"/", &name].concat();
            }
        }
        let size = extra.size.unwrap_or(size);
        let small = |value: Option<u64>, at: std::ops::Range<usize>| -> io::Result<u32> {
            let value = match value {
                Some(value) => value,
                None => number(&block[at])?,
            };
            u32::try_from(value).map_err(|_| invalid("an owner or device number is too large"))
        };
        let header = Header {
            name: OsString::from_vec(extra.name.unwrap_or(name)),
            link: OsString::from_vec(
                extra.link.unwrap_or_else(|| field(&block[157..257]).to_vec()),
            ),
            kind,
            mode: u32::try_from(number(&block[100..108])? & 0o7777).unwrap_or(0),
            uid: small(extra.uid, 108..116)?,
            gid: small(extra.gid, 116..124)?,
            major: small(extra.major, 329..337)?,
            minor: small(extra.minor, 337..345)?,
            size,
            modified: match extra.modified {
                Some(modified) => modified,
                None => header_time(&block[136..148])?,
            },
            xattrs: extra.xattrs,
        };
        // Links, directories, devices and pipes carry no bytes whatever
        // their size field says, as in Go's archive/tar, which
        // containers/storage reads layers with.
        let header_only = matches!(
            kind,
            TYPE_LINK | TYPE_SYMLINK | TYPE_DIR | TYPE_CHAR | TYPE_BLOCK | TYPE_PIPE
        );
        self.body_left = if header_only { 0 } else { size };
        self.padding_left = (BLOCK as u64 - self.body_left % BLOCK as u64) % BLOCK as u64;
        Ok(header)
    }

    /// Copies the current entry's bytes to `out`.
    ///
    /// # Errors
    ///
    /// Fails when the archive ends inside the bytes or `out` fails.
    pub(crate) fn copy_body(&mut self, out: &mut dyn Write) -> io::Result<()> {
        let copied = io::copy(&mut (&mut self.input).take(self.body_left), out)?;
        if copied != self.body_left {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        self.body_left = 0;
        Ok(())
    }

    /// Gives back the input, which the caller reads to its end so that a
    /// digest over it covers the bytes after the two empty blocks.
    pub(crate) fn into_inner(self) -> R {
        self.input
    }

    fn skip(&mut self, count: u64) -> io::Result<()> {
        let skipped = io::copy(&mut (&mut self.input).take(count), &mut io::sink())?;
        if skipped != count {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        Ok(())
    }

    /// The next 512-byte block, or `None` at the end: a clean end of
    /// input, or the first of the two empty blocks that end an archive.
    fn read_block(&mut self) -> io::Result<Option<[u8; BLOCK]>> {
        let mut block = [0u8; BLOCK];
        let mut have = 0;
        while have < BLOCK {
            match self.input.read(&mut block[have..])? {
                0 if have == 0 => return Ok(None),
                0 => return Err(io::ErrorKind::UnexpectedEof.into()),
                count => have += count,
            }
        }
        if block.iter().all(|&byte| byte == 0) {
            return Ok(None);
        }
        let stored = number(&block[148..156])?;
        let sum: u64 = block
            .iter()
            .enumerate()
            .map(
                |(at, &byte)| {
                    if (148..156).contains(&at) { u64::from(b' ') } else { u64::from(byte) }
                },
            )
            .sum();
        if stored != sum {
            return Err(invalid("a tar header's checksum is wrong"));
        }
        Ok(Some(block))
    }

    /// The body of a pax or GNU entry, which the archive pads as any other.
    fn read_meta(&mut self, size: u64) -> io::Result<Vec<u8>> {
        if size > META_MAX {
            return Err(invalid("a tar extension header is too long"));
        }
        let mut body = Vec::new();
        let read = (&mut self.input).take(size).read_to_end(&mut body)?;
        if read as u64 != size {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        self.skip((BLOCK as u64 - size % BLOCK as u64) % BLOCK as u64)?;
        Ok(body)
    }
}

impl Extra {
    /// Applies pax records, each `LENGTH KEY=VALUE\n` with the length of
    /// the whole record in decimal.
    fn apply_pax(&mut self, mut body: &[u8]) -> io::Result<()> {
        while !body.is_empty() {
            let space = body.iter().position(|&byte| byte == b' ').ok_or_else(pax_error)?;
            let length: usize = std::str::from_utf8(&body[..space])
                .ok()
                .and_then(|text| text.parse().ok())
                .ok_or_else(pax_error)?;
            if length <= space + 1 || length > body.len() || body[length - 1] != b'\n' {
                return Err(pax_error());
            }
            let record = &body[space + 1..length - 1];
            body = &body[length..];
            let equals = record.iter().position(|&byte| byte == b'=').ok_or_else(pax_error)?;
            let (key, value) = (&record[..equals], &record[equals + 1..]);
            let key = String::from_utf8_lossy(key);
            let numeric = || std::str::from_utf8(value).ok().and_then(|text| text.parse().ok());
            match key.as_ref() {
                "path" => self.name = Some(value.to_vec()),
                "linkpath" => self.link = Some(value.to_vec()),
                "size" => self.size = Some(numeric().ok_or_else(pax_error)?),
                "uid" => self.uid = Some(numeric().ok_or_else(pax_error)?),
                "gid" => self.gid = Some(numeric().ok_or_else(pax_error)?),
                "devmajor" => self.major = Some(numeric().ok_or_else(pax_error)?),
                "devminor" => self.minor = Some(numeric().ok_or_else(pax_error)?),
                "mtime" => self.modified = Some(pax_time(value).ok_or_else(pax_error)?),
                other => {
                    if let Some(name) = other.strip_prefix(XATTR_PREFIX) {
                        self.xattrs.push((name.to_string(), value.to_vec()));
                    }
                }
            }
        }
        Ok(())
    }
}

/// A pax time, `SECONDS` or `SECONDS.FRACTION` of a second, which may be
/// negative for a time before 1970 and then is zero. `None` when the text
/// is not a time.
fn pax_time(value: &[u8]) -> Option<Duration> {
    let text = std::str::from_utf8(value).ok()?;
    if text.starts_with('-') {
        return Some(Duration::ZERO);
    }
    let (seconds, fraction) = text.split_once('.').unwrap_or((text, ""));
    if !fraction.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    // Places past nanoseconds mean nothing to the filesystem.
    let nanos: String = fraction.chars().chain(std::iter::repeat('0')).take(9).collect();
    Some(Duration::new(seconds.parse().ok()?, nanos.parse().ok()?))
}

/// The header's modification time field, which an archiver with a time
/// before 1970 writes as a negative binary number: that is zero here.
fn header_time(bytes: &[u8]) -> io::Result<Duration> {
    if bytes[0] & 0xc0 == 0xc0 {
        return Ok(Duration::ZERO);
    }
    Ok(Duration::from_secs(number(bytes)?))
}

fn pax_error() -> io::Error {
    invalid("a tar pax header is damaged")
}

/// A name field up to its first NUL.
fn field(bytes: &[u8]) -> &[u8] {
    let end = bytes.iter().position(|&byte| byte == 0).unwrap_or(bytes.len());
    &bytes[..end]
}

fn trim_nul(mut bytes: Vec<u8>) -> Vec<u8> {
    while bytes.last() == Some(&0) {
        bytes.pop();
    }
    bytes
}

/// A numeric field: octal text ended by a space or a NUL, or, when its
/// first byte has the high bit, a big-endian binary number after it.
fn number(bytes: &[u8]) -> io::Result<u64> {
    if bytes[0] & 0x80 != 0 {
        if bytes[0] & 0x40 != 0 {
            return Err(invalid("a negative number in a tar header"));
        }
        let mut value = u64::from(bytes[0] & 0x3f);
        for &byte in &bytes[1..] {
            value = value
                .checked_mul(256)
                .ok_or_else(|| invalid("a number in a tar header is too large"))?
                | u64::from(byte);
        }
        return Ok(value);
    }
    let text: Vec<u8> = bytes
        .iter()
        .copied()
        .skip_while(|&byte| byte == b' ')
        .take_while(|&byte| byte != b' ' && byte != 0)
        .collect();
    if text.is_empty() {
        return Ok(0);
    }
    let text =
        std::str::from_utf8(&text).map_err(|_| invalid("a number in a tar header is damaged"))?;
    u64::from_str_radix(text, 8).map_err(|_| invalid("a number in a tar header is damaged"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_octal_text_or_big_endian_binary() {
        assert_eq!(number(b"0000644\0").unwrap(), 0o644);
        assert_eq!(number(b"   644 \0").unwrap(), 0o644);
        assert_eq!(number(b"\0\0\0\0\0\0\0\0").unwrap(), 0);
        assert_eq!(number(&[0x80, 0, 0, 0, 0, 0x3d, 0x09, 0x00]).unwrap(), 4_000_000);
        assert!(number(&[0xff; 8]).is_err());
        assert!(number(b"12x\0").is_err());
    }

    #[test]
    fn a_pax_record_must_say_its_own_length() {
        let mut extra = Extra::default();
        extra.apply_pax(b"12 uid=1000\n").unwrap();
        assert_eq!(extra.uid, Some(1000));
        assert!(Extra::default().apply_pax(b"11 uid=1000\n").is_err());
        assert!(Extra::default().apply_pax(b"uid=1000\n").is_err());
    }

    #[test]
    fn a_pax_time_has_seconds_and_a_fraction_and_none_before_1970() {
        assert_eq!(pax_time(b"1700000000"), Some(Duration::from_secs(1_700_000_000)));
        assert_eq!(pax_time(b"12.5"), Some(Duration::new(12, 500_000_000)));
        assert_eq!(pax_time(b"12.123456789999"), Some(Duration::new(12, 123_456_789)));
        assert_eq!(pax_time(b"-5.25"), Some(Duration::ZERO));
        assert_eq!(pax_time(b"12.x"), None);
        assert_eq!(pax_time(b"soon"), None);
    }

    #[test]
    fn a_header_time_before_1970_is_zero() {
        assert_eq!(header_time(b"00000001000\0").unwrap(), Duration::from_secs(0o1000));
        assert_eq!(header_time(&[0xff; 12]).unwrap(), Duration::ZERO);
    }

    #[test]
    fn an_archive_cut_short_is_an_error() {
        let mut archive = Archive::new(&[1u8; 100][..]);
        assert!(archive.next_header().is_err());
    }
}
