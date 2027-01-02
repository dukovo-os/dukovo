// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! LUKS2 volumes made, changed and read in memory, and what is left of one
//! when a write fails.

#![forbid(unsafe_code)]

use std::cell::Cell;
use std::io;
use std::time::Duration;

use luks::{Error, Hash, Kdf, KdfChoice, Memory, Options, Secret, Store, Variant, Volume};
use serde_json::json;
use sha2::{Digest, Sha256};

const SIZE: usize = (16 << 20) + (1 << 20);
const OLD: Secret<'static> = Secret::Passphrase(b"correct horse");
const NEW: Secret<'static> = Secret::Passphrase(b"battery staple");
const LIMIT: u64 = 1 << 20;

const PBKDF2: KdfChoice = KdfChoice::Fixed(Kdf::Pbkdf2 { hash: Hash::Sha256, iterations: 1000 });
const ARGON2: KdfChoice =
    KdfChoice::Fixed(Kdf::Argon2 { variant: Variant::Id, time: 1, memory_kib: 64, lanes: 4 });

/// A volume with one passphrase.
fn volume() -> (Memory, Volume, luks::VolumeKey) {
    let store = Memory::from(vec![0u8; SIZE]);
    let options = Options { label: "disk".into(), ..Options::default() };
    let (mut volume, key) = Volume::create(&store, &options).unwrap();
    volume.add_slot(&store, &key, OLD, &PBKDF2).unwrap();
    (store, volume, key)
}

fn opens(store: &impl Store, secret: Secret<'_>) -> bool {
    Volume::read(store).is_ok_and(|volume| volume.open(store, secret, LIMIT).is_ok())
}

#[test]
fn a_new_volume_reads_back_and_opens() {
    let (store, _, key) = volume();
    let read = Volume::read(&store).unwrap();
    assert_eq!((read.version(), read.label().as_deref()), (2, Some("disk")));
    assert_eq!(read.uuid().len(), 36);
    assert!(!read.damaged());
    let segment = read.segment();
    assert_eq!((segment.start, segment.size, segment.unit), (16 << 20, 0, 4096));
    let (opened, slot) = read.open(&store, OLD, LIMIT).unwrap();
    assert_eq!((opened.bytes(), slot), (key.bytes(), 0));
    assert!(matches!(read.open(&store, NEW, LIMIT), Err(Error::WrongSecret)));
    let identity = luks::identify(&store.bytes()[..4096]).unwrap();
    assert_eq!((identity.version, identity.uuid.as_str()), (2, read.uuid()));
}

#[test]
fn keyslots_are_added_and_removed_and_the_last_one_stays() {
    let (store, mut volume, key) = volume();
    assert!(matches!(volume.remove_slot(&store, 0), Err(Error::LastSlot)));
    let slot = volume.add_slot(&store, &key, NEW, &ARGON2).unwrap();
    let random = [7u8; 32];
    let kept = volume.add_slot(&store, &key, Secret::Random(&random), &ARGON2).unwrap();
    assert_eq!((slot, kept), (1, 2));
    assert_eq!(
        volume.slots()[2].kdf,
        Some(Kdf::Pbkdf2 { hash: Hash::Sha256, iterations: luks::RANDOM_ITERATIONS })
    );
    assert!(opens(&store, NEW) && opens(&store, Secret::Random(&random)));
    volume.remove_slot(&store, 0).unwrap();
    assert!(!opens(&store, OLD) && opens(&store, NEW));
    // The freed area is taken again.
    assert_eq!(volume.add_slot(&store, &key, OLD, &PBKDF2).unwrap(), 0);
    assert!(opens(&store, OLD) && opens(&store, NEW));
}

/// A header written around a Btrfs leaves its superblock and all from its
/// first mebibyte as they were, is refused by what reads finished volumes,
/// and goes again without a trace.
#[test]
fn a_header_around_a_btrfs_leaves_it_as_it_was() {
    let before: Vec<u8> =
        (0..SIZE).map(|at| if at < 64 << 10 { 0 } else { at as u8 | 1 }).collect();
    let store = Memory::from(before.clone());
    let options = Options { in_place: true, discards: true, ..Options::default() };
    let (mut volume, key) = Volume::create(&store, &options).unwrap();
    volume.add_slot(&store, &key, OLD, &PBKDF2).unwrap();
    let recovery = Secret::Random(b"123456-123456");
    volume.add_slot(&store, &key, recovery, &PBKDF2).unwrap();
    volume.add_slot(&store, &key, Secret::Random(&[7; 32]), &PBKDF2).unwrap();
    assert!(matches!(volume.add_slot(&store, &key, NEW, &PBKDF2), Err(Error::NoRoom(_))));
    let untouched = [32 << 10..68 << 10, 1 << 20..SIZE];
    for range in untouched.clone() {
        assert!(store.bytes()[range.clone()] == before[range]);
    }
    assert!(matches!(Volume::read(&store), Err(Error::Unsupported(_))));
    let mut volume = Volume::read_any(&store).unwrap();
    assert!(volume.is_converting() && volume.open(&store, recovery, LIMIT).is_ok());
    assert_eq!(volume.flags(), ["allow-discards"]);

    // Taken back: nothing of it is left.
    let copy = Memory::from(store.bytes());
    Volume::read_any(&copy).unwrap().take_back(&copy).unwrap();
    let after = copy.bytes();
    assert!(after[..64 << 10].iter().all(|&byte| byte == 0));
    assert!(after[64 << 10..68 << 10] == before[64 << 10..68 << 10]);
    assert!(matches!(Volume::read_any(&copy), Err(Error::NotLuks)));

    // Encrypted to the end, it is a volume as any other, with room.
    volume.converted(&store).unwrap();
    let mut volume = Volume::read(&store).unwrap();
    assert!(volume.add_slot(&store, &key, NEW, &PBKDF2).is_ok());
    assert!(matches!(volume.take_back(&store), Err(Error::Refused(_))));
}

