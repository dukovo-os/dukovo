// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! LUKS2 (LUKS2 On-Disk Format 1.1.3). A header is two copies, one after
//! the other at the start of the device, each a binary part of 4 KiB and
//! the metadata as JSON, with a checksum over both. Behind them are the
//! keyslots' areas, and behind those the data.
//!
//! The metadata is kept as the JSON it is and changed in place, so that a
//! write keeps every field Linux's tools put there. [`Meta`] is what of it
//! is used, checked; it is read again after every change.
//!
//! A change is written to one copy, flushed, and then to the other, the one
//! that reads and is newest last: whenever the power goes, one copy is
//! whole.

use std::collections::BTreeMap;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde_json::{Map, Value, json};
use sha2::{Digest as _, Sha256};
use zeroize::Zeroizing;

use crate::crypto::{self, Hash, Kdf, KdfChoice, Variant, Xts};
use crate::store::Store;
use crate::{
    Error, MAGIC, RANDOM_ITERATIONS, SECOND_MAGIC, Secret, Segment, Slot, VolumeKey, damaged,
};

/// The bytes of a copy before its JSON.
const BINARY: usize = 4096;
/// The sizes a copy may have, which are also where a second copy may start.
const SIZES: [u64; 9] =
    [16 << 10, 32 << 10, 64 << 10, 128 << 10, 256 << 10, 512 << 10, 1 << 20, 2 << 20, 4 << 20];
/// Keyslots' and tokens' numbers are below this.
const MOST: u32 = 32;
/// Where the data of a volume made here starts.
const DATA: u64 = 16 << 20;
/// The size of each copy of a header made here.
const NEW_SIZE: u64 = 16 << 10;
/// PBKDF2's iterations for the digest of a new volume key, which is random
/// and needs no stretching.
const DIGEST_ITERATIONS: u32 = 1000;
/// Keyslot areas start and end on these.
const AREA_ALIGNMENT: u64 = 4096;

/// What [`crate::Volume::create`] makes.
#[derive(Clone, Debug, Default)]
pub struct Options {
    /// The volume's label, of at most 47 bytes; empty for none.
    pub label: String,
    /// The bytes encrypted as one, 512 to 4096; 4096 if the device's size
    /// allows when `None`.
    pub unit: Option<u32>,
    /// Whether discards reach the disk (cryptsetup's `allow-discards`):
    /// they keep a solid-state disk fast, and show whoever has it which
    /// sectors are free.
    pub discards: bool,
    /// Whether the device holds a plain Btrfs that is to be encrypted in
    /// place (ADR 0982). The header is then written around what the Btrfs
    /// has in front, which stays readable, and says [`CONVERTING`]. There is
    /// room for three keyslots until the Btrfs has moved.
    pub in_place: bool,
}

/// The requirement in the header of a volume that is being encrypted in
/// place. Whoever does not know it, as Linux's cryptsetup, refuses the
/// volume instead of taking all of it for encrypted.
pub const CONVERTING: &str = "dukovo-convert";

/// Where the keyslots of a volume being encrypted in place may be: after
/// the superblock of its Btrfs, and before the first byte its Btrfs uses
/// for anything else.
const BESIDE_BTRFS: std::ops::Range<u64> = BTRFS_SUPERBLOCK as u64 + 4096..1 << 20;
const BTRFS_SUPERBLOCK: usize = 64 << 10;

/// The binary part of a copy, as far as it is kept.
#[derive(Clone, Debug)]
struct Binary {
    size: u64,
    seqid: u64,
    label: [u8; 48],
    uuid: [u8; 40],
    subsystem: [u8; 48],
}

/// One copy of a header that reads.
struct Copy {
    binary: Binary,
    salt: [u8; 64],
    json: Value,
}

/// How a keyslot is opened.
#[derive(Debug)]
struct Way {
    kdf: Kdf,
    salt: Vec<u8>,
    /// The bytes of the key of its area.
    area_key_len: usize,
    /// The splitter's hash.
    hash: Hash,
}

#[derive(Debug)]
struct Keyslot {
    /// The bytes of the volume key it holds.
    key_len: usize,
    offset: u64,
    size: u64,
    priority: u8,
    /// Or what of it is not known.
    way: Result<Way, String>,
}

#[derive(Debug)]
struct KeyDigest {
    /// Its number in the JSON.
    name: String,
    hash: Hash,
    iterations: u32,
    salt: Vec<u8>,
    digest: Vec<u8>,
    /// The keyslots that hold the key it is of.
    keyslots: Vec<u32>,
}

