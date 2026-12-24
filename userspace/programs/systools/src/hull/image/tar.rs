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
//!
//! [`Writer`] writes such an archive, for a checkpoint file that is checked
//! entry by entry and written anew.

use std::ffi::OsString;
use std::io::{self, Read, Write};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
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

/// The bytes of a header's name, its ids and its size.
const NAME_FIELD: usize = 100;
const ID_FIELD: usize = 8;
const SIZE_FIELD: usize = 12;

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
        let (mut long_name, mut long_link) = (None, None);
        loop {
            let Some(block) = self.read_block()? else {
                return Ok(None);
            };
            let kind = block[156];
            let size = number(&block[124..136])?;
            match kind {
                // The last pax header before an entry is the one that
                // counts, as in Go's archive/tar, which also bounds what an
                // archive of headers alone can make the reader hold.
                TYPE_PAX => {
                    let body = self.read_meta(size)?;
                    extra = Extra::default();
                    extra.apply_pax(&body)?;
                }
                TYPE_LONG_NAME => long_name = Some(trim_nul(self.read_meta(size)?)),
                TYPE_LONG_LINK => long_link = Some(trim_nul(self.read_meta(size)?)),
                TYPE_PAX_GLOBAL => {
                    self.read_meta(size)?;
                }
                TYPE_SPARSE => return Err(sparse_error()),
                _ => {
                    extra.name = long_name.or(extra.name);
                    extra.link = long_link.or(extra.link);
                    return self.finish_header(&block, kind, size, extra).map(Some);
                }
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
        // Go refuses a size past what it can count, and a reader that took
        // one would see other entries in the archive than a scanner does.
        let size = extra.size.unwrap_or(size);
        if i64::try_from(size).is_err() {
            return Err(invalid("a size in a tar header is too large"));
        }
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

/// A tar archive being written: ustar, with a pax header before an entry
/// that ustar has no room for (a long name, 8 GiB and more, an id above
/// 2097151).
pub(crate) struct Writer<W> {
    out: W,
}

impl<W: Write> Writer<W> {
    pub(crate) fn new(out: W) -> Writer<W> {
        Writer { out }
    }

    /// Writes `header`, but for its link, device numbers and extended
    /// attributes, and the `size` bytes that `body` gives.
    ///
    /// # Errors
    ///
    /// Fails when `body` gives another number of bytes than `size`, or it
    /// or the output fails.
    pub(crate) fn entry(
        &mut self,
        header: &Header,
        body: &mut dyn FnMut(&mut dyn Write) -> io::Result<()>,
    ) -> io::Result<()> {
        let extra = pax_records(header);
        if !extra.is_empty() {
            let block = header_block(b"PaxHeader", TYPE_PAX, 0o600, 0, 0, extra.len() as u64, 0);
            self.out.write_all(&block)?;
            self.out.write_all(&extra)?;
            self.pad(extra.len() as u64)?;
        }
        self.out.write_all(&header_block(
            header.name.as_bytes(),
            header.kind,
            header.mode,
            header.uid,
            header.gid,
            header.size,
            header.modified.as_secs(),
        ))?;
        let mut counted = Counted { out: &mut self.out, count: 0 };
        body(&mut counted)?;
        if counted.count != header.size {
            return Err(invalid(format!(
                "{} has {} bytes, and its header says {}",
                header.name.display(),
                counted.count,
                header.size
            )));
        }
        self.pad(header.size)
    }

    /// Ends the archive with its two empty blocks and gives back the output.
    ///
    /// # Errors
    ///
    /// Fails when the output does.
    pub(crate) fn finish(mut self) -> io::Result<W> {
        self.out.write_all(&[0; 2 * BLOCK])?;
        self.out.flush()?;
        Ok(self.out)
    }

    /// Fills the last block of `size` bytes with zeros.
    fn pad(&mut self, size: u64) -> io::Result<()> {
        let over = (size % BLOCK as u64) as usize;
        self.out.write_all(&[0; BLOCK][..(BLOCK - over) % BLOCK])
    }
}

/// An output that counts the bytes written to it.
struct Counted<'a> {
    out: &'a mut dyn Write,
    count: u64,
}

impl Write for Counted<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let count = self.out.write(bytes)?;
        self.count += count as u64;
        Ok(count)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.out.flush()
    }
}

