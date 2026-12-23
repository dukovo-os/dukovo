// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! One JSON object a line, as docd(8), its jobs and those who ask it write
//! to each other.

use std::io::{self, BufRead, Write};

use serde::Serialize;
use serde::de::DeserializeOwned;

/// The longest line, with its end: what is longer is sent as several.
pub const LINE_MAX: usize = 1 << 20;

/// How many bytes of rows one line is filled with, so that the line with
/// all that is around them stays under [`LINE_MAX`]. A row is a few paths
/// of at most 4 KiB, which JSON may write six times as long.
pub const ROWS_BYTES: usize = LINE_MAX / 4;

/// Writes `said` as a line.
///
/// # Errors
///
/// What writing to `to` fails with; `ErrorKind::InvalidData` for a line
/// over [`LINE_MAX`], of which nothing is written.
pub fn write(to: &mut impl Write, said: &impl Serialize) -> io::Result<()> {
    let mut line = serde_json::to_vec(said).map_err(io::Error::from)?;
    line.push(b'\n');
    if line.len() > LINE_MAX {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "a line of over 1 MiB"));
    }
    to.write_all(&line)?;
    to.flush()
}

/// Reads the next line's object; none at the end.
///
/// # Errors
///
/// What reading `from` fails with; `ErrorKind::InvalidData` for a line that
/// is no such object, is over [`LINE_MAX`] or has no end.
pub fn read<T: DeserializeOwned>(from: &mut impl BufRead) -> io::Result<Option<T>> {
    let mut line = Vec::new();
    let max = LINE_MAX as u64;
    io::Read::take(&mut *from, max).read_until(b'\n', &mut line)?;
    if line.is_empty() {
        return Ok(None);
    }
    if line.last() != Some(&b'\n') {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "a line without an end"));
    }
    serde_json::from_slice(&line).map(Some).map_err(io::Error::from)
}

/// `rows` in groups that each fit a line, by the bytes `size` says a row
/// has. A row larger than a group goes alone.
pub fn grouped<T>(rows: Vec<T>, size: impl Fn(&T) -> usize) -> Vec<Vec<T>> {
    let mut groups = Vec::new();
    let mut group = Vec::new();
    let mut bytes = 0;
    for row in rows {
        let more = size(&row);
        if bytes + more > ROWS_BYTES && !group.is_empty() {
            groups.push(std::mem::take(&mut group));
            bytes = 0;
        }
        bytes += more;
        group.push(row);
    }
    if !group.is_empty() {
        groups.push(group);
    }
    groups
}

#[cfg(test)]
mod tests {
    use super::{LINE_MAX, ROWS_BYTES, grouped, read, write};

    #[test]
    fn a_line_is_read_as_it_was_written() {
        let mut bytes = Vec::new();
        write(&mut bytes, &["a\nb", "c"]).unwrap();
        write(&mut bytes, &["d"]).unwrap();
        let mut from = bytes.as_slice();
        assert_eq!(read::<Vec<String>>(&mut from).unwrap().unwrap(), ["a\nb", "c"]);
        assert_eq!(read::<Vec<String>>(&mut from).unwrap().unwrap(), ["d"]);
        assert!(read::<Vec<String>>(&mut from).unwrap().is_none());
    }

    #[test]
    fn a_line_that_is_too_long_or_cut_short_is_refused() {
        let long = "x".repeat(LINE_MAX);
        let mut bytes = Vec::new();
        assert!(write(&mut bytes, &long).is_err());
        assert!(bytes.is_empty(), "nothing of it was written");
        for bad in [format!("\"{long}\"\n"), "\"cut".into(), "{\n".into()] {
            let mut from = bad.as_bytes();
            let refused = read::<String>(&mut from).unwrap_err();
            assert!(
                matches!(
                    refused.kind(),
                    std::io::ErrorKind::InvalidData | std::io::ErrorKind::UnexpectedEof
                ),
                "{refused:?}"
            );
        }
    }

    #[test]
    fn rows_are_grouped_so_that_each_group_fits_a_line() {
        let groups = grouped(vec![1, 2, 3], |_| ROWS_BYTES / 2);
        assert_eq!(groups, [vec![1, 2], vec![3]]);
        assert_eq!(grouped(vec![1, 2], |_| ROWS_BYTES * 2), [vec![1], vec![2]]);
        assert!(grouped(Vec::<u8>::new(), |_| 1).is_empty());
    }
}