/// What the metadata says that is used, checked.
#[derive(Debug)]
struct Meta {
    keyslots: BTreeMap<u32, Keyslot>,
    digest: KeyDigest,
    segment: Segment,
    /// Where the keyslots' areas end.
    areas_end: u64,
    flags: Vec<String>,
    /// Whether it says [`CONVERTING`].
    converting: bool,
}

/// A LUKS2 header that reads.
#[derive(Debug)]
pub(crate) struct Header {
    binary: Binary,
    /// Each copy's salt.
    salts: [[u8; 64]; 2],
    json: Value,
    meta: Meta,
    uuid: String,
    /// The first copy reads and is the newest: it is written last.
    first_is_current: bool,
    damaged: bool,
    /// Whether the Btrfs in front has moved, which leaves room for more
    /// keyslots before the header says so.
    moved: bool,
}

fn object<'a>(value: &'a Value, name: &str) -> Result<&'a Map<String, Value>, Error> {
    value.get(name).and_then(Value::as_object).ok_or_else(|| damaged(format!("no {name}")))
}

fn string<'a>(value: &'a Value, name: &str) -> Result<&'a str, Error> {
    value.get(name).and_then(Value::as_str).ok_or_else(|| damaged(format!("no {name}")))
}

/// A number the format writes as a string, for it may pass 2^53.
fn long(value: &Value, name: &str) -> Result<u64, Error> {
    string(value, name)?.parse().map_err(|_| damaged(format!("{name} is no number")))
}

fn short(value: &Value, name: &str) -> Result<u32, Error> {
    let number = value.get(name).and_then(Value::as_u64);
    number.and_then(|n| u32::try_from(n).ok()).ok_or_else(|| damaged(format!("no {name}")))
}

fn base64(value: &Value, name: &str) -> Result<Vec<u8>, Error> {
    BASE64.decode(string(value, name)?).map_err(|_| damaged(format!("{name} is no base64")))
}

/// A keyslot's or token's number from its key in the JSON.
fn number(name: &str) -> Result<u32, Error> {
    let number = name.parse().ok().filter(|&n| n < MOST);
    number.ok_or_else(|| damaged(format!("{name} is no keyslot's or token's number")))
}

fn numbers(value: &Value, name: &str) -> Result<Vec<u32>, Error> {
    let list = value.get(name).and_then(Value::as_array);
    let list = list.ok_or_else(|| damaged(format!("no {name}")))?;
    list.iter().map(|v| number(v.as_str().unwrap_or_default())).collect()
}

impl Meta {
    /// What `json` says, for copies of `size` bytes on a device of `len`.
    fn parse(json: &Value, size: u64, len: u64) -> Result<Meta, Error> {
        let config = json.get("config").ok_or_else(|| damaged("no config"))?;
        let needed = config.pointer("/requirements/mandatory").and_then(Value::as_array);
        let needed: Vec<&str> =
            needed.into_iter().flatten().map(|name| name.as_str().unwrap_or("?")).collect();
        let converting = needed == [CONVERTING];
        if !converting && !needed.is_empty() {
            return Err(Error::Unsupported(format!(
                "a volume that needs {} (Linux's cryptsetup finishes a re-encryption)",
                needed.join(", ")
            )));
        }
        let flags = config.get("flags").and_then(Value::as_array);
        let flags = flags.map_or_else(Vec::new, |flags| {
            flags.iter().filter_map(Value::as_str).map(str::to_owned).collect()
        });
        let areas_end = long(config, "keyslots_size")?.checked_add(2 * size);
        let areas_end = areas_end.ok_or_else(|| damaged("the keyslots end past any device"))?;
        let (segment_name, segment) = segment(object(json, "segments")?)?;
        // Whether the data fits the device is the kernel's to check when
        // it is opened: a header backup holds no data.
        if areas_end > len {
            return Err(damaged("its keyslots end past the device"));
        }
        if segment.start < areas_end || segment.start.checked_add(segment.size).is_none() {
            return Err(damaged("its data overlaps the keyslots or ends past any device"));
        }
        let mut keyslots = BTreeMap::new();
        for (name, value) in object(json, "keyslots")? {
            keyslots.insert(number(name)?, keyslot(value)?);
        }
        let mut areas: Vec<(u64, u64)> = Vec::new();
        for slot in keyslots.values() {
            let end = slot.offset.checked_add(slot.size).filter(|&end| end <= areas_end);
            let Some(end) = end.filter(|_| {
                slot.offset >= 2 * size
                    && slot.offset.is_multiple_of(512)
                    && slot.size >= crypto::material_len(slot.key_len)
            }) else {
                return Err(damaged("a keyslot's area leaves the place for keyslots"));
            };
            if areas.iter().any(|&(start, stop)| slot.offset < stop && start < end) {
                return Err(damaged("two keyslots' areas overlap"));
            }
            areas.push((slot.offset, end));
        }
        let digest = digest(object(json, "digests")?, &segment_name)?;
        Ok(Meta { keyslots, digest, segment, areas_end, flags, converting })
    }

