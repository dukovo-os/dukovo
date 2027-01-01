// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! LUKS1 (LUKS1 On-Disk Format 1.2.3): a header of 592 bytes, big-endian,
//! with eight keyslots whose places were fixed when it was made. Volumes
//! of `aes-xts-plain64` are read, opened and given and rid of passphrases;
//! none is made. The header has no checksum and one copy: a change rewrites
//! a single keyslot's entry.

use zeroize::Zeroizing;

use crate::crypto::{self, Hash, Kdf, KdfChoice, STRIPES, Xts};
use crate::store::Store;
use crate::{Error, RANDOM_ITERATIONS, Secret, Segment, Slot, VolumeKey, damaged};

const HEADER: usize = 592;
const SLOTS: usize = 8;
/// Where the first keyslot's entry is, and how long each is.
const FIRST_SLOT: usize = 208;
const SLOT: usize = 48;
const ENABLED: u32 = 0x00ac_71f3;
const DISABLED: u32 = 0x0000_dead;

#[derive(Debug)]
struct Entry {
    enabled: bool,
    iterations: u32,
    salt: [u8; 32],
    /// The byte where its key material starts.
    offset: u64,
}

/// A LUKS1 header that reads.
#[derive(Debug)]
pub(crate) struct Header {
    /// The header as it is on the device.
    bytes: [u8; HEADER],
    uuid: String,
    hash: Hash,
    key_len: usize,
    /// The byte where the data starts.
    payload: u64,
    slots: [Entry; SLOTS],
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    let mut word = [0u8; 4];
    word.copy_from_slice(&bytes[at..at + 4]);
    u32::from_be_bytes(word)
}

fn name_at(bytes: &[u8], at: usize, len: usize) -> String {
    crate::text(&bytes[at..at + len]).unwrap_or_default()
}

impl Header {
    pub(crate) fn read(store: &impl Store) -> Result<Header, Error> {
        let len = store.len()?;
        if len < HEADER as u64 {
            return Err(damaged("the device ends within it"));
        }
        let mut bytes = [0u8; HEADER];
        store.read_at(&mut bytes, 0)?;
        let (cipher, mode) = (name_at(&bytes, 8, 32), name_at(&bytes, 40, 32));
        if cipher != "aes" || mode != "xts-plain64" {
            return Err(Error::Unsupported(format!("a LUKS1 volume of {cipher}-{mode}")));
        }
        let hash_name = name_at(&bytes, 72, 32);
        let Some(hash) = Hash::named(&hash_name) else {
            return Err(Error::Unsupported(format!("a LUKS1 volume with the hash {hash_name}")));
        };
        let key_len = u32_at(&bytes, 108) as usize;
        if key_len != 32 && key_len != 64 {
            return Err(Error::Unsupported(format!("an AES-XTS key of {key_len} bytes")));
        }
        Kdf::Pbkdf2 { hash, iterations: u32_at(&bytes, 164) }.check()?;
        let payload = u64::from(u32_at(&bytes, 104)) * 512;
        let mut areas = Vec::new();
        let mut slots = Vec::new();
        for number in 0..SLOTS {
            let entry = &bytes[FIRST_SLOT + number * SLOT..][..SLOT];
            let enabled = match u32_at(entry, 0) {
                ENABLED => true,
                DISABLED => false,
                _ => return Err(damaged(format!("keyslot {number} is neither on nor off"))),
            };
            let offset = u64::from(u32_at(entry, 40)) * 512;
            let end = offset + crypto::material_len(key_len);
            if offset < 1024 || end > payload.min(len) || u32_at(entry, 44) != STRIPES {
                return Err(damaged(format!("keyslot {number}'s key material has no place")));
            }
            if areas.iter().any(|&(start, stop)| offset < stop && start < end) {
                return Err(damaged("two keyslots' key material overlaps"));
            }
            areas.push((offset, end));
            let iterations = u32_at(entry, 4);
            if enabled {
                Kdf::Pbkdf2 { hash, iterations }.check()?;
            }
            let mut salt = [0u8; 32];
            salt.copy_from_slice(&entry[8..40]);
            slots.push(Entry { enabled, iterations, salt, offset });
        }
        let Ok(slots) = <[Entry; SLOTS]>::try_from(slots) else {
            return Err(damaged("it has not eight keyslots"));
        };
        let uuid = name_at(&bytes, 168, 40);
        Ok(Header { bytes, uuid, hash, key_len, payload, slots })
    }

    /// The bytes of the header and the keyslots' place, as cryptsetup
    /// counts them for a backup.
    pub(crate) fn len(&self) -> u64 {
        let ends = self.slots.iter().map(|slot| slot.offset + crypto::material_len(self.key_len));
        ends.max().unwrap_or(0).next_multiple_of(4096).min(self.payload)
    }

