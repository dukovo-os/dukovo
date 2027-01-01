// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The bytes of dukovo-font-index(5): the writer, and the reader that
//! checks every field before it trusts one (the crate's documentation
//! lays the file out).

use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

use crate::{Face, Index, IndexError, Style, VERSION};

const MAGIC: [u8; 8] = *b"DKFONTIX";
const HEADER: usize = 24;
const FACE: usize = 36;
const MONOSPACE: u8 = 1;

/// The order of faces in the file: by family, then style, weight, width,
/// file and number.
pub(crate) fn order(a: &Face, b: &Face) -> Ordering {
    (&a.family, a.style, a.weight, a.width, &a.file, a.index)
        .cmp(&(&b.family, b.style, b.weight, b.width, &b.file, b.index))
}

pub(crate) fn write(faces: &[Face]) -> Vec<u8> {
    let mut strings = Strings::default();
    let mut records = Vec::with_capacity(faces.len() * FACE);
    for face in faces {
        let scripts: Vec<u8> = face.scripts.iter().flatten().copied().collect();
        for bytes in [face.family.as_bytes(), file_name(&face.file).as_bytes(), &scripts] {
            let (start, length) = strings.add(bytes);
            records.extend_from_slice(&start.to_le_bytes());
            records.extend_from_slice(&length.to_le_bytes());
        }
        records.extend_from_slice(&face.index.to_le_bytes());
        records.extend_from_slice(&face.weight.to_le_bytes());
        records.extend_from_slice(&face.width.to_le_bytes());
        records.push(match face.style {
            Style::Normal => 0,
            Style::Italic => 1,
            Style::Oblique => 2,
        });
        records.push(if face.monospace { MONOSPACE } else { 0 });
        records.extend_from_slice(&[0, 0]);
    }
    let strings_length = count(strings.bytes.len());
    let body = [records, strings.bytes].concat();
    let mut bytes = Vec::with_capacity(HEADER + body.len());
    bytes.extend_from_slice(&MAGIC);
    bytes.extend_from_slice(&VERSION.to_le_bytes());
    bytes.extend_from_slice(&count(faces.len()).to_le_bytes());
    bytes.extend_from_slice(&strings_length.to_le_bytes());
    bytes.extend_from_slice(&crc32(&body).to_le_bytes());
    bytes.extend_from_slice(&body);
    bytes
}

/// A count the file keeps in 4 bytes. An index of four billion faces or
/// strings of 4 GiB would come from no font folder, and the reader refuses
/// what does not add up.
fn count(n: usize) -> u32 {
    u32::try_from(n).expect("a font index is far smaller than 4 GiB")
}

/// The file's path with its parts joined by `/`, as the file keeps it on
/// every host.
fn file_name(file: &Path) -> String {
    let parts: Vec<_> = file.components().map(|part| part.as_os_str().to_string_lossy()).collect();
    parts.join("/")
}

/// The strings of an index, each kept once.
#[derive(Default)]
struct Strings {
    bytes: Vec<u8>,
    /// Not a map that hashes, which asks the system for random numbers: the
    /// process that indexes a bundle's fonts as it is installed has none.
    starts: BTreeMap<Vec<u8>, u32>,
}

impl Strings {
    fn add(&mut self, string: &[u8]) -> (u32, u32) {
        let length = count(string.len());
        if let Some(&start) = self.starts.get(string) {
            return (start, length);
        }
        let start = count(self.bytes.len());
        self.bytes.extend_from_slice(string);
        self.starts.insert(string.to_vec(), start);
        (start, length)
    }
}

pub(crate) fn read(bytes: &[u8]) -> Result<Index, IndexError> {
    let header =
        bytes.get(..HEADER).ok_or(IndexError::Malformed("it is shorter than its header"))?;
    if header[..8] != MAGIC {
        return Err(IndexError::Malformed("it does not start as a font index does"));
    }
    let version = u32_at(header, 8);
    if version != VERSION {
        return Err(IndexError::Version(version));
    }
    let faces = usize::try_from(u32_at(header, 12)).map_err(|_| too_long())?;
    let strings = usize::try_from(u32_at(header, 16)).map_err(|_| too_long())?;
    let length = faces
        .checked_mul(FACE)
        .and_then(|records| records.checked_add(strings))
        .and_then(|body| body.checked_add(HEADER))
        .ok_or_else(too_long)?;
    if bytes.len() != length {
        return Err(IndexError::Malformed("its length is not the one its counts give"));
    }
    let body = &bytes[HEADER..];
    if crc32(body) != u32_at(header, 20) {
        return Err(IndexError::Malformed("its checksum does not match its contents"));
    }
    let (records, strings) = body.split_at(faces * FACE);
    let faces = records
        .as_chunks::<FACE>()
        .0
        .iter()
        .map(|record| face(record, strings))
        .collect::<Result<Vec<_>, _>>()?;
    if faces.windows(2).any(|pair| order(&pair[0], &pair[1]) != Ordering::Less) {
        return Err(IndexError::Malformed("its faces are out of order or listed twice"));
    }
    Ok(Index { faces })
}

