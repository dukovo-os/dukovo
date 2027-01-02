// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What both formats are made of: their hashes, the key derivations, AES in
//! XTS mode over a keyslot's 512-byte sectors, and the anti-forensic
//! splitter (LUKS1 format, section 2.4), which spreads a key over so much
//! of the disk that overwriting any part of it loses the key.

use std::time::{Duration, Instant};

use aes::cipher::{BlockCipherDecrypt, BlockCipherEncrypt, KeyInit};
use aes::{Aes128, Aes256, Block};
use argon2::{Algorithm, Argon2, Params, Version};
use hmac::{Hmac, Mac};
use sha2::Digest;
use zeroize::Zeroizing;

use crate::store::Store;
use crate::{Error, damaged, fill_random};

/// A hash the format names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hash {
    /// SHA-1.
    Sha1,
    /// SHA-256.
    Sha256,
    /// SHA-512.
    Sha512,
}

impl Hash {
    /// The hash of that name.
    #[must_use]
    pub fn named(name: &str) -> Option<Hash> {
        match name {
            "sha1" => Some(Hash::Sha1),
            "sha256" => Some(Hash::Sha256),
            "sha512" => Some(Hash::Sha512),
            _ => None,
        }
    }

    /// Its name in a header.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Hash::Sha1 => "sha1",
            Hash::Sha256 => "sha256",
            Hash::Sha512 => "sha512",
        }
    }

    /// The hash of `first` and then `second`.
    fn of(self, first: &[u8], second: &[u8]) -> Zeroizing<Vec<u8>> {
        fn of<D: Digest>(first: &[u8], second: &[u8]) -> Zeroizing<Vec<u8>> {
            Zeroizing::new(D::new().chain_update(first).chain_update(second).finalize().to_vec())
        }
        match self {
            Hash::Sha1 => of::<sha1::Sha1>(first, second),
            Hash::Sha256 => of::<sha2::Sha256>(first, second),
            Hash::Sha512 => of::<sha2::Sha512>(first, second),
        }
    }

    pub(crate) fn pbkdf2(self, secret: &[u8], salt: &[u8], iterations: u32, out: &mut [u8]) {
        match self {
            Hash::Sha1 => pbkdf2::pbkdf2_hmac::<sha1::Sha1>(secret, salt, iterations, out),
            Hash::Sha256 => pbkdf2::pbkdf2_hmac::<sha2::Sha256>(secret, salt, iterations, out),
            Hash::Sha512 => pbkdf2::pbkdf2_hmac::<sha2::Sha512>(secret, salt, iterations, out),
        }
    }
}

/// Which Argon2.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Variant {
    /// Argon2i.
    I,
    /// Argon2id.
    Id,
}

/// How a keyslot's key is derived from its passphrase, without the salt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kdf {
    /// PBKDF2 with HMAC.
    Pbkdf2 {
        /// The hash.
        hash: Hash,
        /// How many times.
        iterations: u32,
    },
    /// Argon2 version 1.3.
    Argon2 {
        /// Argon2i or Argon2id.
        variant: Variant,
        /// Passes over the memory.
        time: u32,
        /// The memory, in KiB.
        memory_kib: u32,
        /// Lanes.
        lanes: u32,
    },
}

/// The most memory a header may ask of a key derivation, in KiB: 4 GiB.
const MOST_MEMORY_KIB: u64 = 4 << 20;

/// The most a header's Argon2 may ask as its memory in KiB times its
/// passes, some sixty times what takes two seconds: a header that asks for
/// more is there to stop the machine, not to keep a secret.
const MOST_ARGON2_WORK: u64 = 1 << 28;

/// The most PBKDF2 iterations of a header, some hundred seconds of them.
const MOST_ITERATIONS: u32 = 1 << 28;

/// cryptsetup's lanes.
const LANES: u32 = 4;

impl Kdf {
    /// Refuses the costs that would stop the machine.
    pub(crate) fn check(self) -> Result<(), Error> {
        let right = match self {
            Kdf::Pbkdf2 { iterations, .. } => (1..=MOST_ITERATIONS).contains(&iterations),
            Kdf::Argon2 { time, memory_kib, lanes, .. } => {
                (1..=64).contains(&lanes)
                    && time >= 1
                    && memory_kib >= 8 * lanes
                    && u64::from(memory_kib) <= MOST_MEMORY_KIB
                    && u64::from(memory_kib) * u64::from(time) <= MOST_ARGON2_WORK
            }
        };
        if right { Ok(()) } else { Err(damaged("a keyslot's cost is out of all bounds")) }
    }