    /// Whether `key` is the volume's.
    fn is_key(&self, key: &[u8]) -> bool {
        let mut of_key = Zeroizing::new(vec![0u8; self.digest.digest.len()]);
        let digest = &self.digest;
        digest.hash.pbkdf2(key, &digest.salt, digest.iterations, &mut of_key);
        crypto::same(&of_key, &digest.digest)
    }

    /// The keyslots a passphrase is tried on without being named.
    fn openable(&self) -> impl Iterator<Item = (u32, &Keyslot)> {
        let all = self.keyslots.iter().map(|(&id, slot)| (id, slot));
        all.filter(|(id, slot)| slot.priority > 0 && self.digest.keyslots.contains(id))
    }
}

/// The one segment of data, and its number.
fn segment(segments: &Map<String, Value>) -> Result<(String, Segment), Error> {
    let mut all = segments.iter();
    let (Some((name, value)), None) = (all.next(), all.next()) else {
        return Err(Error::Unsupported(
            "a volume of several segments, as one being re-encrypted".into(),
        ));
    };
    let kind = string(value, "type")?;
    if kind != "crypt" {
        return Err(Error::Unsupported(format!("a segment of type {kind}")));
    }
    if value.get("integrity").is_some() {
        return Err(Error::Unsupported("a volume with integrity protection".into()));
    }
    let cipher = string(value, "encryption")?;
    if cipher != "aes-xts-plain64" {
        return Err(Error::Unsupported(format!("a volume of {cipher}")));
    }
    let unit = short(value, "sector_size")?;
    if !unit.is_power_of_two() || !(512..=4096).contains(&unit) {
        return Err(damaged(format!("sectors of {unit} bytes")));
    }
    let size = match string(value, "size")? {
        "dynamic" => 0,
        _ => long(value, "size")?,
    };
    let start = long(value, "offset")?;
    let whole = u64::from(unit);
    if !start.is_multiple_of(whole) || !size.is_multiple_of(whole) {
        return Err(damaged("its data is not in whole sectors"));
    }
    let first_iv = long(value, "iv_tweak")?;
    Ok((name.clone(), Segment { start, size, first_iv, unit }))
}

/// A keyslot: its area must read, whatever else is known of it.
fn keyslot(value: &Value) -> Result<Keyslot, Error> {
    let kind = string(value, "type")?;
    if kind != "luks2" {
        return Err(Error::Unsupported(format!(
            "a volume with a keyslot of type {kind} (Linux's cryptsetup finishes a re-encryption)"
        )));
    }
    let key_len = short(value, "key_size")? as usize;
    if key_len != 32 && key_len != 64 {
        return Err(Error::Unsupported(format!("an AES-XTS key of {key_len} bytes")));
    }
    let area = value.get("area").ok_or_else(|| damaged("a keyslot with no area"))?;
    let priority = value.get("priority").map_or(Some(1), Value::as_u64);
    let priority = priority.filter(|&p| p <= 2).ok_or_else(|| damaged("a keyslot's priority"))?;
    Ok(Keyslot {
        key_len,
        offset: long(area, "offset")?,
        size: long(area, "size")?,
        priority: priority as u8,
        way: way(value, area),
    })
}

/// How a keyslot is opened, or what of it is not known.
fn way(value: &Value, area: &Value) -> Result<Way, String> {
    let words = |err: Error| err.to_string();
    let cipher = string(area, "encryption").map_err(words)?;
    let area_key_len = short(area, "key_size").map_err(words)? as usize;
    if cipher != "aes-xts-plain64" || (area_key_len != 32 && area_key_len != 64) {
        return Err(format!("a keyslot of {cipher}"));
    }
    let af = value.get("af").ok_or("a keyslot with no splitter")?;
    let stripes = short(af, "stripes").map_err(words)?;
    let hash_name = string(af, "hash").map_err(words)?;
    let (Some(hash), "luks1", crypto::STRIPES) =
        (Hash::named(hash_name), string(af, "type").map_err(words)?, stripes)
    else {
        return Err(format!("a keyslot split with {hash_name} into {stripes}"));
    };
    let kdf = value.get("kdf").ok_or("a keyslot with no key derivation")?;
    let argon2 = |variant| -> Result<Kdf, Error> {
        Ok(Kdf::Argon2 {
            variant,
            time: short(kdf, "time")?,
            memory_kib: short(kdf, "memory")?,
            lanes: short(kdf, "cpus")?,
        })
    };
    let costs = match string(kdf, "type").map_err(words)? {
        "argon2id" => argon2(Variant::Id).map_err(words)?,
        "argon2i" => argon2(Variant::I).map_err(words)?,
        "pbkdf2" => {
            let name = string(kdf, "hash").map_err(words)?;
            let hash = Hash::named(name).ok_or_else(|| format!("a keyslot with {name}"))?;
            Kdf::Pbkdf2 { hash, iterations: short(kdf, "iterations").map_err(words)? }
        }
        other => return Err(format!("a keyslot with {other}")),
    };
    costs.check().map_err(words)?;
    let salt = base64(kdf, "salt").map_err(words)?;
    Ok(Way { kdf: costs, salt, area_key_len, hash })
}

