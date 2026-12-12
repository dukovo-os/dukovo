// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `stats-dump` and `stats-restore`: a checkpoint's and a restore's times
//! and page counts, in CRIU's stats image, which Podman's `--print-stats`
//! reads with go-criu's `stats` package from the work folder.
//!
//! The file is CRIU's: the image magic 0x55105940 and the stats magic
//! 0x57093306 as little-endian 32-bit words, the payload's size as a third,
//! then the payload, a protocol buffers `StatsEntry` (CRIU's
//! `images/stats.proto`) holding a `DumpStatsEntry` as field 1 or a
//! `RestoreStatsEntry` as field 2. go-criu reads the payload as proto2,
//! where a required field missing fails the read, so every required field
//! is written, a zero too. The few fields are written here by hand from
//! their numbers. Times are in microseconds, as CRIU's are.

/// The checkpoint's file.
pub const DUMP: &str = "stats-dump";
/// The restore's file.
pub const RESTORE: &str = "stats-restore";

/// CRIU's magic of an image that is not a process's (IMG_SERVICE_MAGIC).
pub const IMAGE_MAGIC: u32 = 0x5510_5940;
/// CRIU's magic of the stats image (STATS_MAGIC).
pub const STATS_MAGIC: u32 = 0x5709_3306;

/// What a checkpoint took: CRIU's `DumpStatsEntry`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Dump {
    /// Freezing the container, in microseconds.
    pub freezing_time: u32,
    /// How long the container stayed frozen, until it was stopped, thawed
    /// or left paused.
    pub frozen_time: u32,
    /// Walking the processes' memory.
    pub memdump_time: u32,
    /// Writing their pages.
    pub memwrite_time: u32,
    /// Pages of the mappings looked at.
    pub pages_scanned: u64,
    /// Pages left to the parent image, unchanged since it.
    pub pages_skipped_parent: u64,
    /// Pages written.
    pub pages_written: u64,
}

/// What a restore took: CRIU's `RestoreStatsEntry`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Restore {
    /// Pages compared with a parent's: none, as the kernel shares a
    /// fork's pages itself.
    pub pages_compared: u64,
    /// Pages shared copy-on-write with another process, as a fork left
    /// them.
    pub pages_skipped_cow: u64,
    /// Making the processes, in microseconds.
    pub forking_time: u32,
    /// The whole restore.
    pub restore_time: u32,
    /// Pages loaded from the image.
    pub pages_restored: u64,
}