    /// Fills `out` from `secret` and `salt`, in no more than `limit_kib` of
    /// memory.
    pub(crate) fn derive(
        self,
        secret: &[u8],
        salt: &[u8],
        out: &mut [u8],
        limit_kib: u64,
    ) -> Result<(), Error> {
        self.check()?;
        match self {
            Kdf::Pbkdf2 { hash, iterations } => hash.pbkdf2(secret, salt, iterations, out),
            Kdf::Argon2 { variant, time, memory_kib, lanes } => {
                let too_much = Error::Memory { needed_kib: u64::from(memory_kib), limit_kib };
                if u64::from(memory_kib) > limit_kib {
                    return Err(too_much);
                }
                let bad = |err| damaged(format!("Argon2: {err}"));
                let params = Params::new(memory_kib, time, lanes, Some(out.len())).map_err(bad)?;
                // Asked for before it is used: the library's own request
                // would end the program when there is none.
                let mut memory = Zeroizing::new(Vec::new());
                if memory.try_reserve_exact(params.block_count()).is_err() {
                    return Err(too_much);
                }
                memory.resize(params.block_count(), argon2::Block::new());
                let algorithm = match variant {
                    Variant::I => Algorithm::Argon2i,
                    Variant::Id => Algorithm::Argon2id,
                };
                Argon2::new(algorithm, Version::V0x13, params)
                    .hash_password_into_with_memory(secret, salt, out, memory.as_mut_slice())
                    .map_err(bad)?;
            }
        }
        Ok(())
    }
}

/// How the key derivation of a new keyslot is chosen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KdfChoice {
    /// Argon2id that takes `target` on this machine, in no more than
    /// `memory_kib`, nor 1 GiB; PBKDF2 that takes it for LUKS1.
    Timed {
        /// How long opening the slot takes.
        target: Duration,
        /// The most memory it takes, in KiB.
        memory_kib: u64,
    },
    /// These costs.
    Fixed(Kdf),
}

/// Argon2's least passes, and the memory it does not go below for time's
/// sake, in KiB, as cryptsetup has them.
const LEAST_PASSES: u32 = 4;
const LEAST_MEMORY_KIB: u64 = 64 << 10;

/// The most memory a new keyslot takes, in KiB: 1 GiB.
const NEW_MEMORY_KIB: u64 = 1 << 20;

/// How long `kdf` takes here.
fn timed(kdf: Kdf) -> Result<Duration, Error> {
    let began = Instant::now();
    let mut out = [0u8; 64];
    kdf.derive(b"benchmark", &[0u8; 32], &mut out, MOST_MEMORY_KIB)?;
    Ok(began.elapsed().max(Duration::from_micros(1)))
}

/// PBKDF2 iterations that take `target` here.
fn pbkdf2_iterations(hash: Hash, target: Duration) -> Result<u32, Error> {
    let mut iterations = 1000;
    let took = loop {
        let took = timed(Kdf::Pbkdf2 { hash, iterations })?;
        if took >= Duration::from_millis(50) || iterations >= MOST_ITERATIONS / 4 {
            break took;
        }
        iterations *= 4;
    };
    let scaled = u128::from(iterations) * target.as_nanos() / took.as_nanos();
    Ok(u32::try_from(scaled).unwrap_or(u32::MAX).clamp(1000, MOST_ITERATIONS))
}

