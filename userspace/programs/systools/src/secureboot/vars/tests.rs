// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use authenticode::auth2::{self, KEY_VARIABLE, Time, Write};
use authenticode::esl::{self, CERT_SHA256, Entry};

use super::fake::{Fake, Wrote};
use super::*;

const OWNER: Guid = Guid([7; 16]);
const TIME: Time = Time { year: 2026, month: 12, day: 4, hour: 10, minute: 0, second: 0 };

/// A list of SHA-256 entries, one for each byte of `seeds`.
fn hashes(seeds: &[u8]) -> Vec<u8> {
    let data: Vec<[u8; 32]> = seeds.iter().map(|&seed| [seed; 32]).collect();
    let entries: Vec<Entry<'_>> = data.iter().map(|data| Entry { owner: OWNER, data }).collect();
    esl::write(CERT_SHA256, &entries).unwrap()
}

/// An unsigned write of `lists` to `key`, as setup mode takes one.
fn payload(key: Key, lists: &[u8]) -> Vec<u8> {
    auth2::unsigned(&Write {
        name: key.name(),
        vendor: key.vendor(),
        attributes: KEY_VARIABLE,
        time: TIME,
        data: lists,
    })
}

#[test]
fn each_key_is_named_and_kept_by_the_vendor_the_specification_gives() {
    let named: Vec<(&str, String)> =
        Key::ALL.iter().map(|key| (key.name(), key.vendor().to_string())).collect();
    let global = "8be4df61-93ca-11d2-aa0d-00e098032b8c";
    let images = "d719b2cb-3d3a-4596-a3bc-dad00e67656f";
    assert_eq!(
        named,
        [
            ("PK", global.to_string()),
            ("KEK", global.to_string()),
            ("db", images.to_string()),
            ("dbx", images.to_string())
        ]
    );
    // The kernel's halves are the same GUID: its first eight bytes, then
    // its last eight, each little-endian.
    for key in Key::ALL {
        let bytes = key.vendor().0;
        let (low, high) = key.halves();
        assert_eq!(low, u64::from_le_bytes(bytes[..8].try_into().unwrap()), "{key:?}");
        assert_eq!(high, u64::from_le_bytes(bytes[8..].try_into().unwrap()), "{key:?}");
    }
}

#[test]
fn a_write_reads_back_with_what_it_added() {
    let mut firmware = Fake::setup_mode();
    let lists = hashes(&[1, 2]);
    write_checked(&mut firmware, Key::Dbx, &payload(Key::Dbx, &lists), &lists, true).unwrap();
    let more = hashes(&[2, 3]);
    write_checked(&mut firmware, Key::Dbx, &payload(Key::Dbx, &more), &more, true).unwrap();
    let held = entries(&firmware.read(Key::Dbx).unwrap().unwrap()).unwrap();
    let seeds: Vec<u8> = held.iter().map(|entry| entry.data[0]).collect();
    // The firmware dropped the second write's 2, which it held already.
    assert_eq!(seeds, [1, 2, 3]);
    assert_eq!(
        firmware.wrote,
        [Wrote { key: Key::Dbx, append: true }, Wrote { key: Key::Dbx, append: true }]
    );
}

#[test]
fn a_write_in_place_must_leave_only_what_it_wrote() {
    let mut firmware = Fake::setup_mode();
    let old = hashes(&[1]);
    write_checked(&mut firmware, Key::Db, &payload(Key::Db, &old), &old, false).unwrap();
    let new = hashes(&[2]);
    write_checked(&mut firmware, Key::Db, &payload(Key::Db, &new), &new, false).unwrap();
    assert_eq!(firmware.read(Key::Db).unwrap().unwrap(), new);
}

/// A firmware that takes every write and keeps none of it, as some do
/// with a write they do not like.
struct Forgetful(Fake);

impl Store for Forgetful {
    fn read(&self, key: Key) -> Result<Option<Vec<u8>>, Status> {
        self.0.read(key)
    }

    fn write(&mut self, _: Key, _: &[u8], _: bool) -> Result<(), Status> {
        Ok(())
    }

    fn mode(&self) -> Result<Mode, Status> {
        self.0.mode()
    }
}

#[test]
fn a_write_the_firmware_forgets_is_an_error() {
    let mut firmware = Forgetful(Fake::setup_mode());
    let lists = hashes(&[1]);
    let written = write_checked(&mut firmware, Key::Db, &payload(Key::Db, &lists), &lists, true);
    assert_eq!(written, Err(WriteError::NotThere(Key::Db)));
}

#[test]
fn a_refused_signature_and_a_full_store_are_told_apart() {
    let lists = hashes(&[1]);
    let mut firmware = Fake::user_mode(&[]);
    firmware.trusts_signatures = false;
    let refused = write_checked(&mut firmware, Key::Db, &payload(Key::Db, &lists), &lists, true);
    assert_eq!(refused, Err(WriteError::Refused(Key::Db)));
    assert!(refused.unwrap_err().to_string().contains("not signed by a key the firmware holds"));

    let mut firmware = Fake::setup_mode();
    firmware.full = Some(Key::Dbx);
    let full = write_checked(&mut firmware, Key::Dbx, &payload(Key::Dbx, &lists), &lists, true)
        .unwrap_err();
    assert!(matches!(full, WriteError::Failed(Key::Dbx, _)));
    assert!(full.to_string().contains("store is full"), "{full}");
}

#[test]
fn writing_pk_ends_setup_mode() {
    let mut firmware = Fake::setup_mode();
    let pk = hashes(&[9]);
    write_checked(&mut firmware, Key::Pk, &payload(Key::Pk, &pk), &pk, false).unwrap();
    let mode = firmware.mode().unwrap();
    assert!(!mode.setup_mode && mode.secure_boot);
}