#[test]
fn argon2_keeps_to_its_limit_and_can_be_timed() {
    let (store, mut volume, key) = volume();
    let timed = KdfChoice::Timed { target: Duration::from_millis(20), memory_kib: 256 };
    volume.add_slot(&store, &key, NEW, &timed).unwrap();
    assert!(matches!(volume.open(&store, NEW, LIMIT), Ok((_, 1))));
    volume.remove_slot(&store, 0).unwrap();
    assert!(matches!(volume.open(&store, NEW, 16), Err(Error::Memory { .. })));
}

#[test]
fn tokens_and_unknown_fields_are_kept() {
    let (store, mut volume, key) = volume();
    let token = json!({ "type": "x-other", "keyslots": ["0"], "deep": { "field": 1 } });
    assert_eq!(volume.set_token(&store, None, token.clone()).unwrap(), 0);
    volume.add_slot(&store, &key, NEW, &PBKDF2).unwrap();
    assert_eq!(Volume::read(&store).unwrap().tokens(), vec![(0, token)]);
    volume.remove_slot(&store, 0).unwrap();
    let read = Volume::read(&store).unwrap();
    assert_eq!(read.tokens()[0].1["keyslots"], json!([]));
    assert_eq!(read.tokens()[0].1["deep"]["field"], 1);
    volume.remove_token(&store, 0).unwrap();
    assert!(Volume::read(&store).unwrap().tokens().is_empty());
    assert!(volume.set_token(&store, None, json!({ "type": "x" })).is_err());
}

#[test]
fn a_damaged_first_copy_is_made_good_by_the_second() {
    let (store, _, key) = volume();
    store.write_at(&[0u8; 4096], 0).unwrap();
    let mut read = Volume::read(&store).unwrap();
    assert!(read.damaged());
    assert!(read.open(&store, OLD, LIMIT).is_ok());
    read.add_slot(&store, &key, NEW, &PBKDF2).unwrap();
    assert!(!Volume::read(&store).unwrap().damaged());
    assert!(opens(&store, OLD) && opens(&store, NEW));
}

/// Writes the JSON `change` makes of a volume's into both copies, with
/// their checksums, as a header made to mislead has them.
fn forged(change: impl Fn(&mut serde_json::Value)) -> Result<Volume, Error> {
    let (store, _, _) = volume();
    let mut bytes = store.bytes();
    for copy in [0, 16 << 10] {
        let header = &mut bytes[copy..copy + (16 << 10)];
        let end = 4096 + header[4096..].iter().position(|&b| b == 0).unwrap();
        let mut json = serde_json::from_slice(&header[4096..end]).unwrap();
        change(&mut json);
        let text = serde_json::to_vec(&json).unwrap();
        header[4096..].fill(0);
        header[4096..4096 + text.len()].copy_from_slice(&text);
        header[448..512].fill(0);
        let checksum = Sha256::digest(&*header);
        header[448..480].copy_from_slice(&checksum);
    }
    Volume::read(&Memory::from(bytes))
}

#[test]
fn a_header_that_cannot_be_right_is_refused() {
    let damaged = |result: Result<Volume, Error>| matches!(result, Err(Error::Damaged(_)));
    let unsupported = |result: Result<Volume, Error>| matches!(result, Err(Error::Unsupported(_)));
    assert!(forged(|_| {}).is_ok());
    for (field, value) in [
        ("/keyslots/0/area/offset", "0"),
        ("/keyslots/0/area/offset", "18446744073709551104"),
        ("/keyslots/0/area/size", "512"),
        ("/keyslots/0/area/size", "18446744073709551104"),
        ("/segments/0/offset", "4096"),
        ("/segments/0/size", "18446744073709547520"),
        ("/config/keyslots_size", "18446744073709551615"),
    ] {
        assert!(
            damaged(forged(|json| *json.pointer_mut(field).unwrap() = value.into())),
            "{field}"
        );
    }
    let overlap = forged(|json| {
        json["keyslots"]["1"] = json["keyslots"]["0"].clone();
    });
    assert!(damaged(overlap));
    for (field, value) in
        [("/segments/0/encryption", "serpent-xts-plain64"), ("/keyslots/0/type", "reencrypt")]
    {
        assert!(unsupported(forged(|json| *json.pointer_mut(field).unwrap() = value.into())));
    }
    assert!(unsupported(forged(|json| json["segments"]["0"]["integrity"] = json!({}))));
    assert!(unsupported(forged(|json| {
        json["config"]["requirements"] = json!({ "mandatory": ["online-reencrypt-v2"] });
    })));
    // A cost that would stop the machine.
    let costly = forged(|json| json["keyslots"]["0"]["kdf"]["iterations"] = u32::MAX.into());
    let store = Memory::from(vec![0u8; SIZE]);
    assert!(costly.unwrap().open(&store, OLD, LIMIT).is_err());
}