impl KdfChoice {
    /// The costs it chooses: PBKDF2 with `pbkdf2` if that is given.
    pub(crate) fn costs(self, pbkdf2: Option<Hash>) -> Result<Kdf, Error> {
        let (target, memory_kib) = match (self, pbkdf2) {
            (KdfChoice::Fixed(Kdf::Pbkdf2 { iterations, .. }), Some(hash)) => {
                return Ok(Kdf::Pbkdf2 { hash, iterations });
            }
            (KdfChoice::Fixed(_), Some(_)) => {
                return Err(Error::Refused("a LUKS1 keyslot takes PBKDF2 only".into()));
            }
            (KdfChoice::Fixed(kdf), None) => return Ok(kdf),
            (KdfChoice::Timed { target, .. }, Some(hash)) => {
                let iterations = pbkdf2_iterations(hash, target)?;
                return Ok(Kdf::Pbkdf2 { hash, iterations });
            }
            (KdfChoice::Timed { target, memory_kib }, None) => (target, memory_kib),
        };
        let most = memory_kib.clamp(u64::from(8 * LANES), NEW_MEMORY_KIB);
        let argon2 = |memory_kib: u64, time| Kdf::Argon2 {
            variant: Variant::Id,
            time,
            // At most NEW_MEMORY_KIB.
            memory_kib: memory_kib as u32,
            lanes: LANES,
        };
        let sample = most.min(LEAST_MEMORY_KIB);
        let took = timed(argon2(sample, 1))?.as_nanos();
        // KiB-passes that take the target.
        let work = u128::from(sample) * target.as_nanos() / took;
        let work = u64::try_from(work).unwrap_or(u64::MAX).min(MOST_ARGON2_WORK);
        let passes = work / most;
        Ok(if passes >= u64::from(LEAST_PASSES) {
            argon2(most, u32::try_from(passes).unwrap_or(u32::MAX))
        } else {
            let memory = (work / u64::from(LEAST_PASSES)).clamp(most.min(LEAST_MEMORY_KIB), most);
            argon2(memory, LEAST_PASSES)
        })
    }
}

/// The bytes of a sector of a keyslot's area.
pub(crate) const SECTOR: usize = 512;

/// AES of either key length.
enum Aes {
    Short(Box<Aes128>),
    Long(Box<Aes256>),
}

impl Aes {
    fn new(key: &[u8]) -> Option<Aes> {
        match key.len() {
            16 => Aes128::new_from_slice(key).ok().map(|aes| Aes::Short(Box::new(aes))),
            32 => Aes256::new_from_slice(key).ok().map(|aes| Aes::Long(Box::new(aes))),
            _ => None,
        }
    }

    fn encrypt(&self, block: &mut Block) {
        match self {
            Aes::Short(aes) => aes.encrypt_block(block),
            Aes::Long(aes) => aes.encrypt_block(block),
        }
    }

    fn decrypt(&self, block: &mut Block) {
        match self {
            Aes::Short(aes) => aes.decrypt_block(block),
            Aes::Long(aes) => aes.decrypt_block(block),
        }
    }
}

/// `aes-xts-plain64` over a keyslot's area: IEEE 1619's XTS, each 512-byte
/// sector tweaked with its number from the area's start.
pub(crate) struct Xts {
    data: Aes,
    tweak: Aes,
}

impl Xts {
    /// With `key`, the data key and then the tweak key; `None` for a length
    /// that is neither AES-128's nor AES-256's.
    pub(crate) fn new(key: &[u8]) -> Option<Xts> {
        let (data, tweak) = key.split_at_checked(key.len() / 2)?;
        Some(Xts { data: Aes::new(data)?, tweak: Aes::new(tweak)? })
    }

    /// Encrypts or decrypts `area`, whose length is whole sectors.
    pub(crate) fn apply(&self, area: &mut [u8], encrypt: bool) {
        for (number, sector) in area.chunks_mut(SECTOR).enumerate() {
            let mut tweak = Block::from((number as u128).to_le_bytes());
            self.tweak.encrypt(&mut tweak);
            let mut tweak = u128::from_le_bytes(tweak.into());
            for chunk in sector.as_chunks_mut::<16>().0 {
                let mut block = Block::from((u128::from_le_bytes(*chunk) ^ tweak).to_le_bytes());
                if encrypt {
                    self.data.encrypt(&mut block);
                } else {
                    self.data.decrypt(&mut block);
                }
                *chunk = (u128::from_le_bytes(block.into()) ^ tweak).to_le_bytes();
                // Times x in GF(2^128) modulo x^128 + x^7 + x^2 + x + 1.
                tweak = (tweak << 1) ^ ((tweak >> 127) * 0x87);
            }
        }
    }
}

/// The copies of a key's size that the splitter makes of it: the only
/// number the formats know.
pub(crate) const STRIPES: u32 = 4000;

/// The bytes of a keyslot's key material for a key of `key_len` bytes, in
/// whole sectors.
pub(crate) fn material_len(key_len: usize) -> u64 {
    (key_len as u64 * u64::from(STRIPES)).next_multiple_of(SECTOR as u64)
}