/// The most a header field of `width` bytes holds: octal digits and a NUL.
fn field_max(width: usize) -> u64 {
    (1 << (3 * (width - 1))) - 1
}

/// The pax records for what `header`'s ustar fields have no room for.
fn pax_records(header: &Header) -> Vec<u8> {
    let name = header.name.as_bytes();
    let mut records = Vec::new();
    if name.len() > NAME_FIELD {
        pax_record(&mut records, "path", name);
    }
    for (key, value, width) in [
        ("size", header.size, SIZE_FIELD),
        ("uid", u64::from(header.uid), ID_FIELD),
        ("gid", u64::from(header.gid), ID_FIELD),
    ] {
        if value > field_max(width) {
            pax_record(&mut records, key, value.to_string().as_bytes());
        }
    }
    records
}

/// Adds the record `LENGTH KEY=VALUE\n`, whose length counts its own digits.
fn pax_record(records: &mut Vec<u8>, key: &str, value: &[u8]) {
    let rest = key.len() + value.len() + " =\n".len();
    let mut length = rest;
    while length != rest + length.to_string().len() {
        length = rest + length.to_string().len();
    }
    records.extend_from_slice(format!("{length} {key}=").as_bytes());
    records.extend_from_slice(value);
    records.push(b'\n');
}