    pub(crate) fn uuid(&self) -> &str {
        &self.uuid
    }

    pub(crate) fn segment(&self) -> Segment {
        Segment { start: self.payload, size: 0, first_iv: 0, unit: 512 }
    }

    pub(crate) fn slots(&self) -> Vec<Slot> {
        let enabled = (0u32..).zip(&self.slots).filter(|(_, entry)| entry.enabled);
        enabled
            .map(|(id, entry)| {
                let kdf = Kdf::Pbkdf2 { hash: self.hash, iterations: entry.iterations };
                Slot { id, kdf: Some(kdf), priority: 1 }
            })
            .collect()
    }

    /// Whether `key` is the volume's, by the header's digest of it.
    fn is_key(&self, key: &[u8]) -> bool {
        let mut digest = Zeroizing::new([0u8; 20]);
        let (salt, iterations) = (&self.bytes[132..164], u32_at(&self.bytes, 164));
        self.hash.pbkdf2(key, salt, iterations, digest.as_mut_slice());
        crypto::same(digest.as_slice(), &self.bytes[112..132])
    }

    /// The key of the material of `entry`, with the key `secret` derives.
    fn area_key(&self, secret: &[u8], salt: &[u8; 32], iterations: u32) -> Result<Xts, Error> {
        let mut derived = Zeroizing::new(vec![0u8; self.key_len]);
        let kdf = Kdf::Pbkdf2 { hash: self.hash, iterations };
        kdf.derive(secret, salt, &mut derived, 0)?;
        Xts::new(&derived).ok_or_else(|| damaged("a key of an odd length"))
    }

    pub(crate) fn open(
        &self,
        store: &impl Store,
        secret: Secret<'_>,
        _memory_kib: u64,
    ) -> Result<(VolumeKey, u32), Error> {
        for (id, entry) in (0u32..).zip(&self.slots).filter(|(_, entry)| entry.enabled) {
            let area_key = self.area_key(secret.bytes(), &entry.salt, entry.iterations)?;
            let key =
                crypto::read_material(store, entry.offset, self.key_len, &area_key, self.hash)?;
            if self.is_key(&key) {
                return Ok((VolumeKey(key), id));
            }
        }
        Err(Error::WrongSecret)
    }

    /// Writes entry `number` into the header.
    fn put(&mut self, store: &impl Store, number: usize, entry: Entry) -> Result<(), Error> {
        let mut bytes = self.bytes;
        let at = &mut bytes[FIRST_SLOT + number * SLOT..][..SLOT];
        let state = if entry.enabled { ENABLED } else { DISABLED };
        at[..4].copy_from_slice(&state.to_be_bytes());
        at[4..8].copy_from_slice(&entry.iterations.to_be_bytes());
        at[8..40].copy_from_slice(&entry.salt);
        store.write_at(&bytes, 0)?;
        store.flush()?;
        self.bytes = bytes;
        self.slots[number] = entry;
        Ok(())
    }

    pub(crate) fn add_slot(
        &mut self,
        store: &impl Store,
        key: &VolumeKey,
        secret: Secret<'_>,
        choice: &KdfChoice,
    ) -> Result<u32, Error> {
        if !self.is_key(key.bytes()) {
            return Err(Error::Refused("that is not the volume's key".into()));
        }
        let Some(number) = self.slots.iter().position(|entry| !entry.enabled) else {
            return Err(Error::NoRoom("passphrase"));
        };
        let iterations = match secret {
            Secret::Random(_) => RANDOM_ITERATIONS,
            Secret::Passphrase(_) => match choice.costs(Some(self.hash))? {
                Kdf::Pbkdf2 { iterations, .. } => iterations,
                Kdf::Argon2 { .. } => return Err(Error::Refused("LUKS1 has PBKDF2 only".into())),
            },
        };
        let salt = crate::random()?;
        let offset = self.slots[number].offset;
        let area_key = self.area_key(secret.bytes(), &salt, iterations)?;
        crypto::write_material(store, offset, key.bytes(), &area_key, self.hash)?;
        self.put(store, number, Entry { enabled: true, iterations, salt, offset })?;
        Ok(number as u32)
    }

    pub(crate) fn remove_slot(&mut self, store: &impl Store, id: u32) -> Result<(), Error> {
        let number = id as usize;
        if !self.slots.get(number).is_some_and(|entry| entry.enabled) {
            return Err(Error::Refused(format!("there is no keyslot {id}")));
        }
        if self.slots.iter().filter(|entry| entry.enabled).count() == 1 {
            return Err(Error::LastSlot);
        }
        let offset = self.slots[number].offset;
        self.put(store, number, Entry { enabled: false, iterations: 0, salt: [0; 32], offset })?;
        crypto::overwrite(store, offset, crypto::material_len(self.key_len))
    }
}