/// The digest of the segment's key.
fn digest(digests: &Map<String, Value>, segment: &str) -> Result<KeyDigest, Error> {
    let of_segment = digests.iter().find(|(_, value)| {
        let segments = value.get("segments").and_then(Value::as_array);
        segments.is_some_and(|list| list.iter().any(|v| v.as_str() == Some(segment)))
    });
    let (name, value) = of_segment.ok_or_else(|| damaged("no digest of the volume key"))?;
    let (kind, hash_name) = (string(value, "type")?, string(value, "hash")?);
    let (Some(hash), "pbkdf2") = (Hash::named(hash_name), kind) else {
        return Err(Error::Unsupported(format!("a key digest of {kind} with {hash_name}")));
    };
    let iterations = short(value, "iterations")?;
    Kdf::Pbkdf2 { hash, iterations }.check()?;
    let digest = base64(value, "digest")?;
    if !(20..=64).contains(&digest.len()) {
        return Err(damaged("the key's digest has no right length"));
    }
    Ok(KeyDigest {
        name: name.clone(),
        hash,
        iterations,
        salt: base64(value, "salt")?,
        digest,
        keyslots: numbers(value, "keyslots")?,
    })
}

fn array<const N: usize>(bytes: &[u8], at: usize) -> [u8; N] {
    let mut out = [0u8; N];
    out.copy_from_slice(&bytes[at..at + N]);
    out
}

/// The copy that starts at the byte `at`, which is the second one unless
/// `at` is 0.
fn read_copy(store: &impl Store, at: u64, len: u64) -> Result<Copy, Error> {
    if at.checked_add(BINARY as u64).is_none_or(|end| end > len) {
        return Err(Error::NotLuks);
    }
    let mut binary = [0u8; BINARY];
    store.read_at(&mut binary, at)?;
    let magic = if at == 0 { MAGIC } else { SECOND_MAGIC };
    if binary[..6] != magic[..] || binary[6..8] != [0, 2] {
        return Err(Error::NotLuks);
    }
    let size = u64::from_be_bytes(array(&binary, 8));
    if !SIZES.contains(&size) || (at != 0 && size != at) || at + size > len {
        return Err(damaged("a header of a size that cannot be"));
    }
    if u64::from_be_bytes(array(&binary, 256)) != at {
        return Err(damaged("a header copy says it is elsewhere"));
    }
    let checksum = crate::text(&binary[72..104]).unwrap_or_default();
    if checksum != "sha256" {
        return Err(Error::Unsupported(format!("a header checked with {checksum}")));
    }
    let mut whole = vec![0u8; size as usize];
    store.read_at(&mut whole, at)?;
    let written: [u8; 32] = array(&whole, 448);
    whole[448..512].fill(0);
    if Sha256::digest(&whole)[..] != written {
        return Err(damaged("a header copy's checksum is wrong"));
    }
    let text = &whole[BINARY..];
    let end = text.iter().position(|&b| b == 0).ok_or_else(|| damaged("its JSON has no end"))?;
    let json =
        serde_json::from_slice(&text[..end]).map_err(|err| damaged(format!("its JSON: {err}")))?;
    let binary_part = Binary {
        size,
        seqid: u64::from_be_bytes(array(&binary, 16)),
        label: array(&binary, 24),
        uuid: array(&binary, 168),
        subsystem: array(&binary, 208),
    };
    Ok(Copy { binary: binary_part, salt: array(&binary, 104), json })
}