#[test]
fn a_device_with_no_header_says_so() {
    for len in [0, 100, 1 << 20] {
        let store = Memory::from(vec![0u8; len]);
        assert!(matches!(Volume::read(&store), Err(Error::NotLuks)), "{len}");
    }
}

#[test]
fn a_header_backup_brings_a_wiped_device_back() {
    let (store, volume, _) = volume();
    let backup = volume.backup(&store).unwrap();
    assert_eq!(backup.len(), 16 << 20);
    let wiped = Memory::from(vec![0u8; SIZE]);
    Volume::restore(&wiped, &backup).unwrap();
    assert!(opens(&wiped, OLD));
    assert!(Volume::restore(&wiped, &backup[..4096]).is_err());
}

/// A device whose power goes at its write number `left`: that write and
/// all after it fail, and of the first half arrives if `torn`.
struct Failing {
    store: Memory,
    left: Cell<u32>,
    torn: bool,
}

impl Store for Failing {
    fn read_at(&self, buffer: &mut [u8], offset: u64) -> io::Result<()> {
        self.store.read_at(buffer, offset)
    }

    fn write_at(&self, bytes: &[u8], offset: u64) -> io::Result<()> {
        match self.left.get() {
            0 => Err(io::Error::other("the power is gone")),
            1 => {
                self.left.set(0);
                if self.torn {
                    self.store.write_at(&bytes[..bytes.len() / 2], offset)?;
                }
                Err(io::Error::other("the power is gone"))
            }
            left => {
                self.left.set(left - 1);
                self.store.write_at(bytes, offset)
            }
        }
    }

    fn flush(&self) -> io::Result<()> {
        if self.left.get() == 0 { Err(io::Error::other("the power is gone")) } else { Ok(()) }
    }

    fn len(&self) -> io::Result<u64> {
        self.store.len()
    }
}

/// Runs `change` on a copy of the volume `start` once for each of its
/// writes, failing there, and has `holds` look at what is left.
fn at_every_write(
    start: &[u8],
    change: impl Fn(&mut Volume, &Failing) -> Result<(), Error>,
    holds: impl Fn(&Memory) -> bool,
) {
    for torn in [false, true] {
        for write in 1.. {
            let failing =
                Failing { store: Memory::from(start.to_vec()), left: Cell::new(write), torn };
            let mut volume = Volume::read(&failing).unwrap();
            let done = change(&mut volume, &failing);
            assert!(holds(&failing.store), "write {write}, torn {torn}");
            if done.is_ok() {
                assert!(write > 2, "the change made too few writes to mean anything");
                break;
            }
        }
    }
}

#[test]
fn a_write_that_fails_anywhere_leaves_the_old_passphrase() {
    let (store, mut volume, key) = volume();
    let one = store.bytes();
    let add =
        |volume: &mut Volume, store: &Failing| volume.add_slot(store, &key, NEW, &PBKDF2).map(drop);
    at_every_write(&one, add, |store| opens(store, OLD));
    volume.add_slot(&store, &key, NEW, &PBKDF2).unwrap();
    let two = store.bytes();
    let remove = |volume: &mut Volume, store: &Failing| volume.remove_slot(store, 1);
    at_every_write(&two, remove, |store| opens(store, OLD));
    let token = |volume: &mut Volume, store: &Failing| {
        volume.set_token(store, None, json!({ "type": "x", "keyslots": [] })).map(drop)
    };
    at_every_write(&two, token, |store| opens(store, OLD) && opens(store, NEW));
    // With the first copy already damaged, the second is the one to keep.
    let mut damaged = two.clone();
    damaged[..4096].fill(0);
    at_every_write(&damaged, token, |store| opens(store, OLD) && opens(store, NEW));
    // A passphrase changed, as encrypt(8) does it.
    let change = |volume: &mut Volume, store: &Failing| {
        volume.add_slot(store, &key, Secret::Passphrase(b"third"), &PBKDF2)?;
        volume.remove_slot(store, 0)
    };
    at_every_write(&one, change, |store| {
        opens(store, OLD) || opens(store, Secret::Passphrase(b"third"))
    });
}