/// A ustar header; a value that its field has no room for is cut short, as
/// the pax header before it gives the whole.
fn header_block(
    name: &[u8],
    kind: u8,
    mode: u32,
    uid: u32,
    gid: u32,
    size: u64,
    modified: u64,
) -> [u8; BLOCK] {
    let mut block = [0u8; BLOCK];
    let name = &name[..name.len().min(NAME_FIELD)];
    block[..name.len()].copy_from_slice(name);
    let mut octal = |at: usize, width: usize, value: u64| {
        let text = format!("{:0digits$o}", value.min(field_max(width)), digits = width - 1);
        block[at..at + width - 1].copy_from_slice(text.as_bytes());
    };
    octal(100, 8, u64::from(mode & 0o7777));
    octal(108, ID_FIELD, u64::from(uid));
    octal(116, ID_FIELD, u64::from(gid));
    octal(124, SIZE_FIELD, size);
    octal(136, 12, modified);
    block[156] = kind;
    block[257..265].copy_from_slice(b"ustar\x0000");
    block[148..156].fill(b' ');
    let sum: u64 = block.iter().map(|&byte| u64::from(byte)).sum();
    block[148..155].copy_from_slice(format!("{sum:06o}\0").as_bytes());
    block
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
                // A pax sparse file has the type of a plain one, and its
                // map is at the start of its bytes.
                other if other.starts_with("GNU.sparse.") => return Err(sparse_error()),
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

fn sparse_error() -> io::Error {
    invalid("a sparse file in a layer is not supported")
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

    /// An archive of pax headers with `records`, each before the next, and
    /// then the header of the file `f`.
    fn headed(records: &[&[(&str, &[u8])]]) -> Vec<u8> {
        let mut bytes = Vec::new();
        for header in records {
            let mut body = Vec::new();
            for (key, value) in *header {
                pax_record(&mut body, key, value);
            }
            bytes.extend(header_block(b"pax", TYPE_PAX, 0o644, 0, 0, body.len() as u64, 0));
            bytes.extend(&body);
            bytes.resize(bytes.len().next_multiple_of(BLOCK), 0);
        }
        bytes.extend(header_block(b"f", TYPE_FILE, 0o644, 0, 0, 0, 0));
        bytes
    }

    fn first_header(bytes: &[u8]) -> io::Result<Option<Header>> {
        Archive::new(bytes).next_header()
    }

    #[test]
    fn the_last_pax_header_before_an_entry_is_the_one_that_counts() {
        let bytes = headed(&[
            &[("SCHILY.xattr.user.first", b"1"), ("uid", b"7")],
            &[("SCHILY.xattr.user.second", b"2")],
        ]);
        let header = first_header(&bytes).unwrap().unwrap();
        assert_eq!(header.xattrs, [("user.second".to_string(), b"2".to_vec())]);
        assert_eq!(header.uid, 0);
    }

    #[test]
    fn a_pax_sparse_file_is_refused() {
        let bytes = headed(&[&[("GNU.sparse.major", b"1")]]);
        let refused = first_header(&bytes).unwrap_err();
        assert_eq!(refused.to_string(), "a sparse file in a layer is not supported");
    }

    #[test]
    fn a_size_past_what_go_reads_is_refused() {
        let bytes = headed(&[&[("size", b"18446744073709551615")]]);
        assert!(first_header(&bytes).is_err());
        let bytes = headed(&[&[("size", b"9223372036854775807")]]);
        assert!(first_header(&bytes).is_ok());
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

    fn plain(name: &str, kind: u8, size: u64) -> Header {
        Header {
            name: name.into(),
            link: OsString::new(),
            kind,
            mode: 0o640,
            uid: 1000,
            gid: 100,
            major: 0,
            minor: 0,
            size,
            modified: Duration::from_secs(1_700_000_000),
            xattrs: Vec::new(),
        }
    }

    #[test]
    fn what_is_written_reads_back_the_same() {
        let long = format!("volumes/{}.tar", "v".repeat(250));
        let bodies: [(Header, &[u8]); 4] = [
            (plain("checkpoint/", TYPE_DIR, 0), b""),
            (Header { uid: 4_000_000, ..plain(&long, TYPE_FILE, 5) }, b"bytes"),
            (plain(&"n".repeat(NAME_FIELD), TYPE_FILE, 512), &[7; 512]),
            (plain("last", TYPE_FILE, 513), &[8; 513]),
        ];
        let mut writer = Writer::new(Vec::new());
        for (header, body) in &bodies {
            writer.entry(header, &mut |out| out.write_all(body)).unwrap();
        }
        let bytes = writer.finish().unwrap();
        assert!(bytes.len().is_multiple_of(BLOCK));
        let mut archive = Archive::new(bytes.as_slice());
        for (wanted, wanted_body) in &bodies {
            let read = archive.next_header().unwrap().unwrap();
            assert_eq!(
                (&read.name, read.kind, read.mode, read.uid, read.gid, read.size, read.modified),
                (
                    &wanted.name,
                    wanted.kind,
                    wanted.mode,
                    wanted.uid,
                    wanted.gid,
                    wanted.size,
                    wanted.modified
                )
            );
            let mut body = Vec::new();
            archive.copy_body(&mut body).unwrap();
            assert_eq!(body, *wanted_body);
        }
        assert!(archive.next_header().unwrap().is_none());
    }

    #[test]
    fn a_body_of_another_size_than_its_header_says_is_refused() {
        for size in [4, 6] {
            let mut writer = Writer::new(Vec::new());
            let wrong = writer
                .entry(&plain("x", TYPE_FILE, size), &mut |out| out.write_all(b"bytes"))
                .unwrap_err();
            assert_eq!(wrong.to_string(), format!("x has 5 bytes, and its header says {size}"));
        }
    }

    #[test]
    fn a_size_of_8_gib_is_a_pax_record_whose_length_counts_itself() {
        let big = plain("big", TYPE_FILE, 1 << 33);
        assert_eq!(pax_records(&big), b"19 size=8589934592\n");
        assert_eq!(pax_records(&plain("big", TYPE_FILE, (1 << 33) - 1)), b"");
        let mut extra = Extra::default();
        extra.apply_pax(&pax_records(&big)).unwrap();
        assert_eq!(extra.size, Some(1 << 33));
        for name in ["n".repeat(101), "n".repeat(990)] {
            let mut extra = Extra::default();
            extra.apply_pax(&pax_records(&plain(&name, TYPE_FILE, 0))).unwrap();
            assert_eq!(extra.name.as_deref(), Some(name.as_bytes()));
        }
    }
}
