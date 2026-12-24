// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What is past a limit.

use std::time::Duration;

use file_work::inside::Holds;

use super::super::preview_within;
use super::{Failed, Member, all, tar, tar_member, zip};
use crate::given::tests::given;

/// A ZIP file without members, whose ZIP64 record says that there are
/// `count` in a table of `size` bytes.
fn zip_that_says(count: u64, size: u64) -> Vec<u8> {
    // The first member's magic is what a ZIP file is told by.
    let mut out = b"PK\x03\x04PK\x06\x06".to_vec();
    out.extend([0; 28]);
    for number in [count, size, 0] {
        out.extend(number.to_le_bytes());
    }
    out.extend(b"PK\x06\x07\0\0\0\0");
    out.extend([0; 12]);
    out.extend(b"PK\x05\x06");
    out.extend([0; 18]);
    out
}

#[test]
fn a_zip_file_s_table_is_only_so_large() {
    let open = |file: &[u8]| all("a.zip", file, None).map(|things| things.len());
    assert_eq!(open(&zip_that_says(0, 0)), Ok(0));
    assert_eq!(open(&zip_that_says(1_000_001, 0)), Err(Failed::TooLarge));
    assert_eq!(open(&zip_that_says(1, (64 << 20) + 1)), Err(Failed::TooLarge));
    assert_eq!(open(&zip_that_says(1, 100)), Err(Failed::Damaged));
}

#[test]
fn zip64_has_the_numbers_that_are_too_large_for_the_table() {
    let numbers: Vec<u8> = [5u64, 5, 0].iter().flat_map(|number| number.to_le_bytes()).collect();
    let extra = [&[1, 0, 24, 0][..], &numbers].concat();
    let member = Member { method: 0, extra: &extra, ..Member::new("a", b"hello") };
    let plain = zip(&[member]);
    let table = plain.windows(4).position(|four| four == b"PK\x01\x02").unwrap();
    let end = plain.len() - 22;
    // Both lengths and the place in the table are in the extra field, and
    // where the table is in ZIP64's record.
    let mut record = b"PK\x06\x06".to_vec();
    record.extend([0; 28]);
    for number in [1, (end - table) as u64, table as u64] {
        record.extend(number.to_le_bytes());
    }
    record.extend(b"PK\x06\x07\0\0\0\0");
    record.extend((end as u64).to_le_bytes());
    record.extend([1, 0, 0, 0]);
    let mut file = [&plain[..end], &record, &plain[end..]].concat();
    file[table + 20..table + 28].fill(0xff);
    file[table + 42..table + 46].fill(0xff);
    let end = file.len() - 22;
    file[end + 8..end + 20].fill(0xff);
    let things = all("a.zip", &file, None).unwrap();
    assert_eq!(things[0].0.size, Some(5));
    assert_eq!(things[0].1.as_deref(), Ok(&b"hello"[..]));
}

#[test]
fn a_name_is_only_so_long() {
    let long = vec![b'n'; (64 << 10) + 1];
    let tar = [tar_member("l", b'L', &long, ""), tar_member("a", b'0', b"", "")].concat();
    assert_eq!(all("a.tar", &tar, None).map(|_| ()), Err(Failed::Damaged));
    let mut cpio = b"070707".to_vec();
    cpio.extend(format!("{:053o}{:06o}{:011o}", 0, long.len(), 0).bytes());
    cpio.extend(&long);
    assert_eq!(all("a.cpio", &cpio, None).map(|_| ()), Err(Failed::Damaged));
}

#[test]
fn a_preview_reads_through_an_archive_only_for_so_long() {
    let look = preview_within(given("a.tar", &tar()), Duration::ZERO).unwrap();
    assert_eq!(look.preview.holds, Some(Holds { more: true, ..Holds::default() }));
    assert!(look.names.is_empty());
    let look = preview_within(given("a.tar", &tar()), Duration::from_secs(60)).unwrap();
    assert!(!look.preview.holds.unwrap().more);
}