/// The second copy: where the first says, or wherever one may be when the
/// first does not read.
fn read_second(store: &impl Store, first: Option<u64>, len: u64) -> Result<Copy, Error> {
    if let Some(size) = first {
        return read_copy(store, size, len);
    }
    let mut why = Error::NotLuks;
    for at in SIZES {
        match read_copy(store, at, len) {
            Ok(copy) => return Ok(copy),
            Err(Error::NotLuks) => {}
            Err(err) => why = err,
        }
    }
    Err(why)
}

impl Header {
    pub(crate) fn read(store: &impl Store) -> Result<Header, Error> {
        let len = store.len()?;
        let first = read_copy(store, 0, len);
        let second = read_second(store, first.as_ref().ok().map(|c| c.binary.size), len);
        let (current, salts, first_is_current, damaged) = match (first, second) {
            (Ok(first), Ok(second)) => {
                let salts = [first.salt, second.salt];
                let (a, b) = (first.binary.seqid, second.binary.seqid);
                if b > a { (second, salts, false, true) } else { (first, salts, true, a != b) }
            }
            (Ok(first), Err(_)) => {
                let salts = [first.salt, crate::random()?];
                (first, salts, true, true)
            }
            (Err(_), Ok(second)) => {
                let salts = [crate::random()?, second.salt];
                (second, salts, false, true)
            }
            (Err(Error::NotLuks), Err(err)) | (Err(err), Err(_)) => return Err(err),
        };
        let meta = Meta::parse(&current.json, current.binary.size, len)?;
        let uuid = crate::text(&current.binary.uuid).unwrap_or_default();
        Ok(Header {
            binary: current.binary,
            salts,
            json: current.json,
            meta,
            uuid,
            first_is_current,
            damaged,
            moved: false,
        })
    }

    /// Copy `which` of the header, as it is written.
    fn encode(&self, which: usize, binary: &Binary, json: &[u8]) -> Vec<u8> {
        let mut out = vec![0u8; binary.size as usize];
        out[..6].copy_from_slice(if which == 0 { MAGIC } else { SECOND_MAGIC });
        out[6..8].copy_from_slice(&2u16.to_be_bytes());
        out[8..16].copy_from_slice(&binary.size.to_be_bytes());
        out[16..24].copy_from_slice(&binary.seqid.to_be_bytes());
        out[24..72].copy_from_slice(&binary.label);
        out[72..78].copy_from_slice(b"sha256");
        out[104..168].copy_from_slice(&self.salts[which]);
        out[168..208].copy_from_slice(&binary.uuid);
        out[208..256].copy_from_slice(&binary.subsystem);
        out[256..264].copy_from_slice(&(which as u64 * binary.size).to_be_bytes());
        out[BINARY..BINARY + json.len()].copy_from_slice(json);
        let checksum = Sha256::digest(&out);
        out[448..480].copy_from_slice(&checksum);
        out
    }

    /// Writes both copies with the metadata `json`.
    fn commit(&mut self, store: &impl Store, json: Value) -> Result<(), Error> {
        let meta = Meta::parse(&json, self.binary.size, store.len()?)?;
        let text = serde_json::to_vec(&json).map_err(|err| damaged(err.to_string()))?;
        // The JSON ends with a zero byte.
        if text.len() >= self.binary.size as usize - BINARY {
            return Err(Error::NoRoom("keyslot or token"));
        }
        let mut binary = self.binary.clone();
        binary.seqid =
            binary.seqid.checked_add(1).ok_or_else(|| damaged("its sequence number is spent"))?;
        let order = if self.first_is_current { [1, 0] } else { [0, 1] };
        for which in order {
            let bytes = self.encode(which, &binary, &text);
            let written =
                store.write_at(&bytes, which as u64 * binary.size).and_then(|()| store.flush());
            if let Err(err) = written {
                // Which copy is whole now is what the device says.
                if let Ok(read) = Header::read(store) {
                    *self = Header { moved: self.moved, ..read };
                }
                return Err(err.into());
            }
        }
        (self.binary, self.json, self.meta) = (binary, json, meta);
        (self.first_is_current, self.damaged) = (true, false);
        Ok(())
    }