/// Hashes each digest-sized piece of `block` with its number.
fn diffuse(block: &mut [u8], hash: Hash) {
    let size = hash.of(&[], &[]).len();
    for (number, piece) in (0u32..).zip(block.chunks_mut(size)) {
        let hashed = hash.of(&number.to_be_bytes(), piece);
        piece.copy_from_slice(&hashed[..piece.len()]);
    }
}

fn xor(into: &mut [u8], from: &[u8]) {
    for (a, b) in into.iter_mut().zip(from) {
        *a ^= b;
    }
}

/// All stripes but the last, mixed into one.
fn mixed(material: &[u8], key_len: usize, hash: Hash) -> Zeroizing<Vec<u8>> {
    let mut sum = Zeroizing::new(vec![0u8; key_len]);
    for stripe in material.chunks_exact(key_len).take(STRIPES as usize - 1) {
        xor(&mut sum, stripe);
        diffuse(&mut sum, hash);
    }
    sum
}

/// The key of `key_len` bytes split over `material`, which holds at least
/// [`material_len`] bytes.
pub(crate) fn merge(material: &[u8], key_len: usize, hash: Hash) -> Zeroizing<Vec<u8>> {
    let mut key = mixed(material, key_len, hash);
    xor(&mut key, &material[(STRIPES as usize - 1) * key_len..][..key_len]);
    key
}

/// `key` split into [`material_len`] bytes.
pub(crate) fn split(key: &[u8], hash: Hash) -> Result<Zeroizing<Vec<u8>>, Error> {
    let mut material = Zeroizing::new(vec![0u8; material_len(key.len()) as usize]);
    let last = (STRIPES as usize - 1) * key.len();
    fill_random(&mut material[..last])?;
    let mut end = mixed(&material, key.len(), hash);
    xor(&mut end, key);
    material[last..last + key.len()].copy_from_slice(&end);
    Ok(material)
}

/// The key of `key_len` bytes in the keyslot whose material starts at the
/// byte `offset`, encrypted under `area_key`.
pub(crate) fn read_material(
    store: &impl Store,
    offset: u64,
    key_len: usize,
    area_key: &Xts,
    hash: Hash,
) -> Result<Zeroizing<Vec<u8>>, Error> {
    let mut material = Zeroizing::new(vec![0u8; material_len(key_len) as usize]);
    store.read_at(&mut material, offset)?;
    area_key.apply(&mut material, false);
    Ok(merge(&material, key_len, hash))
}

/// Writes `key` as a keyslot's material at the byte `offset`, and reads it
/// back from the device: the header names it only if it is there.
pub(crate) fn write_material(
    store: &impl Store,
    offset: u64,
    key: &[u8],
    area_key: &Xts,
    hash: Hash,
) -> Result<(), Error> {
    let mut material = split(key, hash)?;
    area_key.apply(&mut material, true);
    store.write_at(&material, offset)?;
    store.flush()?;
    if same(&read_material(store, offset, key.len(), area_key, hash)?, key) {
        Ok(())
    } else {
        Err(Error::Io(std::io::Error::other("the key material does not read back as written")))
    }
}

/// Overwrites `len` bytes at `offset` with random ones, so that the key
/// material that was there is gone.
pub(crate) fn overwrite(store: &impl Store, offset: u64, len: u64) -> Result<(), Error> {
    let mut noise = vec![0u8; 64 << 10];
    let mut done = 0;
    while done < len {
        let piece = (len - done).min(noise.len() as u64) as usize;
        fill_random(&mut noise[..piece])?;
        store.write_at(&noise[..piece], offset + done)?;
        done += piece as u64;
    }
    Ok(store.flush()?)
}

/// HMAC-SHA-256 of the `parts`, one after the other, with a `key` of any
/// length.
pub(crate) fn hmac_sha256(key: &[u8], parts: &[&[u8]]) -> Zeroizing<[u8; 32]> {
    // HMAC takes a key of any length; the error is another MAC's.
    let mut mac = <Hmac<sha2::Sha256> as hmac::KeyInit>::new_from_slice(key)
        .unwrap_or_else(|_| unreachable!());
    for part in parts {
        mac.update(part);
    }
    Zeroizing::new(mac.finalize().into_bytes().into())
}

/// Whether two byte strings are the same, taking as long either way.
pub(crate) fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0, |sum, (x, y)| sum | (x ^ y)) == 0
}