fn too_long() -> IndexError {
    IndexError::Malformed("its counts are larger than any index")
}

fn face(record: &[u8], strings: &[u8]) -> Result<Face, IndexError> {
    let family = string(record, 0, strings)?;
    if family.is_empty() {
        return Err(IndexError::Malformed("a face has no family name"));
    }
    let file = relative_path(string(record, 8, strings)?)?;
    let scripts = scripts(string(record, 16, strings)?)?;
    let style = match record[32] {
        0 => Style::Normal,
        1 => Style::Italic,
        2 => Style::Oblique,
        _ => return Err(IndexError::Malformed("a face's style is not one the format knows")),
    };
    if record[33] & !MONOSPACE != 0 || record[34..36] != [0, 0] {
        return Err(IndexError::Malformed("a face sets bits the format keeps zero"));
    }
    Ok(Face {
        family: family.to_owned(),
        style,
        weight: u16_at(record, 28),
        width: u16_at(record, 30),
        scripts,
        file,
        index: u32_at(record, 24),
        monospace: record[33] & MONOSPACE != 0,
    })
}

/// The string whose start and length are at `at` in `record`.
fn string<'a>(record: &[u8], at: usize, strings: &'a [u8]) -> Result<&'a str, IndexError> {
    let start = usize::try_from(u32_at(record, at)).map_err(|_| too_long())?;
    let length = usize::try_from(u32_at(record, at + 4)).map_err(|_| too_long())?;
    let bytes = start
        .checked_add(length)
        .and_then(|end| strings.get(start..end))
        .ok_or(IndexError::Malformed("a string lies outside the strings"))?;
    std::str::from_utf8(bytes).map_err(|_| IndexError::Malformed("a string is not UTF-8"))
}

/// A file's path, which must stay inside the fonts folder: a reader joins
/// it to that folder and opens the result.
fn relative_path(name: &str) -> Result<PathBuf, IndexError> {
    let path = PathBuf::from(name);
    let inside = !name.is_empty()
        && name.split('/').all(|part| !part.is_empty() && part != "." && part != "..")
        && path.components().all(|part| matches!(part, Component::Normal(_)));
    if inside {
        Ok(path)
    } else {
        Err(IndexError::Malformed("a face's file is not a path inside the fonts folder"))
    }
}

fn scripts(tags: &str) -> Result<Vec<[u8; 4]>, IndexError> {
    let bytes = tags.as_bytes();
    if !bytes.len().is_multiple_of(4) || !bytes.iter().all(u8::is_ascii_alphabetic) {
        return Err(IndexError::Malformed("a face's scripts are not ISO 15924 tags"));
    }
    let scripts = bytes.as_chunks::<4>().0.to_vec();
    if scripts.windows(2).any(|pair| pair[0] >= pair[1]) {
        return Err(IndexError::Malformed("a face's scripts are out of order or listed twice"));
    }
    Ok(scripts)
}

fn u16_at(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

/// CRC-32 with the IEEE 802.3 polynomial, reflected, as zlib and PNG
/// compute it: two indexes that differ in any one byte differ in it.
fn crc32(bytes: &[u8]) -> u32 {
    const TABLE: [u32; 256] = {
        let mut table = [0u32; 256];
        let mut n = 0;
        while n < 256 {
            let mut value = n as u32;
            let mut bit = 0;
            while bit < 8 {
                value = if value & 1 == 1 { 0xEDB8_8320 ^ (value >> 1) } else { value >> 1 };
                bit += 1;
            }
            table[n] = value;
            n += 1;
        }
        table
    };
    !bytes.iter().fold(!0u32, |crc, &byte| TABLE[usize::from(crc as u8 ^ byte)] ^ (crc >> 8))
}

#[cfg(test)]
mod tests {
    use super::crc32;

    #[test]
    fn the_checksum_is_zlibs() {
        assert_eq!(crc32(b""), 0);
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }
}