/// `value` as a protocol buffers varint, after `out`.
fn varint(out: &mut Vec<u8>, mut value: u64) {
    while value >= 0x80 {
        // The low seven bits, with the bit that says more follow.
        out.push((value & 0x7f) as u8 | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

/// Field `number` holding the varint `value`.
fn number_field(out: &mut Vec<u8>, number: u32, value: u64) {
    varint(out, u64::from(number) << 3);
    varint(out, value);
}

/// Field `number` holding `bytes`: a message, here.
fn message_field(out: &mut Vec<u8>, number: u32, bytes: &[u8]) {
    varint(out, (u64::from(number) << 3) | 2);
    varint(out, bytes.len() as u64);
    out.extend_from_slice(bytes);
}

/// The file whose payload is a `StatsEntry` holding `entry` as field
/// `number`.
fn file(number: u32, entry: &[u8]) -> Vec<u8> {
    let mut payload = Vec::new();
    message_field(&mut payload, number, entry);
    let mut out = Vec::with_capacity(12 + payload.len());
    out.extend_from_slice(&IMAGE_MAGIC.to_le_bytes());
    out.extend_from_slice(&STATS_MAGIC.to_le_bytes());
    // A few dozen bytes: it fits.
    out.extend_from_slice(&u32::try_from(payload.len()).unwrap_or(u32::MAX).to_le_bytes());
    out.extend_from_slice(&payload);
    out
}

impl Dump {
    /// `stats-dump`'s bytes.
    #[must_use]
    pub fn bytes(&self) -> Vec<u8> {
        let mut entry = Vec::new();
        number_field(&mut entry, 1, self.freezing_time.into());
        number_field(&mut entry, 2, self.frozen_time.into());
        number_field(&mut entry, 3, self.memdump_time.into());
        number_field(&mut entry, 4, self.memwrite_time.into());
        number_field(&mut entry, 5, self.pages_scanned);
        number_field(&mut entry, 6, self.pages_skipped_parent);
        number_field(&mut entry, 7, self.pages_written);
        // pages_lazy is required too: no page is left for later.
        number_field(&mut entry, 9, 0);
        file(1, &entry)
    }
}

impl Restore {
    /// `stats-restore`'s bytes.
    #[must_use]
    pub fn bytes(&self) -> Vec<u8> {
        let mut entry = Vec::new();
        number_field(&mut entry, 1, self.pages_compared);
        number_field(&mut entry, 2, self.pages_skipped_cow);
        number_field(&mut entry, 3, self.forking_time.into());
        number_field(&mut entry, 4, self.restore_time.into());
        number_field(&mut entry, 5, self.pages_restored);
        file(2, &entry)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    /// Reads a varint at the start of `bytes`: it and its length.
    fn read_varint(bytes: &[u8]) -> (u64, usize) {
        let mut value = 0;
        for (at, &byte) in bytes.iter().enumerate().take(10) {
            value |= u64::from(byte & 0x7f) << (7 * at);
            if byte & 0x80 == 0 {
                return (value, at + 1);
            }
        }
        panic!("no varint in {bytes:?}");
    }

    /// The fields of a message, by number: a varint's value, or a message's
    /// bytes as the value's place in `messages`.
    fn fields(mut bytes: &[u8]) -> (BTreeMap<u32, u64>, BTreeMap<u32, Vec<u8>>) {
        let (mut numbers, mut messages) = (BTreeMap::new(), BTreeMap::new());
        while !bytes.is_empty() {
            let (key, used) = read_varint(bytes);
            bytes = &bytes[used..];
            let number = u32::try_from(key >> 3).unwrap();
            match key & 7 {
                0 => {
                    let (value, used) = read_varint(bytes);
                    bytes = &bytes[used..];
                    assert!(numbers.insert(number, value).is_none(), "field {number} twice");
                }
                2 => {
                    let (len, used) = read_varint(bytes);
                    let len = usize::try_from(len).unwrap();
                    messages.insert(number, bytes[used..used + len].to_vec());
                    bytes = &bytes[used + len..];
                }
                kind => panic!("wire type {kind}"),
            }
        }
        (numbers, messages)
    }

    /// The entry a stats file holds as field `number`, as go-criu's reader
    /// finds it: the magics, the size at 8, the payload from 12.
    fn entry(file: &[u8], number: u32) -> BTreeMap<u32, u64> {
        let word = |at: usize| u32::from_le_bytes(file[at..at + 4].try_into().unwrap());
        assert_eq!(word(0), 0x5510_5940);
        assert_eq!(word(4), 0x5709_3306);
        assert_eq!(word(8) as usize, file.len() - 12);
        let (numbers, mut messages) = fields(&file[12..]);
        assert!(numbers.is_empty());
        assert_eq!(messages.keys().copied().collect::<Vec<_>>(), [number]);
        let (entry, nested) = fields(&messages.remove(&number).unwrap());
        assert!(nested.is_empty());
        entry
    }

    #[test]
    fn a_dump_has_every_field_criu_requires_a_zero_too() {
        let dump = Dump {
            freezing_time: 1_234,
            frozen_time: 300_000,
            memdump_time: 128,
            memwrite_time: 70_000,
            pages_scanned: 1 << 40,
            pages_skipped_parent: 0,
            pages_written: 513,
        };
        let entry = entry(&dump.bytes(), 1);
        let expected = [
            (1, 1_234),
            (2, 300_000),
            (3, 128),
            (4, 70_000),
            (5, 1 << 40),
            (6, 0),
            (7, 513),
            (9, 0),
        ];
        assert_eq!(entry, BTreeMap::from(expected));
    }

    #[test]
    fn a_restore_has_its_five_fields_as_restore_stats() {
        let restore = Restore {
            pages_compared: 0,
            pages_skipped_cow: 9,
            forking_time: 4_000,
            restore_time: u32::MAX,
            pages_restored: 77,
        };
        let entry = entry(&restore.bytes(), 2);
        let expected = [(1, 0), (2, 9), (3, 4_000), (4, u64::from(u32::MAX)), (5, 77)];
        assert_eq!(entry, BTreeMap::from(expected));
    }

    /// The bytes of hexadecimal text, with spaces between its parts for
    /// reading.
    fn unhex(text: &str) -> Vec<u8> {
        let digits: Vec<u8> = text.bytes().filter(|byte| *byte != b' ').collect();
        digits
            .chunks(2)
            .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
            .collect()
    }

    // The two tests below hold the writer to the bytes of Podman's test of
    // go-criu's reader (pkg/criu/hullstats in ports/podman's patch 0006):
    // the magics, the payload's size, the entry as field 1 or 2 of a
    // StatsEntry, then each field's key and varint.

    #[test]
    fn a_dump_is_the_bytes_go_criu_reads_in_podmans_test() {
        let dump = Dump {
            freezing_time: 1_234,
            frozen_time: 300_000,
            memdump_time: 128,
            memwrite_time: 70_000,
            pages_scanned: 1 << 40,
            pages_skipped_parent: 0,
            pages_written: 513,
        };
        let golden = "4059105506330957 1e000000 0a1c 08d209 10e0a712 188001 20f0a204 \
                      28808080808020 3000 388104 4800";
        assert_eq!(dump.bytes(), unhex(golden));
    }

    #[test]
    fn a_restore_is_the_bytes_go_criu_reads_in_podmans_test() {
        let restore = Restore {
            pages_compared: 0,
            pages_skipped_cow: 9,
            forking_time: 4_000,
            restore_time: u32::MAX,
            pages_restored: 77,
        };
        let golden = "4059105506330957 11000000 120f 0800 1009 18a01f 20ffffffff0f 284d";
        assert_eq!(restore.bytes(), unhex(golden));
    }

    #[test]
    fn varints_take_seven_bits_a_byte() {
        let mut out = Vec::new();
        varint(&mut out, 300);
        assert_eq!(out, [0xac, 0x02]);
        out.clear();
        varint(&mut out, u64::MAX);
        assert_eq!(out.len(), 10);
        assert_eq!(read_varint(&out), (u64::MAX, 10));
    }
}