    pub(crate) fn create(
        store: &impl Store,
        options: &Options,
    ) -> Result<(Header, VolumeKey), Error> {
        let len = store.len()?;
        let room = len.checked_sub(DATA).filter(|&room| room >= 4096).ok_or_else(|| {
            Error::Refused("a volume needs more than 16 MiB, which its header takes".into())
        })?;
        let unit = options.unit.unwrap_or(if room.is_multiple_of(4096) { 4096 } else { 512 });
        if !unit.is_power_of_two()
            || !(512..=4096).contains(&unit)
            || !room.is_multiple_of(u64::from(unit))
        {
            return Err(Error::Refused(format!(
                "sectors of {unit} bytes do not fit a device of {len} bytes"
            )));
        }
        let mut label = [0u8; 48];
        let named = options.label.as_bytes();
        if named.len() >= label.len() || named.contains(&0) {
            return Err(Error::Refused("a label has at most 47 bytes".into()));
        }
        label[..named.len()].copy_from_slice(named);
        let uuid = new_uuid()?;
        let mut written_uuid = [0u8; 40];
        written_uuid[..uuid.len()].copy_from_slice(uuid.as_bytes());

        let mut key = Zeroizing::new(vec![0u8; 64]);
        crate::fill_random(&mut key)?;
        let salt = crate::random::<32>()?;
        let mut digest = [0u8; 32];
        Hash::Sha256.pbkdf2(&key, &salt, DIGEST_ITERATIONS, &mut digest);
        let mut config = json!({
            "json_size": (NEW_SIZE - BINARY as u64).to_string(),
            "keyslots_size": (DATA - 2 * NEW_SIZE).to_string(),
        });
        if options.discards {
            config["flags"] = json!(["allow-discards"]);
        }
        if options.in_place {
            config["requirements"] = json!({ "mandatory": [CONVERTING] });
        }
        let json = json!({
            "keyslots": {},
            "tokens": {},
            "segments": { "0": {
                "type": "crypt",
                "offset": DATA.to_string(),
                "size": "dynamic",
                "iv_tweak": "0",
                "encryption": "aes-xts-plain64",
                "sector_size": unit,
            } },
            "digests": { "0": {
                "type": "pbkdf2",
                "keyslots": [],
                "segments": ["0"],
                "hash": "sha256",
                "iterations": DIGEST_ITERATIONS,
                "salt": BASE64.encode(salt),
                "digest": BASE64.encode(digest),
            } },
            "config": config,
        });
        let mut header = Header {
            binary: Binary {
                size: NEW_SIZE,
                seqid: 0,
                label,
                uuid: written_uuid,
                subsystem: [0; 48],
            },
            salts: [crate::random()?, crate::random()?],
            meta: Meta::parse(&json, NEW_SIZE, len)?,
            json: Value::Null,
            uuid,
            first_is_current: true,
            damaged: false,
            moved: false,
        };
        if !options.in_place {
            // Nothing of what the device held is left where a header or a
            // filesystem would be looked for.
            let zeros = vec![0u8; 1 << 20];
            for at in (0..DATA).step_by(zeros.len()) {
                store.write_at(&zeros, at)?;
            }
            store.flush()?;
        }
        header.commit(store, json)?;
        Ok((header, VolumeKey(key)))
    }

    pub(crate) fn copy_size(&self) -> u64 {
        self.binary.size
    }

    /// The bytes of the two copies and the keyslots' place.
    pub(crate) fn len(&self) -> u64 {
        self.meta.areas_end
    }

    pub(crate) fn uuid(&self) -> &str {
        &self.uuid
    }

    pub(crate) fn label(&self) -> Option<String> {
        crate::text(&self.binary.label)
    }

    pub(crate) fn segment(&self) -> Segment {
        self.meta.segment
    }

    pub(crate) fn flags(&self) -> Vec<String> {
        self.meta.flags.clone()
    }

    pub(crate) fn is_converting(&self) -> bool {
        self.meta.converting
    }

    pub(crate) fn front_has_moved(&mut self) {
        self.moved = true;
    }

    /// Where the keyslots' areas are, in order.
    pub(crate) fn areas(&self) -> Vec<std::ops::Range<u64>> {
        let slots = self.meta.keyslots.values();
        let mut areas: Vec<_> = slots.map(|slot| slot.offset..slot.offset + slot.size).collect();
        areas.sort_by_key(|area| area.start);
        areas
    }

    /// Takes [`CONVERTING`] out of the header.
    pub(crate) fn converted(&mut self, store: &impl Store) -> Result<(), Error> {
        let mut json = self.json.clone();
        if let Some(config) = json.get_mut("config").and_then(Value::as_object_mut) {
            config.remove("requirements");
        }
        self.commit(store, json)
    }

    /// Overwrites the keyslots, and then the two copies of the text and what
    /// is between them and the superblock of the Btrfs.
    pub(crate) fn take_back(self, store: &impl Store) -> Result<(), Error> {
        for slot in self.meta.keyslots.values() {
            crypto::overwrite(store, slot.offset, slot.size)?;
        }
        store.write_at(&vec![0u8; BTRFS_SUPERBLOCK], 0)?;
        Ok(store.flush()?)
    }

    pub(crate) fn damaged(&self) -> bool {
        self.damaged
    }

