// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A System V object's record made over for a restore: the kernel names
//! processes in it by their machine numbers, which the restored processes
//! have anew, and a set's undo entries must name processes that are there
//! (radix-directory(2)'s `ipc_restore`).

use std::collections::BTreeMap;

use radix_abi::checkpoint::RecordKind;
use radix_checkpoint::Writer;
use radix_checkpoint::ipc::{
    IpcKind, IpcRecord, SegmentState, write_pages, write_pids, write_undo, write_values,
};

use crate::hull::checkpoint::image::record_error;

/// `record` with each machine number of an old process that `machines`
/// maps given as the new one's. A number that names no restored process
/// stays as it was, as Linux keeps a pid whose process has ended, but for
/// an undo entry's, which only a living process has.
///
/// # Errors
///
/// A record that does not read, or an undo entry of no restored process.
pub fn renumbered(record: &[u8], machines: &BTreeMap<u64, u64>) -> Result<Vec<u8>, String> {
    let read = IpcRecord::read(record).map_err(record_error)?;
    let new = |old: u64| machines.get(&old).copied().unwrap_or(old);
    let mut buffer = vec![0u8; radix_checkpoint::MAX];
    let mut writer = Writer::new(&mut buffer, RecordKind::Ipc);
    read.head.write(&mut writer);
    match read.head.kind {
        IpcKind::Segment => {
            let segment = read.segment;
            let creator_pid = new(segment.creator_pid);
            SegmentState { creator_pid, last_pid: new(segment.last_pid), ..segment }
                .write(&mut writer);
            if let Some(token) = read.pages {
                write_pages(&mut writer, token);
            }
        }
        IpcKind::Set => {
            let values: Vec<u16> = read.values().collect();
            write_values(&mut writer, &values);
            write_pids(&mut writer, values.len(), read.pids().map(new));
            for undo in read.undos() {
                let pid = machines.get(&undo.pid).ok_or_else(|| {
                    format!(
                        "set {} keeps undo entries of a process the image lacks, machine number {}",
                        read.head.id, undo.pid
                    )
                })?;
                let adjust: Vec<i32> = undo.adjustments().collect();
                write_undo(&mut writer, *pid, &adjust);
            }
        }
    }
    let len = writer.finish().map_err(record_error)?;
    buffer.truncate(len);
    Ok(buffer)
}

#[cfg(test)]
mod tests {
    use radix_checkpoint::tags::ipc as tag;

    use super::*;

    /// A record of set 7 of two semaphores, which process 300 last changed
    /// and holds undo entries of.
    fn set_record() -> Vec<u8> {
        let mut buffer = vec![0u8; radix_checkpoint::MAX];
        let mut writer = Writer::new(&mut buffer, RecordKind::Ipc);
        // A set, numbered 7; key 5, owned by root, mode 0600; 2 semaphores.
        writer.words(tag::OBJECT, &[1, 7]);
        writer.words(tag::PERM, &[5, 0, 0, 0, 0, 0o600]);
        writer.u64(tag::SIZE, 2);
        writer.words(tag::TIMES, &[0, 0, 0]);
        write_values(&mut writer, &[1, 2]);
        write_pids(&mut writer, 2, [300, 0].into_iter());
        write_undo(&mut writer, 300, &[-1, 0]);
        let len = writer.finish().unwrap();
        buffer.truncate(len);
        buffer
    }

    #[test]
    fn a_sets_processes_take_their_new_machine_numbers() {
        let machines = BTreeMap::from([(300, 41)]);
        let made = renumbered(&set_record(), &machines).unwrap();
        let read = IpcRecord::read(&made).unwrap();
        assert_eq!(read.pids().collect::<Vec<_>>(), [41, 0]);
        let undo = read.undos().next().unwrap();
        assert_eq!((undo.pid, undo.adjustments().collect::<Vec<_>>()), (41, vec![-1, 0]));
        assert_eq!(read.values().collect::<Vec<_>>(), [1, 2]);
    }

    #[test]
    fn an_undo_entry_of_a_process_the_image_lacks_is_refused() {
        let why = renumbered(&set_record(), &BTreeMap::new()).unwrap_err();
        assert!(why.contains("set 7 keeps undo entries"), "{why}");
    }
}
