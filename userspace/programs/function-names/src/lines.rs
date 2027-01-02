// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The lines of a program's code, packed as its functions' names are, for
//! the symbols that `dukovo pack` keeps beside an app (ADR 1280): a crash
//! report's address is looked up in both.
//!
//! After [`MAGIC`] and its own length, as one zstd frame: how many files
//! there are, then each name's length and bytes; how many rows there are,
//! then for each, by address, how far it starts from the one before, the
//! number of its file and its line. A row holds up to the next one's
//! address; one with line 0 begins code that has no line.

use super::{LEVEL, read, write};

/// What the packed lines begin with: the format and its version.
const MAGIC: &[u8; 4] = b"DLN1";

/// Where code of one line begins.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row {
    /// Its address, as the linker has it.
    pub address: u64,
    /// Its file, by number in the table.
    pub file: u32,
    /// Its line; 0 where there is none.
    pub line: u32,
}

/// The files and the rows of a program.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Lines {
    /// The names of the source files.
    pub files: Vec<String>,
    /// The rows, by address.
    pub rows: Vec<Row>,
}

impl Lines {
    /// The file and line of the code at `address`, if it has one.
    #[must_use]
    pub fn at(&self, address: u64) -> Option<(&str, u32)> {
        let after = self.rows.partition_point(|row| row.address <= address);
        let row = self.rows.get(after.checked_sub(1)?)?;
        let file = self.files.get(usize::try_from(row.file).ok()?)?;
        (row.line != 0).then_some((file.as_str(), row.line))
    }
}

/// `lines` packed, the rows by address.
///
/// # Errors
///
/// If they do not fit four bytes of length, which no program's do.
pub fn pack(mut lines: Lines) -> std::io::Result<Vec<u8>> {
    // Of several rows at an address the last that says a line counts.
    lines.rows.sort_by_key(|row| (row.address, row.line != 0));
    let mut rows: Vec<Row> = Vec::with_capacity(lines.rows.len());
    for row in lines.rows {
        if rows.last().is_some_and(|last| last.address == row.address) {
            rows.pop();
        }
        // A row that says what holds already adds nothing.
        if rows.last().is_none_or(|last| (last.file, last.line) != (row.file, row.line)) {
            rows.push(row);
        }
    }
    let mut plain = Vec::new();
    write(&mut plain, lines.files.len() as u64);
    for file in &lines.files {
        write(&mut plain, file.len() as u64);
        plain.extend(file.bytes());
    }
    write(&mut plain, rows.len() as u64);
    let mut before = 0;
    for row in rows {
        for number in [row.address - before, row.file.into(), row.line.into()] {
            write(&mut plain, number);
        }
        before = row.address;
    }
    let length = u32::try_from(plain.len()).map_err(std::io::Error::other)?;
    let mut packed = MAGIC.to_vec();
    packed.extend(length.to_le_bytes());
    packed.extend(zstd::bulk::compress(&plain, LEVEL)?);
    Ok(packed)
}

/// The lines that `packed` holds; none where it is damaged, or would take
/// more than `most` bytes.
#[must_use]
pub fn unpack(packed: &[u8], most: usize) -> Option<Lines> {
    let (length, frame) = packed.strip_prefix(MAGIC)?.split_first_chunk()?;
    let length = usize::try_from(u32::from_le_bytes(*length)).ok()?;
    if length > most {
        return None;
    }
    let plain = zstd::bulk::decompress(frame, length).ok()?;
    let mut rest = plain.as_slice();
    // Each file takes a byte or more and each row three, so a count that the
    // bytes cannot hold, or whose room is over the bound, is refused before
    // it is allocated.
    let count = |rest: &mut &[u8], each: usize, room: usize| {
        let count = usize::try_from(read(rest)?).ok()?;
        (count <= rest.len() / each && count.checked_mul(room)? <= most).then_some(count)
    };
    let files = count(&mut rest, 1, size_of::<String>())?;
    let mut lines = Lines { files: Vec::with_capacity(files), rows: Vec::new() };
    for _ in 0..files {
        let length = usize::try_from(read(&mut rest)?).ok()?;
        let name;
        (name, rest) = rest.split_at_checked(length)?;
        lines.files.push(std::str::from_utf8(name).ok()?.to_owned());
    }
    let rows = count(&mut rest, 3, size_of::<Row>())?;
    lines.rows.reserve_exact(rows);
    let mut address = 0u64;
    for _ in 0..rows {
        address = address.checked_add(read(&mut rest)?)?;
        let file = u32::try_from(read(&mut rest)?).ok()?;
        let line = u32::try_from(read(&mut rest)?).ok()?;
        if usize::try_from(file).ok()? >= files {
            return None;
        }
        lines.rows.push(Row { address, file, line });
    }
    rest.is_empty().then_some(lines)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn some() -> Lines {
        let row = |address, file, line| Row { address, file, line };
        Lines {
            files: vec!["/app/src/main.rs".into(), "größer.rs".into()],
            rows: vec![row(0x20, 1, 7), row(0x10, 0, 3), row(0x14, 0, 3), row(0x30, 0, 0)],
        }
    }

    #[test]
    fn an_address_has_the_line_of_the_row_before_it() {
        let lines = unpack(&pack(some()).unwrap(), 1 << 20).unwrap();
        assert_eq!(lines.rows.len(), 3, "a row that changes nothing is left out");
        assert_eq!(lines.at(0x0f), None);
        assert_eq!(lines.at(0x1f), Some(("/app/src/main.rs", 3)));
        assert_eq!(lines.at(0x20), Some(("größer.rs", 7)));
        assert_eq!(lines.at(0x31), None);
    }

    #[test]
    fn what_is_damaged_or_too_large_has_no_lines() {
        let packed = pack(some()).unwrap();
        for end in 0..packed.len() {
            assert_eq!(unpack(&packed[..end], 1 << 20), None, "{end}");
        }
        assert_eq!(unpack(&packed, 8), None);
        let plain = |bytes: &[u8]| {
            let mut section = MAGIC.to_vec();
            section.extend((bytes.len() as u32).to_le_bytes());
            section.extend(zstd::bulk::compress(bytes, 1).unwrap());
            unpack(&section, 1 << 20)
        };
        assert!(plain(&[1, 1, b'a', 1, 5, 0, 2]).is_some());
        let damaged: [&[u8]; 7] = [
            &[],
            // More files, and more rows, than there are bytes for.
            &[0xff, 0xff, 0xff, 0xff, 0x0f],
            &[0, 0xff, 0xff, 0xff, 0xff, 0x0f],
            &[1, 9, b'a', 0],
            &[1, 1, 0xff, 0],
            // A row of a file that is not in the table, and bytes left over.
            &[1, 1, b'a', 1, 5, 1, 2],
            &[1, 1, b'a', 1, 5, 0, 2, 0],
        ];
        for bytes in damaged {
            assert_eq!(plain(bytes), None, "{bytes:?}");
        }
    }
}