    pub(crate) fn slots(&self) -> Vec<Slot> {
        let slots = self.meta.keyslots.iter();
        slots
            .map(|(&id, slot)| Slot {
                id,
                kdf: slot.way.as_ref().ok().map(|way| way.kdf),
                priority: slot.priority,
            })
            .collect()
    }

    pub(crate) fn open(
        &self,
        store: &impl Store,
        secret: Secret<'_>,
        memory_kib: u64,
    ) -> Result<(VolumeKey, u32), Error> {
        let mut slots: Vec<(u32, &Keyslot)> = self.meta.openable().collect();
        // A random secret's slot is the one that is quick to try.
        let slow = |slot: &Keyslot| {
            matches!(secret, Secret::Random(_))
                && !matches!(slot.way, Ok(Way { kdf: Kdf::Pbkdf2 { .. }, .. }))
        };
        slots.sort_by_key(|&(id, slot)| (std::cmp::Reverse(slot.priority), slow(slot), id));
        let (mut tried, mut passed_over) = (false, None);
        for (id, slot) in slots {
            let way = match &slot.way {
                Ok(way) => way,
                Err(what) => {
                    passed_over = Some(Error::Unsupported(what.clone()));
                    continue;
                }
            };
            let mut derived = Zeroizing::new(vec![0u8; way.area_key_len]);
            if let Err(err) = way.kdf.derive(secret.bytes(), &way.salt, &mut derived, memory_kib) {
                passed_over = Some(err);
                continue;
            }
            tried = true;
            let area_key = Xts::new(&derived).ok_or_else(|| damaged("a key of an odd length"))?;
            let key = crypto::read_material(store, slot.offset, slot.key_len, &area_key, way.hash)?;
            if self.meta.is_key(&key) {
                return Ok((VolumeKey(key), id));
            }
        }
        Err(passed_over.filter(|_| !tried).unwrap_or(Error::WrongSecret))
    }

    /// The first place of `size` bytes that no keyslot's area takes.
    fn room(&self, size: u64) -> Result<u64, Error> {
        let mut areas: Vec<(u64, u64)> = self
            .meta
            .keyslots
            .values()
            .map(|slot| (slot.offset, slot.offset + slot.size))
            .collect();
        areas.sort_unstable();
        let place = if self.meta.converting && !self.moved {
            BESIDE_BTRFS
        } else {
            2 * self.binary.size..self.meta.areas_end
        };
        let mut start = place.start;
        for (offset, end) in areas {
            if start + size <= offset {
                break;
            }
            start = start.max(end.next_multiple_of(AREA_ALIGNMENT));
        }
        if start.checked_add(size).is_some_and(|end| end <= place.end) {
            Ok(start)
        } else {
            Err(Error::NoRoom("passphrase"))
        }
    }

    pub(crate) fn add_slot(
        &mut self,
        store: &impl Store,
        key: &VolumeKey,
        secret: Secret<'_>,
        choice: &KdfChoice,
    ) -> Result<u32, Error> {
        if !self.meta.is_key(key.bytes()) {
            return Err(Error::Refused("that is not the volume's key".into()));
        }
        let id = (0..MOST).find(|id| !self.meta.keyslots.contains_key(id));
        let id = id.ok_or(Error::NoRoom("passphrase"))?;
        let key_len = key.bytes().len();
        let size = crypto::material_len(key_len).next_multiple_of(AREA_ALIGNMENT);
        let offset = self.room(size)?;
        let kdf = match secret {
            Secret::Random(_) => Kdf::Pbkdf2 { hash: Hash::Sha256, iterations: RANDOM_ITERATIONS },
            Secret::Passphrase(_) => choice.costs(None)?,
        };
        let salt = crate::random::<32>()?;
        let mut derived = Zeroizing::new(vec![0u8; key_len]);
        kdf.derive(secret.bytes(), &salt, &mut derived, u64::MAX)?;
        let area_key = Xts::new(&derived).ok_or_else(|| damaged("a key of an odd length"))?;
        crypto::write_material(store, offset, key.bytes(), &area_key, Hash::Sha256)?;

        let salt = BASE64.encode(salt);
        let kdf = match kdf {
            Kdf::Pbkdf2 { hash, iterations } => json!({
                "type": "pbkdf2", "hash": hash.name(), "iterations": iterations, "salt": salt,
            }),
            Kdf::Argon2 { variant, time, memory_kib, lanes } => json!({
                "type": if variant == Variant::Id { "argon2id" } else { "argon2i" },
                "time": time, "memory": memory_kib, "cpus": lanes, "salt": salt,
            }),
        };
        let slot = json!({
            "type": "luks2",
            "key_size": key_len,
            "af": { "type": "luks1", "stripes": crypto::STRIPES, "hash": "sha256" },
            "area": {
                "type": "raw",
                "offset": offset.to_string(),
                "size": size.to_string(),
                "encryption": "aes-xts-plain64",
                "key_size": key_len,
            },
            "kdf": kdf,
        });
        let mut json = self.json.clone();
        entries(&mut json, "keyslots")?.insert(id.to_string(), slot);
        let digest = entries(&mut json, "digests")?.get_mut(&self.meta.digest.name);
        let list = digest.and_then(|d| d.get_mut("keyslots")).and_then(Value::as_array_mut);
        list.ok_or_else(|| damaged("no digest of the volume key"))?.push(id.to_string().into());
        self.commit(store, json)?;
        Ok(id)
    }

