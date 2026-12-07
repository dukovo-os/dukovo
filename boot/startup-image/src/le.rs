// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Little-endian numbers read from untrusted bytes, for the PE, ELF and
//! Multiboot2 readers. The `_at` readers are `None` where the bytes end
//! first; the `_field` readers are for a field of a record whose length the
//! caller has checked, and panic if it was not.

pub(crate) fn u16_at(bytes: &[u8], offset: usize) -> Option<u16> {
    let raw = bytes.get(offset..offset.checked_add(2)?)?;
    Some(u16::from_le_bytes([raw[0], raw[1]]))
}

pub(crate) fn u32_at(bytes: &[u8], offset: usize) -> Option<u32> {
    let raw = bytes.get(offset..offset.checked_add(4)?)?;
    Some(u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]))
}

pub(crate) fn u64_at(bytes: &[u8], offset: usize) -> Option<u64> {
    let raw = bytes.get(offset..offset.checked_add(8)?)?;
    Some(u64::from_le_bytes([raw[0], raw[1], raw[2], raw[3], raw[4], raw[5], raw[6], raw[7]]))
}

pub(crate) fn u32_field(record: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes([record[offset], record[offset + 1], record[offset + 2], record[offset + 3]])
}

pub(crate) fn u64_field(record: &[u8], offset: usize) -> u64 {
    let (low, high) = (u32_field(record, offset), u32_field(record, offset + 4));
    (u64::from(high) << 32) | u64::from(low)
}
