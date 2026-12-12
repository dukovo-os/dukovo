// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Round trips, and every way bytes fail to be a record.

extern crate std;

use std::vec::Vec;

use radix_abi::checkpoint::RecordKind;

use super::tags::{process, thread};
use super::{HEADER, MAX, RecordError, Writer, header, read};

/// A process record with a name, numbers and words.
fn sample(buf: &mut [u8]) -> usize {
    let mut writer = Writer::new(buf, RecordKind::Process);
    writer.words(process::NUMBERS, &[5, 1, 5, 1]);
    writer.bytes(process::NAME, b"sleep");
    writer.u32(process::FILE_MASK, 0o022);
    writer.u64(process::STOPPED, 19);
    writer.finish().unwrap()
}

#[test]
fn a_record_reads_back_as_written() {
    let mut buf = [0xaau8; 256];
    let len = sample(&mut buf);
    // 16 header, 8 + 32, 8 + 8 (5 padded), 8 + 8 (4 padded), 8 + 8.
    assert_eq!(len, 16 + 40 + 16 + 16 + 16);
    assert_eq!(header(&buf), Ok((RecordKind::Process, len)));
    let fields: Vec<_> = read(&buf, RecordKind::Process).unwrap().collect();
    assert_eq!(fields.len(), 4);
    let fields: Vec<_> = fields.into_iter().map(Result::unwrap).collect();
    assert_eq!(fields[0].words::<4>(), Ok([5, 1, 5, 1]));
    assert_eq!(fields[1].value, b"sleep");
    assert_eq!(fields[2].u32(), Ok(0o022));
    assert_eq!(fields[3].u64(), Ok(19));
    assert_eq!(fields[0].word_list().unwrap().collect::<Vec<_>>(), [5, 1, 5, 1]);
    // Sizes are checked.
    assert_eq!(fields[2].u64(), Err(RecordError::Size(process::FILE_MASK)));
    assert_eq!(fields[1].u32(), Err(RecordError::Size(process::NAME)));
    assert_eq!(fields[0].words::<3>(), Err(RecordError::Size(process::NUMBERS)));
    assert!(fields[1].word_list().is_err());
    // Bytes past the record's length are not read.
    let fields = read(&buf[..len + 8], RecordKind::Process).unwrap().count();
    assert_eq!(fields, 4);
}

#[test]
fn a_record_that_does_not_fit_is_refused_whole() {
    let mut buf = [0u8; 40];
    let mut writer = Writer::new(&mut buf, RecordKind::Thread);
    writer.u64(thread::NUMBER, 7);
    writer.bytes(thread::NAME, b"a name too long to fit");
    // A field that would fit after the one that did not is not written.
    writer.u32(thread::POLL_LEFT, 1);
    assert_eq!(writer.finish(), Err(RecordError::Full));
    let mut small = [0u8; 8];
    assert_eq!(Writer::new(&mut small, RecordKind::Thread).finish(), Err(RecordError::Full));
    // Nothing past the most a record may be, however large the buffer.
    let mut big = std::vec![0u8; MAX + 64];
    let mut writer = Writer::new(&mut big, RecordKind::Process);
    writer.bytes(process::NAME, &std::vec![1u8; MAX - HEADER - 8]);
    assert!(writer.finish().is_ok());
    let mut writer = Writer::new(&mut big, RecordKind::Process);
    writer.bytes(process::NAME, &std::vec![1u8; MAX - HEADER - 7]);
    assert_eq!(writer.finish(), Err(RecordError::Full));
}

#[test]
fn bytes_that_are_no_record_are_refused() {
    let mut buf = [0u8; 256];
    let len = sample(&mut buf);
    let refused = |bytes: &[u8], kind| read(bytes, kind).err();
    assert_eq!(refused(&buf[..HEADER - 1], RecordKind::Process), Some(RecordError::Truncated));
    assert_eq!(refused(&buf[..len - 8], RecordKind::Process), Some(RecordError::Truncated));
    assert_eq!(refused(&buf, RecordKind::Thread), Some(RecordError::Kind));
    let changed = |at: usize, value: u32| {
        let mut copy = buf;
        copy[at..at + 4].copy_from_slice(&value.to_le_bytes());
        copy
    };
    assert_eq!(refused(&changed(0, 0x1234), RecordKind::Process), Some(RecordError::Magic));
    assert_eq!(refused(&changed(4, 2), RecordKind::Process), Some(RecordError::Version));
    assert_eq!(refused(&changed(8, 99), RecordKind::Process), Some(RecordError::Kind));
    assert_eq!(refused(&changed(12, 7), RecordKind::Process), Some(RecordError::Length));
    assert_eq!(refused(&changed(12, 8), RecordKind::Process), Some(RecordError::Length));
    let past = u32::try_from(MAX).unwrap() + 8;
    assert_eq!(refused(&changed(12, past), RecordKind::Process), Some(RecordError::Length));
}

#[test]
fn a_bad_entry_ends_the_reading() {
    let mut buf = [0u8; 256];
    let len = sample(&mut buf);
    let first = |bytes: &[u8]| read(bytes, RecordKind::Process).unwrap().find_map(Result::err);
    // The name's length runs past the end.
    let name = HEADER + 40;
    let mut copy = buf;
    copy[name + 4..name + 8].copy_from_slice(&200u32.to_le_bytes());
    assert_eq!(first(&copy[..len]), Some(RecordError::Entry));
    // Its padding is not zero.
    let mut copy = buf;
    copy[name + 8 + 5] = 1;
    assert_eq!(first(&copy[..len]), Some(RecordError::Padding));
    // A tag no process field has.
    let mut copy = buf;
    copy[name..name + 4].copy_from_slice(&999u32.to_le_bytes());
    assert_eq!(first(&copy[..len]), Some(RecordError::Tag(999)));
    // Nothing is read after a bad entry.
    let mut entries = read(&copy[..len], RecordKind::Process).unwrap();
    assert!(entries.next().unwrap().is_ok());
    assert!(entries.next().unwrap().is_err());
    assert!(entries.next().is_none());
}

#[test]
fn no_bytes_make_the_reader_go_out_of_bounds() {
    // A small deterministic walk over many inputs: every prefix of a
    // record, and each byte of it changed in turn.
    let mut buf = [0u8; 256];
    let len = sample(&mut buf);
    for end in 0..=len {
        if let Ok(reader) = read(&buf[..end], RecordKind::Process) {
            reader.for_each(drop);
        }
    }
    for at in 0..len {
        for value in [0u8, 1, 7, 0x80, 0xff] {
            let mut copy = buf;
            copy[at] = value;
            if let Ok(reader) = read(&copy[..len], RecordKind::Process) {
                reader.for_each(drop);
            }
        }
    }
}