    pub(crate) fn remove_slot(&mut self, store: &impl Store, id: u32) -> Result<(), Error> {
        let Some(slot) = self.meta.keyslots.get(&id) else {
            return Err(Error::Refused(format!("there is no keyslot {id}")));
        };
        let (offset, size) = (slot.offset, slot.size);
        if !self.meta.openable().any(|(other, slot)| other != id && slot.way.is_ok()) {
            return Err(Error::LastSlot);
        }
        let mut json = self.json.clone();
        let name = id.to_string();
        entries(&mut json, "keyslots")?.remove(&name);
        for holder in ["digests", "tokens"] {
            let Some(all) = json.get_mut(holder).and_then(Value::as_object_mut) else { continue };
            for list in all.values_mut().filter_map(|v| v.get_mut("keyslots")) {
                if let Some(list) = list.as_array_mut() {
                    list.retain(|v| v.as_str() != Some(&name));
                }
            }
        }
        self.commit(store, json)?;
        crypto::overwrite(store, offset, size)
    }

    pub(crate) fn tokens(&self) -> Vec<(u32, Value)> {
        let all = self.json.get("tokens").and_then(Value::as_object);
        let mut tokens: Vec<(u32, Value)> = all
            .into_iter()
            .flatten()
            .filter_map(|(name, value)| Some((number(name).ok()?, value.clone())))
            .collect();
        tokens.sort_by_key(|&(id, _)| id);
        tokens
    }

    pub(crate) fn set_token(
        &mut self,
        store: &impl Store,
        id: Option<u32>,
        token: Value,
    ) -> Result<u32, Error> {
        let named = numbers(&token, "keyslots");
        let right = token.get("type").and_then(Value::as_str).is_some()
            && named.is_ok_and(|list| list.iter().all(|id| self.meta.keyslots.contains_key(id)));
        if !right {
            return Err(Error::Refused("a token has a type and names keyslots that are".into()));
        }
        let taken = self.tokens();
        let id = match id {
            Some(id) if id < MOST => id,
            Some(id) => return Err(Error::Refused(format!("{id} is no token's number"))),
            None => (0..MOST)
                .find(|id| taken.iter().all(|(other, _)| other != id))
                .ok_or(Error::NoRoom("token"))?,
        };
        let mut json = self.json.clone();
        entries(&mut json, "tokens")?.insert(id.to_string(), token);
        self.commit(store, json)?;
        Ok(id)
    }

    pub(crate) fn remove_token(&mut self, store: &impl Store, id: u32) -> Result<(), Error> {
        let mut json = self.json.clone();
        if entries(&mut json, "tokens")?.remove(&id.to_string()).is_none() {
            return Err(Error::Refused(format!("there is no token {id}")));
        }
        self.commit(store, json)
    }
}

/// The object `name` of the metadata, made if it is not there.
fn entries<'a>(json: &'a mut Value, name: &str) -> Result<&'a mut Map<String, Value>, Error> {
    let top = json.as_object_mut().ok_or_else(|| damaged("its JSON is no object"))?;
    let value = top.entry(name).or_insert_with(|| Value::Object(Map::new()));
    value.as_object_mut().ok_or_else(|| damaged(format!("{name} is no object")))
}

/// A random UUID (RFC 9562, version 4).
fn new_uuid() -> Result<String, Error> {
    let mut bytes = crate::random::<16>()?;
    bytes[6] = bytes[6] & 0x0f | 0x40;
    bytes[8] = bytes[8] & 0x3f | 0x80;
    let mut out = String::with_capacity(36);
    for (at, byte) in bytes.iter().enumerate() {
        if matches!(at, 4 | 6 | 8 | 10) {
            out.push('-');
        }
        out.push_str(&format!("{byte:02x}"));
    }
    Ok(out)
}
