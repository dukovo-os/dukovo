// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Ipc records: segments and sets written and read back, and the values
//! a restore refuses.

extern crate std;

use std::vec::Vec;

use radix_abi::checkpoint::RecordKind;
use radix_posix::ipc::{IPCMNI, PRIVATE, Perm};

use super::*;

fn perm(key: i32) -> Perm {
    Perm { key, owner: 1000, group: 100, creator: 0, creator_group: 0, mode: 0o640 }
}

/// A record of what `write` writes.
fn record(write: impl FnOnce(&mut Writer<'_>)) -> Vec<u8> {
    let mut buf = std::vec![0u8; crate::MAX];
    let mut writer = Writer::new(&mut buf, RecordKind::Ipc);
    write(&mut writer);
    let len = writer.finish().unwrap();
    buf.truncate(len);
    buf
}

fn set_head(size: u64) -> IpcHead {
    IpcHead {
        kind: IpcKind::Set,
        id: 3 * IPCMNI + 2,
        perm: perm(-5),
        size,
        times: Times { used: 100, detached: 0, changed: 50 },
    }
}

#[test]
fn a_segment_reads_back() {
    let head = IpcHead {
        kind: IpcKind::Segment,
        id: IPCMNI + 7,
        perm: perm(0x1234),
        size: 10_000,
        times: Times { used: 3, detached: 4, changed: 5 },
    };
    let state = SegmentState { creator_pid: 40, last_pid: 41, locked: true, removed: false };
    let bytes = record(|writer| {
        head.write(writer);
        state.write(writer);
        write_pages(writer, 0xabc);
    });
    let segment = IpcRecord::read(&bytes).unwrap();
    assert_eq!(segment.head, head);
    assert_eq!(segment.segment, state);
    assert_eq!(segment.pages, Some(0xabc));
    assert_eq!(segment.place(), 7);
    assert_eq!(segment.values().count(), 0);
    // A removed segment has no key.
    let removed = SegmentState { removed: true, ..state };
    let bytes = record(|writer| {
        head.write(writer);
        removed.write(writer);
    });
    assert_eq!(IpcRecord::read(&bytes).unwrap_err(), RecordError::Invalid(tag::PERM));
    let bytes = record(|writer| {
        IpcHead { perm: perm(PRIVATE), ..head }.write(writer);
        removed.write(writer);
    });
    assert!(IpcRecord::read(&bytes).unwrap().segment.removed);
    // Its maker is a process.
    let bytes = record(|writer| {
        head.write(writer);
        SegmentState { creator_pid: 0, ..state }.write(writer);
    });
    assert_eq!(IpcRecord::read(&bytes).unwrap_err(), RecordError::Invalid(tag::SEGMENT));
}

#[test]
fn a_set_keeps_its_values_and_undo_entries() {
    let head = set_head(3);
    let bytes = record(|writer| {
        head.write(writer);
        write_values(writer, &[1, 0, 32767]);
        write_pids(writer, 3, [12u64, 0, 13].into_iter());
        write_undo(writer, 12, &[-1, 0, 2]);
        write_undo(writer, 13, &[0, 0, -32767]);
    });
    let set = IpcRecord::read(&bytes).unwrap();
    assert_eq!(set.head, head);
    assert_eq!(set.place(), 2);
    assert_eq!(set.values().collect::<Vec<_>>(), [1, 0, 32767]);
    assert_eq!(set.pids().collect::<Vec<_>>(), [12, 0, 13]);
    let undos: Vec<_> = set.undos().collect();
    assert_eq!(undos.len(), 2);
    assert_eq!(undos[0].pid, 12);
    assert_eq!(undos[0].adjustments().collect::<Vec<_>>(), [-1, 0, 2]);
    assert_eq!(undos[1].adjustments().collect::<Vec<_>>(), [0, 0, -32767]);
}

#[test]
fn machine_numbers_pass_the_most_a_container_gives_its_own() {
    // Numbers of a machine that has started many more processes than one
    // number space holds.
    let (first, second) = (5_000_000, (1 << 40) + 7);
    let head = IpcHead { kind: IpcKind::Segment, id: 1, perm: perm(1), ..set_head(4096) };
    let head = IpcHead { times: Times { used: 1, detached: 2, changed: 3 }, ..head };
    let state =
        SegmentState { creator_pid: first, last_pid: second, locked: false, removed: false };
    let bytes = record(|writer| {
        head.write(writer);
        state.write(writer);
    });
    assert_eq!(IpcRecord::read(&bytes).unwrap().segment, state);
    let bytes = record(|writer| {
        set_head(2).write(writer);
        write_values(writer, &[1, 2]);
        write_pids(writer, 2, [first, second].into_iter());
        write_undo(writer, second, &[1, -1]);
    });
    let set = IpcRecord::read(&bytes).unwrap();
    assert_eq!(set.pids().collect::<Vec<_>>(), [first, second]);
    assert_eq!(set.undos().map(|undo| undo.pid).collect::<Vec<_>>(), [second]);
}

#[test]
fn a_set_refuses_what_semctl_would() {
    let head = set_head(2);
    let whole = |more: &dyn Fn(&mut Writer<'_>)| {
        record(|writer| {
            head.write(writer);
            more(writer);
        })
    };
    // Values past SEMVMX.
    let bytes = whole(&|writer| {
        write_values(writer, &[1, 32768]);
        write_pids(writer, 2, [0u64, 0].into_iter());
    });
    assert_eq!(IpcRecord::read(&bytes).unwrap_err(), RecordError::Invalid(tag::VALUES));
    // Values for each semaphore.
    let bytes = whole(&|writer| {
        write_values(writer, &[1]);
        write_pids(writer, 2, [0u64, 0].into_iter());
    });
    assert_eq!(IpcRecord::read(&bytes).unwrap_err(), RecordError::Size(tag::VALUES));
    // Undo entries for each semaphore, within SEMAEM, of a process.
    for undo in [(12, &[1, 2, 3][..]), (12, &[32768, 0][..]), (0, &[0, 0][..])] {
        let bytes = whole(&|writer| {
            write_values(writer, &[1, 2]);
            write_pids(writer, 2, [0u64, 0].into_iter());
            let (pid, adjust) = undo;
            let adjust: Vec<i32> = adjust.to_vec();
            // Past i16 the writer keeps the most; write the bytes as given.
            let mut bytes = Vec::from(u64::to_le_bytes(pid));
            for a in adjust {
                bytes.extend_from_slice(&(a as i16).to_le_bytes());
                if a > i32::from(i16::MAX) {
                    let at = bytes.len() - 2;
                    bytes[at..].copy_from_slice(&0x8000u16.to_le_bytes());
                }
            }
            writer.bytes(tag::UNDO, &bytes);
        });
        assert!(IpcRecord::read(&bytes).is_err(), "{undo:?}");
    }
    // Without its values.
    let bytes = whole(&|writer| write_pids(writer, 2, [0u64, 0].into_iter()));
    assert_eq!(IpcRecord::read(&bytes).unwrap_err(), RecordError::Missing(tag::VALUES));
    // A segment's fields.
    let bytes = whole(&|writer| {
        write_values(writer, &[1, 2]);
        write_pids(writer, 2, [0u64, 0].into_iter());
        write_pages(writer, 1);
    });
    assert_eq!(IpcRecord::read(&bytes).unwrap_err(), RecordError::Invalid(tag::OBJECT));
    // Too many semaphores.
    let bytes = record(|writer| set_head(u64::from(SEMMSL) + 1).write(writer));
    assert_eq!(IpcRecord::read(&bytes).unwrap_err(), RecordError::Invalid(tag::SIZE));
}

#[test]
fn a_record_needs_its_object_and_numbers_fit_an_int() {
    let bytes = record(|writer| writer.u64(tag::SIZE, 1));
    assert_eq!(IpcRecord::read(&bytes).unwrap_err(), RecordError::Missing(tag::OBJECT));
    let bytes = record(|writer| writer.words(tag::OBJECT, &[0, 1 << 31]));
    assert_eq!(IpcRecord::read(&bytes).unwrap_err(), RecordError::Invalid(tag::OBJECT));
    let bytes = record(|writer| writer.words(tag::OBJECT, &[2, 1]));
    assert_eq!(IpcRecord::read(&bytes).unwrap_err(), RecordError::Invalid(tag::OBJECT));
    let bytes = record(|writer| writer.words(tag::PERM, &[0, 0, 0, 0, 0, 0o1000]));
    assert_eq!(IpcRecord::read(&bytes).unwrap_err(), RecordError::Invalid(tag::PERM));
}

#[test]
fn a_negative_key_reads_back() {
    let bytes = record(|writer| {
        set_head(1).write(writer);
        write_values(writer, &[0]);
        write_pids(writer, 1, [0u64].into_iter());
    });
    assert_eq!(IpcRecord::read(&bytes).unwrap().head.perm.key, -5);
}
